//! The engine: one definition end to end (path → inputs → fetch → solver
//! fallback → extract → rows) plus the fan-out over every runnable definition.

use crate::defs::{cat_ids, config_defaults, def_path, get, load_def, runnable_ids, sync_defs};
use crate::model::Torrent;
use crate::util::now_secs;
use crate::{Client, extract, tpl};
use serde_json::Value as Yaml;

type DefResult = Result<Vec<Torrent>, String>;

/// Direct GET with the browser user agent; the error text keeps the HTTP
/// status so the caller can tell a 403 from a dead host.
/// Decode bytes using a Cardigann definition's `encoding:` label (e.g.
/// `windows-1251`); unknown/empty labels fall back to UTF-8 lossy.
pub(crate) fn decode_body(bytes: &[u8], label: &str) -> String {
    let label = label.trim();
    if !label.is_empty()
        && let Some(enc) = encoding_rs::Encoding::for_label(label.as_bytes())
    {
        return enc.decode(bytes).0.into_owned();
    }
    String::from_utf8_lossy(bytes).into_owned()
}

pub(crate) fn direct_get(
    cx: &crate::Client,
    url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
    encoding: &str,
) -> Result<(u16, String), String> {
    let mut req = cx
        .http
        .get(url)
        .timeout(std::time::Duration::from_secs(timeout_secs.clamp(1, 12)))
        .header("User-Agent", "Mozilla/5.0 (X11; Linux x86_64) torrentx");
    for (k, v) in hdrs {
        req = req.header(k, v);
    }
    let resp = req.send().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    // The body matters on 403 too: a Cloudflare interstitial is recognisable
    // and solvable even when the definition did not declare `info_flaresolverr`.
    let bytes = resp.bytes().map_err(|e| e.to_string())?;
    Ok((status, decode_body(&bytes, encoding)))
}

/// FlareSolverr fallback, or an error that says what to configure.
pub(crate) fn flare_or_err(
    cx: &crate::Client,
    id: &str,
    url: &str,
    timeout_secs: u64,
    reason: &str,
) -> Result<String, String> {
    if cx.cfg.flaresolverr_url.trim().is_empty() {
        return Err(format!("{reason} (set flaresolverr_url)"));
    }
    let solved = flare_get(cx, cx.cfg.flaresolverr_url.trim(), url, timeout_secs)
        .map_err(|e| format!("{id}: {e} [direct: {reason}]"))?;
    if looks_like_browser_error(&solved) {
        return Err(format!(
            "{id}: flaresolverr got a browser error page [{reason}]"
        ));
    }
    Ok(solved)
}

/// Chrome's own error page (ERR_ADDRESS_UNREACHABLE etc.) comes back from
/// FlareSolverr as a `status: ok` 200 — treat it as a failure so the link
/// fallback moves on and the caller gets an error instead of zero rows.
pub(crate) fn looks_like_browser_error(body: &str) -> bool {
    body.contains("class=\"neterror\"")
        || (body.contains("error-code") && body.len() < 300_000 && !body.contains("<item"))
        // Cloudflare's own "Access denied" page (1020): the solver solved the
        // challenge but the WAF refuses this IP — an error, not 0 rows.
        || (body.contains("used Cloudflare to restrict access") && body.len() < 100_000)
}

pub(crate) fn looks_like_challenge(body: &str) -> bool {
    const MARKERS: &[&str] = &[
        "<title>Just a moment",
        "cf-chl",
        "cf_chl_opt",
        "Attention Required! | Cloudflare",
        "Checking your browser before accessing",
    ];
    MARKERS.iter().any(|m| body.contains(m))
}

/// Does the definition ask for FlareSolverr (settings input or filter marker)?
pub(crate) fn needs_flaresolverr(def: &Yaml) -> bool {
    fn walk(v: &Yaml) -> bool {
        match v {
            Yaml::String(s) => s == "info_flaresolverr",
            Yaml::Array(a) => a.iter().any(walk),
            Yaml::Object(m) => m.values().any(walk),
            _ => false,
        }
    }
    walk(def)
}

/// FlareSolverr serialises one browser per request; firing a dozen from the
/// meta-source at once would spawn a dozen Chromes. One at a time.
static FS_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// POST `request.get` to FlareSolverr and return the solved page HTML.
/// `ponytail:` a fresh solver call per challenged fetch (no cookie jar reuse);
/// the Cardigann path makes one request per definition, so a jar buys nothing.
pub(crate) fn flare_get(
    cx: &crate::Client,
    fs_url: &str,
    url: &str,
    timeout_secs: u64,
) -> Result<String, String> {
    let _serial = FS_LOCK.lock().unwrap_or_else(|p| p.into_inner());
    let body = serde_json::json!({
        "cmd": "request.get",
        "url": url,
        "maxTimeout": timeout_secs.max(5) * 1000,
    });
    let resp = cx
        .http
        .post(format!("{}/v1", fs_url.trim_end_matches('/')))
        // Solvers (FlareSolverr, Byparr) may wait up to their own maxTimeout;
        // an in-front adapter can raise it (slow proxy solves take ~30-90 s),
        // so keep the HTTP wait well above the requested timeout.
        .timeout(std::time::Duration::from_secs(timeout_secs.max(10) + 90))
        .json(&body)
        .send()
        .map_err(|e| format!("flaresolverr: {e}"))?;
    let text = resp.text().map_err(|e| format!("flaresolverr: {e}"))?;
    let v: Yaml = serde_json::from_str(&text).map_err(|e| format!("flaresolverr: {e}"))?;
    if v.get("status").and_then(Yaml::as_str) != Some("ok") {
        let msg = v
            .get("message")
            .and_then(Yaml::as_str)
            .unwrap_or("no message");
        return Err(format!("flaresolverr: {msg}"));
    }
    v.get("solution")
        .and_then(|s| s.get("response"))
        .and_then(Yaml::as_str)
        .map(str::to_string)
        .ok_or_else(|| "flaresolverr: missing solution.response".to_string())
}

/// GET the site root first so its session cookie is set, then the search URL
/// with that cookie and a Referer — sites like vsthouse answer 403/302 to a
/// cold search but 200 once primed.
pub(crate) fn direct_get_primed(
    prime_url: &str,
    url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
    encoding: &str,
) -> Result<(u16, String), String> {
    let jar = std::sync::Arc::new(reqwest::cookie::Jar::default());
    let client = crate::util::client_builder()
        .cookie_provider(jar)
        .build()
        .map_err(|e| e.to_string())?;
    let budget = std::time::Duration::from_secs(timeout_secs.clamp(1, 12));
    let ua = "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36";
    let _ = client
        .get(prime_url)
        .timeout(budget)
        .header("User-Agent", ua)
        .send();
    let mut req = client
        .get(url)
        .timeout(budget)
        .header("User-Agent", ua)
        .header("Referer", prime_url);
    for (k, v) in hdrs {
        req = req.header(k, v);
    }
    let resp = req.send().map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let bytes = resp.bytes().map_err(|e| e.to_string())?;
    Ok((status, decode_body(&bytes, encoding)))
}

pub(crate) fn fetch_once(
    cx: &crate::Client,
    def: &Yaml,
    id: &str,
    url: &str,
    prime_url: &str,
    hdrs: &[(String, String)],
    timeout_secs: u64,
) -> Result<String, String> {
    let encoding = get(def, "encoding").and_then(Yaml::as_str).unwrap_or("");
    match direct_get(cx, url, hdrs, timeout_secs, encoding) {
        Ok((s, b)) if (200..300).contains(&s) && !looks_like_challenge(&b) => Ok(b),
        Ok((s, b)) => {
            let challenge = looks_like_challenge(&b);
            if !challenge && !needs_flaresolverr(def) {
                if !prime_url.is_empty()
                    && let Ok((ps, pb)) =
                        direct_get_primed(prime_url, url, hdrs, timeout_secs, encoding)
                    && (200..300).contains(&ps)
                    && !looks_like_challenge(&pb)
                {
                    return Ok(pb);
                }
                return Err(format!("{id}: HTTP {s}"));
            }
            // A challenge page is solvable for any definition (magnetcat,
            // tokyotosho, xxxtor, skidrowrepack, animetosho never declare the
            // marker but serve Cloudflare); the marker also covers plain 403s
            // and connection failures.
            let reason = if challenge {
                format!("{id}: HTTP {s} Cloudflare challenge")
            } else {
                format!("{id}: HTTP {s}")
            };
            flare_or_err(cx, id, url, timeout_secs, &reason)
        }
        Err(e) => {
            // Connection/TLS failures (ISP resets, stale DNS pins) are often
            // solved by the browser solver too: try it whenever one is set.
            if !needs_flaresolverr(def) && cx.cfg.flaresolverr_url.trim().is_empty() {
                return Err(format!("{id}: {e}"));
            }
            flare_or_err(cx, id, url, timeout_secs, &format!("{id}: {e}"))
        }
    }
}

/// 52bt's mirrors are hardcoded in the definition and stale by design: the
/// address page (`52btbt.icu`) computes an 8-char subdomain per 30-minute slot
/// in inlined JS — FNV-1a 32 of `"{salt}|{domain}|{slot}|{index}"` seeded into
/// an xorshift32 picking from `[a-z0-9]`. Reproduce it here so a search hits
/// the live host.
pub(crate) fn seeded_code(seed: &str, len: usize) -> String {
    const ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let mut h: u32 = 2166136261;
    for b in seed.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(16777619);
    }
    let mut state = if h == 0 { 1 } else { h };
    let mut out = String::with_capacity(len);
    for _ in 0..len {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        out.push(ALPHABET[(state % ALPHABET.len() as u32) as usize] as char);
    }
    out
}

/// Parse the address page's `CONFIG={domains:[...],intervalMinutes,codeLength,salt}`.
pub(crate) fn address_page_config(page: &str) -> Option<(Vec<String>, u64, usize, String)> {
    if !page.contains("getSlot") || !page.contains("seededCode") {
        return None;
    }
    let grab = |re: &str| -> Option<String> {
        regex::Regex::new(re)
            .ok()?
            .captures(page)?
            .get(1)
            .map(|m| m.as_str().to_string())
    };
    let domains: Vec<String> = grab(r#"domains:\s*\[([^\]]*)\]"#)?
        .split(',')
        .filter_map(|d| {
            let d = d
                .trim()
                .trim_matches('"')
                .trim_matches('\'')
                .to_ascii_lowercase();
            (!d.is_empty()).then_some(d)
        })
        .collect();
    if domains.is_empty() {
        return None;
    }
    let interval: u64 = grab(r#"intervalMinutes:\s*(\d+)"#)?.parse().ok()?;
    let len: usize = grab(r#"codeLength:\s*(\d+)"#)?.parse().ok()?;
    let salt = grab(r#"salt:\s*"([^"]*)""#)?;
    Some((domains, interval, len, salt))
}

/// `https://code.domain` hosts for the slot `now_ms` falls in.
pub(crate) fn rotating_hosts(
    domains: &[String],
    interval_min: u64,
    len: usize,
    salt: &str,
    now_ms: u64,
) -> Vec<String> {
    let slot = now_ms / (interval_min.max(1) * 60_000);
    domains
        .iter()
        .enumerate()
        .map(|(i, d)| {
            let code = seeded_code(&format!("{salt}|{d}|{slot}|{i}"), len);
            format!("{code}.{d}")
        })
        .collect()
}

/// Bases for 52bt: the live rotating hosts first, then the definition's links.
pub(crate) fn bases_52bt(
    cx: &crate::Client,
    links: &[String],
    timeout_secs: u64,
    now_ms: u64,
) -> Vec<String> {
    let portal = links
        .iter()
        .find(|l| l.contains("52btbt"))
        .cloned()
        .unwrap_or_else(|| "https://www.52btbt.icu".to_string());
    let page = direct_get(cx, &portal, &[], timeout_secs, "")
        .ok()
        .filter(|(s, _)| (200..300).contains(s))
        .map(|(_, b)| b);
    // Fallback domains come from the definition's own stale links
    // (`4gyma85b.529075.xyz` -> `529075.xyz`), never the portal itself.
    let derived: Vec<String> = links
        .iter()
        .filter_map(|l| {
            let h = l
                .trim_start_matches("https://")
                .trim_start_matches("http://")
                .split('/')
                .next()?;
            if h.contains("btbt") {
                return None;
            }
            h.split_once('.').map(|(_, rest)| rest.to_string())
        })
        .collect();
    let mut seen: Vec<String> = Vec::new();
    let mut derived: Vec<String> = derived;
    derived.retain(|d| {
        if seen.contains(d) {
            false
        } else {
            seen.push(d.clone());
            true
        }
    });
    let (domains, interval, len, salt) = address_page_config(page.as_deref().unwrap_or(""))
        .unwrap_or((derived, 30, 8, "address-page-2026".to_string()));
    let mut hosts: Vec<String> = rotating_hosts(&domains, interval, len, &salt, now_ms)
        .into_iter()
        .map(|h| format!("https://{h}"))
        .collect();
    hosts.extend(links.iter().cloned());
    hosts
}

/// Definitions are I/O-bound (hundreds of tiny YAML sites); 12 workers made a
/// 596-definition sweep take 25–45 s even when every site answered or timed out
/// quickly. 48 keeps the sweep bounded while staying modest on threads.
const CARDIGANN_WORKERS: usize = 48;

/// Whole-definition wall-clock budget: `timeout_secs` is the definition's
/// deadline, not each HTTP attempt's. Multi-link definitions used to spend
/// `links × timeout` (52bt's four hosts = ~4×), which dominated the search
/// tail even after the per-request cap.
fn secs_left(deadline: std::time::Instant, now: std::time::Instant) -> Option<u64> {
    let rem = deadline.saturating_duration_since(now);
    if rem.is_zero() {
        None
    } else {
        Some(rem.as_millis().div_ceil(1000).clamp(1, 12) as u64)
    }
}

pub(crate) fn fetch_def(
    cx: &crate::Client,
    def: &Yaml,
    id: &str,
    keywords: &str,
    cat: &str,
    timeout_secs: u64,
) -> Result<Vec<crate::model::Torrent>, String> {
    let timeout_secs = timeout_secs.clamp(1, 12);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(timeout_secs);
    let mut cfg = config_defaults(def);
    // User overrides from Config.config win over the definition's defaults.
    if let Some(ov) = cx.cfg.config.get(id) {
        for (k, v) in ov {
            cfg.insert(k.clone(), v.clone());
        }
    }
    let cats = cat_ids(def, cat);
    let kw = crate::util::urlenc(keywords);
    let p = extract::render_path(def, 0, &cfg, &kw, &cats)
        .ok_or_else(|| format!("{id}: no search path"))?;
    let mut hdrs: Vec<(String, String)> = Vec::new();
    if let Some(headers) = get(def, "search")
        .and_then(|s| get(s, "headers"))
        .and_then(Yaml::as_object)
    {
        for (k, v) in headers {
            let ctxv = tpl::Ctx {
                config: &cfg,
                keywords: &kw,
                categories: &cats,
                result: &std::collections::BTreeMap::new(),
                dot: None,
            };
            hdrs.push((k.clone(), tpl::render(&extract::yz(v), &ctxv)));
        }
    }
    let mut links: Vec<String> = get(def, "links")
        .and_then(Yaml::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|l| l.as_str().map(|s| s.trim_end_matches('/').to_string()))
                .collect()
        })
        .unwrap_or_default();
    // config `cardigann_links` adds links per definition id, tried first
    // (magnetissimo is a local DHT crawler; point it at a running bitmagnet).
    if let Some(extra) = cx.cfg.links.get(id) {
        let mut all: Vec<String> = extra
            .iter()
            .map(|s| s.trim_end_matches('/').to_string())
            .collect();
        all.append(&mut links);
        links = all;
    }
    // A relative search path is tried against every declared link in order:
    // 1337x's first host is IPv6-pinned and unreachable right now while its
    // second link answers through the solver. An absolute path cannot swap.
    let bases: Vec<String> = if p.starts_with("http") || links.is_empty() {
        vec![String::new()]
    } else {
        links.clone()
    };
    let bases = if id == "52bt" {
        let portal_budget = secs_left(deadline, std::time::Instant::now())
            .unwrap_or(1)
            .min(timeout_secs);
        bases_52bt(cx, &bases, portal_budget, now_secs().saturating_mul(1000))
    } else {
        bases
    };
    let mut last_err = format!("{id}: no link answered");
    for b in &bases {
        let Some(attempt_secs) = secs_left(deadline, std::time::Instant::now()) else {
            last_err = format!("{id}: definition timed out after {timeout_secs}s");
            break;
        };
        let url = if p.starts_with("http") {
            p.clone()
        } else {
            format!("{b}/{}", p.trim_start_matches('/'))
        };
        let url = append_inputs(def, url, &cfg, keywords, &cats, 0);
        let prime = links.first().cloned().unwrap_or_default();
        match fetch_once(cx, def, id, &url, &prime, &hdrs, attempt_secs) {
            Ok(body) => {
                let base = if b.is_empty() {
                    links.first().cloned().unwrap_or_default()
                } else {
                    b.clone()
                };
                let name = get(def, "name").and_then(Yaml::as_str).unwrap_or(id);
                let rows = extract::extract(def, &body, &cfg, keywords, &cats);
                return Ok(rows
                    .iter()
                    .filter_map(|f| extract::to_result(def, f, name, &base))
                    .collect());
            }
            // Report the primary link's failure; a trailing mirror's
            // "unreachable" says nothing about why the definition is down.
            Err(e) => {
                if last_err.ends_with("no link answered") {
                    last_err = e;
                }
            }
        }
    }
    Err(last_err)
}

/// `search.inputs`: Jackett appends the rendered inputs as query parameters
/// (or form fields for POST). Most definitions carry the query only there
/// (`acgrip` `term`, `yts` `query_term`, torznab-style `t`/`q`), so ignoring
/// them returned 400s or unfiltered homepages. Values render with the raw
/// keywords and are URL-encoded; empty values are dropped.
pub(crate) fn append_inputs(
    def: &Yaml,
    url: String,
    cfg: &std::collections::BTreeMap<String, String>,
    keywords: &str,
    cats: &[String],
    path_idx: usize,
) -> String {
    // `search.inputs` plus the chosen path's own `inputs` (nyaasi puts `q` on
    // the path and f/c/s/o at search level); the path's entry wins.
    let search_inputs = get(def, "search")
        .and_then(|s| get(s, "inputs"))
        .and_then(Yaml::as_object);
    let path_inputs = get(def, "search")
        .and_then(|s| get(s, "paths"))
        .and_then(Yaml::as_array)
        .and_then(|p| p.get(path_idx))
        .and_then(|p| get(p, "inputs"))
        .and_then(Yaml::as_object);
    if search_inputs.is_none() && path_inputs.is_none() {
        return url;
    }
    let mut merged: Vec<(String, &Yaml)> = Vec::new();
    for m in [search_inputs, path_inputs].into_iter().flatten() {
        for (k, v) in m {
            match merged.iter_mut().find(|(mk, _)| mk == k) {
                Some(slot) => slot.1 = v,
                None => merged.push((k.clone(), v)),
            }
        }
    }
    if get(def, "search")
        .and_then(|s| get(s, "paths"))
        .and_then(Yaml::as_array)
        .and_then(|p| p.first())
        .and_then(|p| get(p, "method"))
        .and_then(Yaml::as_str)
        .is_some_and(|m| m.eq_ignore_ascii_case("post"))
    {
        // ponytail: POST inputs need the body/request side; no runnable
        // definition uses them yet, the audit would flag one that does.
        return url;
    }
    let empty = std::collections::BTreeMap::new();
    let ctx = tpl::Ctx {
        config: cfg,
        keywords,
        categories: cats,
        result: &empty,
        dot: None,
    };
    let parts: Vec<String> = merged
        .iter()
        .filter_map(|(k, v)| {
            let val = tpl::render(&extract::yz(v), &ctx);
            if val.is_empty() {
                return None;
            }
            // `$raw` is already a query fragment (`f[]=1&f[]=2&`), appended
            // verbatim rather than `name=value` + encode.
            Some(if k == "$raw" {
                val
            } else {
                format!("{k}={}", crate::util::urlenc(&val))
            })
        })
        .collect();
    if parts.is_empty() {
        url
    } else {
        format!(
            "{url}{}{}",
            if url.contains('?') { '&' } else { '?' },
            parts.join("&")
        )
    }
}

/// Search one definition by id.
pub(crate) fn search_one(
    cx: &Client,
    id: &str,
    keywords: &str,
    cat: &str,
) -> Result<Vec<Torrent>, String> {
    let path = def_path(&cx.cfg.defs_dir, id);
    if !path.exists() {
        sync_defs(&cx.http, &cx.cfg.defs_dir, false)?;
    }
    let def = load_def(&path, id)?;
    fetch_def(cx, &def, id, keywords, cat, cx.cfg.timeout_secs)
}

/// Every runnable public definition, fanned out over `WORKERS` threads.
/// A definition that errors is skipped; the call fails only when *none*
/// answered. `ponytail:` the category is applied locally via `matches_cat`
/// (Jackett's `Movies/HD` label is rewritten to `Movies / HD` first) because
/// per-definition category params differ; a def with no mapped category only
/// shows under All.
pub(crate) fn search_all(cx: &Client, keywords: &str, cat: &str) -> Result<Vec<Torrent>, String> {
    sync_defs(&cx.http, &cx.cfg.defs_dir, false)?;
    let dir = &cx.cfg.defs_dir;
    let mut ids = runnable_ids(dir);
    ids.retain(|id| !cx.cfg.disabled.contains(id));
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let timeout_secs = cx.cfg.timeout_secs;
    let next = std::sync::atomic::AtomicUsize::new(0);
    let slots: std::sync::Mutex<Vec<Option<DefResult>>> =
        std::sync::Mutex::new((0..ids.len()).map(|_| None).collect());
    let workers = ids.len().clamp(1, CARDIGANN_WORKERS);
    std::thread::scope(|s| {
        let ids = &ids;
        let next = &next;
        let slots = &slots;
        for _ in 0..workers {
            s.spawn(move || {
                loop {
                    let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    let Some(id) = ids.get(i) else { break };
                    let r = load_def(&def_path(dir, id), id)
                        .and_then(|def| fetch_def(cx, &def, id, keywords, cat, timeout_secs));
                    let mut slots = slots.lock().unwrap_or_else(|e| e.into_inner());
                    slots[i] = Some(r);
                }
            });
        }
    });
    let mut results = slots.into_inner().unwrap_or_else(|e| e.into_inner());
    let results: Vec<DefResult> = results
        .drain(..)
        .map(|r| r.unwrap_or_else(|| Err("cardigann worker panicked".into())))
        .collect();
    let mut rows = Vec::new();
    let mut failures = Vec::new();
    for r in results {
        match r {
            Ok(mut rr) => rows.append(&mut rr),
            Err(e) => failures.push(e),
        }
    }
    if rows.is_empty() && !failures.is_empty() {
        return Err(format!(
            "{} definitions failed, first: {}",
            failures.len(),
            failures[0]
        ));
    }
    Ok(filter_cat(rows, cat))
}

/// Fan out over every runnable definition, calling `emit(id, result)` as soon
/// as each definition finishes; workers pull from a shared queue so one slow
/// definition never blocks a whole chunk of others.
/// `cancel` is checked before each definition starts. Returns how many
/// definitions answered; nothing is aggregated here.
pub(crate) fn search_all_stream(
    cx: &Client,
    keywords: &str,
    cat: &str,
    cancel: &std::sync::atomic::AtomicBool,
    emit: &crate::StreamEmit<'_>,
) -> Result<usize, String> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    sync_defs(&cx.http, &cx.cfg.defs_dir, false)?;
    let dir = &cx.cfg.defs_dir;
    let mut ids = runnable_ids(dir);
    ids.retain(|id| !cx.cfg.disabled.contains(id));
    if ids.is_empty() {
        return Ok(0);
    }
    let answered = AtomicUsize::new(0);
    let next = AtomicUsize::new(0);
    let timeout_secs = cx.cfg.timeout_secs;
    let workers = ids.len().clamp(1, CARDIGANN_WORKERS);
    std::thread::scope(|s| {
        let ids = &ids;
        for _ in 0..workers {
            let answered = &answered;
            let next = &next;
            s.spawn(move || {
                loop {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some(id) = ids.get(i) else { break };
                    let res = load_def(&def_path(dir, id), id)
                        .and_then(|def| fetch_def(cx, &def, id, keywords, cat, timeout_secs))
                        .map(|rows| filter_cat(rows, cat));
                    if res.is_ok() {
                        answered.fetch_add(1, Ordering::Relaxed);
                    }
                    emit(id, res);
                }
            });
        }
    });
    Ok(answered.load(Ordering::Relaxed))
}

/// Local category bucket filter (Jackett's `Movies/HD` → `Movies / HD`).
fn filter_cat(rows: Vec<Torrent>, cat: &str) -> Vec<Torrent> {
    if cat == "All" {
        return rows;
    }
    rows.into_iter()
        .filter(|r| {
            let desc = r
                .category_desc
                .as_deref()
                .map(|d| d.replacen('/', " / ", 1));
            crate::util::matches_cat(cat, desc.as_deref())
        })
        .collect()
}

#[cfg(test)]
mod encoding_tests {
    #[test]
    fn per_definition_deadline_never_exceeds_the_budget() {
        let base = std::time::Instant::now();
        let deadline = base + std::time::Duration::from_secs(8);
        assert_eq!(super::secs_left(deadline, base), Some(8));
        assert_eq!(
            super::secs_left(deadline, base + std::time::Duration::from_millis(7600)),
            Some(1)
        );
        assert_eq!(
            super::secs_left(deadline, base + std::time::Duration::from_secs(8)),
            None
        );
    }

    #[test]
    fn definition_encoding_decodes_cp1251_bytes() {
        // "Привет" in windows-1251, which a lossy UTF-8 decode turned into `����`.
        let bytes = [0xcf, 0xf0, 0xe8, 0xe2, 0xe5, 0xf2];
        assert_eq!(super::decode_body(&bytes, "windows-1251"), "Привет");
        assert_eq!(super::decode_body("ok".as_bytes(), "UTF-8"), "ok");
        assert!(super::decode_body(&bytes, "").contains('\u{fffd}'));
        assert_eq!(super::decode_body("ok".as_bytes(), "no-such-codec"), "ok");
    }
}

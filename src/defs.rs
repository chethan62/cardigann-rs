//! Jackett definition handling: sync from GitHub, audit against the supported
//! subset, load, and option defaults.

use crate::model::{Audit, DefAudit};
use crate::util::now_secs;
use serde_json::Value as Yaml;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const LIST_URL: &str =
    "https://api.github.com/repos/Jackett/Jackett/contents/src/Jackett.Common/Definitions";
const MAX_AGE_SECS: u64 = 24 * 3600;
const WORKERS: usize = 8;

/// Filters the MVP engine intends to implement. Anything else makes a
/// definition un-runnable until it is added — the audit is how demand is
/// counted instead of guessed.
const SUPPORTED_FILTERS: &[&str] = &[
    "re_replace",
    "replace",
    "regexp",
    "dateparse",
    "append",
    "prepend",
    "split",
    "trim",
    "tolower",
    "urldecode",
    "andmatch",
    "timeago",
    "fuzzytime",
    "validfilename",
    "querystring",
];
/// Template builtins/keywords the MVP renderer handles (paths, selectors and
/// `text:` are Go templates too, so this is not optional).
const SUPPORTED_TPL: &[&str] = &[
    "if",
    "else",
    "end",
    "and",
    "or",
    "not",
    "eq",
    "ne",
    "join",
    "re_replace",
    "range",
];
/// Default definitions directory: `~/.local/share/cardigann/definitions`.
///
/// On Android `dirs::data_local_dir()` is `None` (no XDG dirs, cwd is `/`) and
/// the old fallback (`./cardigann/definitions`) was unwritable, so the default
/// comes from the app's private storage instead: `/proc/self/cmdline` names the
/// package (`<pkg>` or `<pkg>:service`), giving
/// `/data/user/0/<pkg>/files/cardigann/definitions`.
pub fn default_defs_dir() -> PathBuf {
    #[cfg(target_os = "android")]
    if let Some(files) = fs::read_to_string("/proc/self/cmdline")
        .ok()
        .as_deref()
        .and_then(android_files_dir_from_cmdline)
    {
        return files.join("cardigann").join("definitions");
    }
    dirs::data_local_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("cardigann")
        .join("definitions")
}

/// Map an Android `/proc/self/cmdline` (`<pkg>\0...`, optional `:service`) to
/// the app's private `files` directory. Pure so it is testable off-device.
#[cfg(any(target_os = "android", test))]
fn android_files_dir_from_cmdline(cmdline: &str) -> Option<PathBuf> {
    let process = cmdline.split('\0').next()?.trim();
    let pkg = process.split(':').next()?;
    if pkg.is_empty()
        || !pkg.contains('.')
        || pkg.starts_with('.')
        || !pkg
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_')
    {
        return None;
    }
    Some(PathBuf::from(format!("/data/user/0/{pkg}/files")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_cmdline_maps_to_app_files_dir() {
        assert_eq!(
            android_files_dir_from_cmdline("org.chethan.torrentx\0"),
            Some(PathBuf::from("/data/user/0/org.chethan.torrentx/files"))
        );
        assert_eq!(
            android_files_dir_from_cmdline("org.chethan.torrentx:remote\0"),
            Some(PathBuf::from("/data/user/0/org.chethan.torrentx/files"))
        );
        assert_eq!(android_files_dir_from_cmdline("/bin/sh\0"), None);
        assert_eq!(android_files_dir_from_cmdline("nodots\0"), None);
        assert_eq!(android_files_dir_from_cmdline("\0"), None);
    }
}

fn count_yml(dir: &Path) -> usize {
    fs::read_dir(dir)
        .map(|it| {
            it.filter_map(|e| e.ok())
                .filter(|e| e.file_name().to_string_lossy().ends_with(".yml"))
                .count()
        })
        .unwrap_or(0)
}

fn stamp_path(dir: &Path) -> PathBuf {
    dir.with_file_name("fetched_at")
}

/// Fetch Jackett's definitions into `defs_dir()` unless the cache is under a
/// day old. Offline and the dir already has files: keep using the cache.
pub fn sync_defs(
    http: &reqwest::blocking::Client,
    dir: &Path,
    force: bool,
) -> Result<usize, String> {
    let have = count_yml(dir);
    let fresh = !force
        && have > 0
        && fs::read_to_string(stamp_path(dir))
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .is_some_and(|t| now_secs().saturating_sub(t) < MAX_AGE_SECS);
    if fresh {
        return Ok(have);
    }
    match fetch_all(http, dir) {
        Ok(n) => Ok(n),
        Err(e) if have > 0 => {
            eprintln!("cardigann: sync failed ({e}); using {have} cached definitions");
            Ok(have)
        }
        Err(e) => Err(e),
    }
}

fn fetch_all(http: &reqwest::blocking::Client, dir: &Path) -> Result<usize, String> {
    let client = http;
    let resp = client
        .get(LIST_URL)
        .header("User-Agent", "torrentx")
        .header("Accept", "application/vnd.github+json")
        .send()
        .map_err(|e| format!("definitions listing: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("definitions listing: HTTP {}", resp.status()));
    }
    let listing: Vec<serde_json::Value> = resp
        .json()
        .map_err(|e| format!("definitions listing: {e}"))?;
    let files: Vec<(String, String)> = listing
        .iter()
        .filter_map(|e| {
            let name = e["name"].as_str()?;
            if !name.ends_with(".yml") {
                return None;
            }
            Some((name.to_string(), e["download_url"].as_str()?.to_string()))
        })
        .collect();
    if files.is_empty() {
        return Err("definitions listing: no .yml entries".into());
    }
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;

    // Scoped threads: every handle is joined by the scope ending, so a dead
    // worker costs its chunk, not a hang (no watchdog needed).
    let per = files.len().div_ceil(WORKERS);
    let results: Vec<Result<usize, String>> = std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(per)
            .map(|chunk| {
                s.spawn(move || -> Result<usize, String> {
                    let mut n = 0;
                    for (name, url) in chunk {
                        let body = client
                            .get(url)
                            .header("User-Agent", "cardigann-rs")
                            .send()
                            .and_then(|r| r.error_for_status())
                            .and_then(|r| r.text())
                            .map_err(|e| format!("{name}: {e}"))?;
                        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
                        fs::write(&tmp, body).map_err(|e| format!("{name}: {e}"))?;
                        fs::rename(&tmp, dir.join(name)).map_err(|e| format!("{name}: {e}"))?;
                        n += 1;
                    }
                    Ok(n)
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| {
                h.join()
                    .unwrap_or_else(|_| Err("definition worker panicked".into()))
            })
            .collect()
    });
    let mut total = 0;
    for r in results {
        total += r?;
    }
    let _ = fs::write(stamp_path(dir), now_secs().to_string());
    Ok(total)
}

pub(crate) fn get<'a>(v: &'a Yaml, key: &str) -> Option<&'a Yaml> {
    v.get(key)
}

fn classify_filter(name: &str, out: &mut BTreeSet<String>) {
    if SUPPORTED_FILTERS.contains(&name) || name == "info_flaresolverr" {
        return;
    }
    match name.strip_prefix("info_") {
        Some(rest) => out.insert(format!("info:{rest}")),
        None => out.insert(format!("filter:{name}")),
    };
}

fn classify_input(ty: &str, out: &mut BTreeSet<String>) {
    match ty {
        "text" | "select" | "checkbox" | "password" | "info" | "info_category_8000" => {}
        // FlareSolverr-backed definitions run through the solver now.
        "info_flaresolverr" => {}
        other => {
            out.insert(format!("input:{other}"));
        }
    }
}

fn scan_yaml(v: &Yaml, out: &mut BTreeSet<String>) {
    match v {
        Yaml::String(s) => scan_template(s, out),
        Yaml::Array(seq) => seq.iter().for_each(|x| scan_yaml(x, out)),
        Yaml::Object(m) => {
            for (k, val) in m {
                let key = k.as_str();
                if key == "settings" {
                    // `settings:` entries are inputs; their `type:` names the
                    // widget or a marker (info_flaresolverr = FlareSolverr).
                    let lists: Vec<&Yaml> = match val {
                        Yaml::Array(_) => vec![val],
                        Yaml::Object(groups) => groups.values().collect(),
                        _ => Vec::new(),
                    };
                    for list in lists {
                        for it in list.as_array().into_iter().flatten() {
                            if let Some(t) = get(it, "type").and_then(Yaml::as_str) {
                                classify_input(t, out);
                            }
                        }
                    }
                    continue;
                }
                if matches!(key, "filters" | "keywordsfilters") {
                    if let Some(seq) = val.as_array() {
                        for it in seq {
                            if let Some(name) = get(it, "name").and_then(Yaml::as_str) {
                                classify_filter(name, out);
                            }
                        }
                    }
                    continue;
                }
                scan_yaml(val, out);
            }
        }
        _ => {}
    }
}

/// Flag template tokens the MVP renderer does not have: the first token of
/// every term (start of `{{ }}`, after `(`, after `|`) — those are the
/// functions. `.Fields`, `$locals`, strings and numbers are skipped.
fn scan_template(s: &str, out: &mut BTreeSet<String>) {
    let mut rest = s;
    while let Some(i) = rest.find("{{") {
        rest = &rest[i + 2..];
        let Some(j) = rest.find("}}") else { break };
        scan_expr(&rest[..j], out);
        rest = &rest[j + 2..];
    }
}

fn scan_expr(expr: &str, out: &mut BTreeSet<String>) {
    let b: Vec<char> = expr
        .trim_matches(|c: char| c == '-' || c.is_whitespace())
        .chars()
        .collect();
    let mut expect_fn = true;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c == '"' || c == '`' {
            let q = c;
            i += 1;
            while i < b.len() && b[i] != q {
                if q == '"' && b[i] == '\\' {
                    i += 1;
                }
                i += 1;
            }
            i += 1;
            expect_fn = false;
        } else if c == '.' || c == '$' {
            i += 1;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_' || b[i] == '.') {
                i += 1;
            }
            expect_fn = false;
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '.' || b[i] == '_') {
                i += 1;
            }
            expect_fn = false;
        } else if c == '(' || c == '|' {
            expect_fn = true;
            i += 1;
        } else if c == ')' || c == ',' || c == ':' || c == '=' {
            i += 1;
        } else if c.is_alphabetic() || c == '_' {
            let start = i;
            while i < b.len() && (b[i].is_alphanumeric() || b[i] == '_') {
                i += 1;
            }
            let w: String = b[start..i].iter().collect();
            if expect_fn
                && !SUPPORTED_TPL.contains(&w.as_str())
                && !matches!(w.as_str(), "true" | "false")
            {
                out.insert(format!("tpl:{w}"));
            }
            expect_fn = false;
        } else {
            i += 1;
        }
    }
}

/// Option defaults a definition declares in `settings:`, as template text.
/// `{{ .Config.x }}` renders these; a missing key renders empty (and an empty
/// `.Config.x` is what an `if` treats as false).
pub fn config_defaults(def: &Yaml) -> std::collections::BTreeMap<String, String> {
    let mut out = std::collections::BTreeMap::new();
    let lists: Vec<&Yaml> = match get(def, "settings") {
        Some(Yaml::Array(_)) => vec![get(def, "settings").unwrap()],
        Some(Yaml::Object(groups)) => groups.values().collect(),
        _ => Vec::new(),
    };
    for list in lists {
        for it in list.as_array().into_iter().flatten() {
            let Some(name) = get(it, "name").and_then(Yaml::as_str) else {
                continue;
            };
            let val = match get(it, "default") {
                Some(Yaml::String(s)) => s.clone(),
                Some(Yaml::Bool(b)) => b.to_string(),
                Some(Yaml::Number(n)) => n.to_string(),
                _ => continue,
            };
            out.insert(name.to_string(), val);
        }
    }
    // `.Config.sitelink` is Jackett's built-in name for the indexer's first
    // link (yts/nekobt rewrite absolute URLs with it).
    if !out.contains_key("sitelink")
        && let Some(link) = get(def, "links")
            .and_then(Yaml::as_array)
            .and_then(|l| l.first())
            .and_then(Yaml::as_str)
    {
        // With its trailing slash, as the definitions concatenate it with
        // relative paths (`{{ .Config.sitelink }}description.php`).
        out.insert("sitelink".into(), link.to_string());
    }
    out
}

fn audit_one(dir: &Path, file: &str, a: &mut Audit) {
    let text = match fs::read_to_string(dir.join(file)) {
        // torrent-pirat.yml (and a few others) start with a UTF-8 BOM.
        Ok(t) => t.trim_start_matches('\u{feff}').to_string(),
        Err(e) => {
            a.errors.push(format!("{file}: {e}"));
            return;
        }
    };
    let v: Yaml = match serde_saphyr::from_str(&text) {
        Ok(v) => v,
        Err(e) => {
            a.errors.push(format!("{file}: {e}"));
            return;
        }
    };
    if get(&v, "type").and_then(Yaml::as_str) != Some("public") {
        a.private += 1;
        return;
    }
    a.public += 1;
    let id = get(&v, "id")
        .and_then(Yaml::as_str)
        .map(str::to_string)
        .unwrap_or_else(|| file.trim_end_matches(".yml").to_string());
    let mut s = BTreeSet::new();
    if get(&v, "login").is_some() {
        s.insert("login".to_string());
    }
    if get(&v, "certificates").is_some() {
        s.insert("certificates".to_string());
    }
    scan_yaml(&v, &mut s);
    if s.is_empty() {
        a.runnable += 1;
    }
    a.defs.push(DefAudit {
        id,
        unsupported: s.into_iter().collect(),
    });
}

/// Catalogue metadata for a settings UI: every public definition's identity
/// plus its editable `settings:` inputs (in file order). `/` list is flattened
/// like `config_defaults` does; private/unparsable files are skipped.
pub fn definitions_meta(dir: &Path) -> Vec<serde_json::Value> {
    let mut files: Vec<String> = match fs::read_dir(dir) {
        Ok(it) => it
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".yml"))
            .collect(),
        Err(_) => return Vec::new(),
    };
    files.sort();
    let mut out = Vec::new();
    for f in &files {
        let id = f.trim_end_matches(".yml");
        let Ok(def) = load_def(&dir.join(f), id) else {
            continue;
        };
        let categories: Vec<String> = get(&def, "caps")
            .and_then(|c| get(c, "categories"))
            .and_then(Yaml::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|c| get(c, "name").and_then(Yaml::as_str))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        out.push(serde_json::json!({
            "id": id,
            "name": get(&def, "name").and_then(Yaml::as_str).unwrap_or(id),
            "description": get(&def, "description").and_then(Yaml::as_str).unwrap_or(""),
            "language": get(&def, "language").and_then(Yaml::as_str).unwrap_or(""),
            "categories": categories,
            "settings": settings_meta(&def),
        }));
    }
    out
}

/// The `settings:` inputs of one definition, flattened and typed for a form:
/// `{name, type, label, default, options}` (`default` is a string or null;
/// `options` maps value -> display label for `select` inputs).
fn settings_meta(def: &Yaml) -> Vec<serde_json::Value> {
    let lists: Vec<&Yaml> = match get(def, "settings") {
        Some(Yaml::Array(_)) => vec![get(def, "settings").unwrap()],
        Some(Yaml::Object(groups)) => groups.values().collect(),
        _ => Vec::new(),
    };
    let mut out = Vec::new();
    for list in lists {
        for it in list.as_array().into_iter().flatten() {
            let Some(name) = get(it, "name").and_then(Yaml::as_str) else {
                continue;
            };
            let default = match get(it, "default") {
                Some(Yaml::String(s)) => s.clone(),
                Some(Yaml::Bool(b)) => b.to_string(),
                Some(Yaml::Number(n)) => n.to_string(),
                _ => String::new(),
            };
            let has_default = get(it, "default").is_some();
            let mut options = serde_json::Map::new();
            if let Some(Yaml::Object(opts)) = get(it, "options") {
                for (k, v) in opts {
                    if let Some(s) = v.as_str() {
                        options.insert(k.clone(), serde_json::Value::String(s.to_string()));
                    }
                }
            }
            out.push(serde_json::json!({
                "name": name,
                "type": get(it, "type").and_then(Yaml::as_str).unwrap_or("text"),
                "label": get(it, "label").and_then(Yaml::as_str).unwrap_or(name),
                "default": if has_default { serde_json::Value::String(default) } else { serde_json::Value::Null },
                "options": options,
            }));
        }
    }
    out
}

pub fn audit_dir(dir: &Path) -> Audit {
    let mut a = Audit {
        total: 0,
        public: 0,
        private: 0,
        runnable: 0,
        defs: Vec::new(),
        errors: Vec::new(),
    };
    let mut files: Vec<String> = match fs::read_dir(dir) {
        Ok(it) => it
            .filter_map(|e| e.ok())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".yml"))
            .collect(),
        Err(e) => {
            a.errors.push(format!("{}: {e}", dir.display()));
            return a;
        }
    };
    files.sort();
    a.total = files.len();
    for f in &files {
        audit_one(dir, f, &mut a);
    }
    a.defs.sort_by(|x, y| x.id.cmp(&y.id));
    a
}

/// Picker label → the ids the definition's `caps.categories` lists for it.
/// `All` (or an unknown label) asks for no category, never zero rows.
pub(crate) fn cat_ids(def: &Yaml, cat: &str) -> Vec<String> {
    if cat.is_empty() || cat.eq_ignore_ascii_case("all") {
        return Vec::new();
    }
    let mut out = Vec::new();
    let Some(list) = get(def, "caps")
        .and_then(|c| get(c, "categories"))
        .and_then(Yaml::as_array)
    else {
        return out;
    };
    for c in list {
        let name = get(c, "name").and_then(Yaml::as_str).unwrap_or_default();
        if name.eq_ignore_ascii_case(cat) {
            if let Some(id) = get(c, "id").and_then(Yaml::as_str) {
                out.push(id.to_string());
            }
            for sub in get(c, "subcategories")
                .and_then(Yaml::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(id) = get(sub, "id").and_then(Yaml::as_str) {
                    out.push(id.to_string());
                }
            }
        }
    }
    out
}

/// Definition file for an id. A few ids differ in case from their file name
/// (`aniRena` → `anirena.yml`), so fall back to a case-insensitive match.
pub(crate) fn def_path(dir: &Path, id: &str) -> PathBuf {
    let exact = dir.join(format!("{id}.yml"));
    if exact.exists() {
        return exact;
    }
    fs::read_dir(dir)
        .ok()
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case(&format!("{id}.yml")))
        })
        .unwrap_or(exact)
}

/// Parse one definition file; only `type: public` is supported.
pub(crate) fn load_def(path: &Path, id: &str) -> Result<Yaml, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("{id}: {e}"))?;
    let def: Yaml = serde_saphyr::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("{id}: {e}"))?;
    if get(&def, "type").and_then(Yaml::as_str) != Some("public") {
        return Err(format!(
            "{id}: only `type: public` definitions are supported"
        ));
    }
    Ok(def)
}
/// Ids of the definitions whose audit is clean (nothing unsupported).
pub(crate) fn runnable_ids(dir: &Path) -> Vec<String> {
    let a = crate::defs::audit_dir(dir);
    a.defs
        .into_iter()
        .filter(|d| d.unsupported.is_empty())
        .map(|d| d.id)
        .collect()
}

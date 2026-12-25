use crate::defs::*;
use crate::engine::*;
use crate::extract;
use crate::{Client, Config};
use serde_json::Value as Yaml;
use std::fs;
use std::path::Path;

fn cx(fs: &str) -> Client {
    Client::new(Config {
        flaresolverr_url: fs.to_string(),
        ..Config::default()
    })
}

fn audit_text(y: &str) -> Vec<String> {
    static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("tx-cg-{}-{n}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("x.yml"), y).unwrap();
    let a = audit_dir(&dir);
    let _ = fs::remove_dir_all(&dir);
    a.defs
        .into_iter()
        .next()
        .map(|d| d.unsupported)
        .unwrap_or_default()
}

#[test]
fn flags_unknown_templates_and_filters_but_not_variables() {
    let u = audit_text(
        "id: x\ntype: public\nsearch:\n  paths:\n    - path: '{{ if and (.Keywords) (eq .Config.sort .False) }}a{{ else }}b{{ end }}'\n  rows:\n    selector: '{{ join .Categories \",\" }}'\n  fields:\n    title:\n      selector: a\n      filters:\n        - name: re_replace\n          args: ['a', 'b']\n        - name: frobnicate\n        - name: info_flaresolverr\n",
    );
    assert_eq!(u, vec!["filter:frobnicate".to_string()]);
}

#[test]
fn range_and_re_replace_templates_are_supported() {
    let u = audit_text(
        "id: x\ntype: public\nsearch:\n  paths:\n    - path: '{{ range .Categories }}{{.}}{{ end }}{{ re_replace .K \"a\" \"b\" }}'\n",
    );
    assert!(u.is_empty(), "{u:?}");
}

#[test]
fn raw_input_fragment_is_appended_verbatim() {
    let def: Yaml = serde_saphyr::from_str(
        r#"
id: t
type: public
search:
  paths:
    - path: index.php
  inputs:
    $raw: "{{ range .Categories }}f[]={{.}}&{{end}}"
    o: "desc"
  rows:
    selector: tr
  fields:
    title:
      selector: a
"#,
    )
    .unwrap();
    let cfg = std::collections::BTreeMap::new();
    let cats = vec!["1".to_string(), "42".to_string()];
    let url = append_inputs(&def, "https://x/".into(), &cfg, "matrix", &cats, 0);
    assert_eq!(url, "https://x/?f[]=1&f[]=42&&o=desc");
}

#[test]
fn disabled_ids_are_skipped_by_search_all_but_single_search_still_runs() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut buf = [0u8; 4096];
            let n = c.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).into_owned();
            let title = if req.contains("which=a") {
                "Row A"
            } else {
                "Row B"
            };
            let body = format!("<table><tr><td><a href=\"/t\">{title}</a></td></tr></table>");
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    let root = std::env::temp_dir().join(format!("tx-cg-dis-{}", std::process::id()));
    let defs = root.join("definitions");
    fs::create_dir_all(&defs).unwrap();
    fs::write(root.join("fetched_at"), "9999999999").unwrap();
    for id in ["a", "b"] {
        let yaml = format!(
            "id: {id}\ntype: public\nlinks:\n  - {base}/\nsearch:\n  paths:\n    - path: \"which={id}\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        );
        fs::write(defs.join(format!("{id}.yml")), yaml).unwrap();
    }
    let mut cfg = Config {
        defs_dir: defs.clone(),
        ..Config::default()
    };
    let all = Client::new(cfg.clone()).search_all("x", "All").unwrap();
    assert_eq!(all.len(), 2, "both defs answer before disable");
    cfg.disabled.insert("a".to_string());
    let cx = Client::new(cfg);
    let one = cx.search_all("x", "All").unwrap();
    assert_eq!(one.len(), 1, "disabled def skipped: {one:?}");
    assert_eq!(one[0].title, "Row B");
    assert_eq!(cx.search("a", "x", "All").unwrap()[0].title, "Row A");
    let _ = fs::remove_dir_all(&root);
}

#[test]
fn config_override_beats_definition_default_and_meta_lists_settings() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let live = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut buf = [0u8; 2048];
            let _ = c.read(&mut buf);
            let body = "<table><tr><td><a href=\"/t/1\">Overridden Row</a></td></tr></table>";
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    let yaml = "id: t\ntype: public\nlinks:\n  - http://127.0.0.1:1/\nsettings:\n  - name: base\n    type: text\n    label: Base URL\n    default: \"http://127.0.0.1:1\"\nsearch:\n  paths:\n    - path: \"{{ .Config.base }}/search?q={{ .Keywords }}\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n";
    let def: Yaml = serde_saphyr::from_str(yaml).unwrap();
    let mut cfg = Config::default();
    // The definition's default points at a dead port and fails.
    assert!(fetch_def(&Client::new(cfg.clone()), &def, "t", "x", "All", 3).is_err());
    cfg.config
        .entry("t".into())
        .or_default()
        .insert("base".into(), live);
    let rows = fetch_def(&Client::new(cfg), &def, "t", "x", "All", 3).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Overridden Row");

    let dir = std::env::temp_dir().join(format!("tx-cg-meta-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("t.yml"), yaml).unwrap();
    let meta = definitions_meta(&dir);
    let _ = fs::remove_dir_all(&dir);
    assert_eq!(meta.len(), 1);
    assert_eq!(meta[0]["id"], "t");
    assert_eq!(meta[0]["settings"][0]["name"], "base");
    assert_eq!(meta[0]["settings"][0]["type"], "text");
    assert_eq!(meta[0]["settings"][0]["label"], "Base URL");
}

#[test]
fn flaresolverr_fallback_solves_a_challenged_definition() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let fs_url = format!("http://{}", l.local_addr().unwrap());
    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let seen2 = seen.clone();
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut buf = [0u8; 8192];
            let n = c.read(&mut buf).unwrap_or(0);
            *seen2.lock().unwrap() = String::from_utf8_lossy(&buf[..n]).into_owned();
            let body = serde_json::json!({
                    "status": "ok",
                    "solution": {"response": "<html><body><table><tr><td><a href=\"/torrent/1\">Solved Title</a></td></tr></table></body></html>"}
                })
                .to_string();
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
        }
    });
    let def: Yaml = serde_saphyr::from_str(
        r#"
id: t
type: public
links:
  - https://example.test/
settings:
  - name: info_flaresolverr
    type: info_flaresolverr
search:
  paths:
    - path: "http://127.0.0.1:1/?q={{ .Keywords }}"
  rows:
    selector: tr
  fields:
    title:
      selector: a
    details:
      selector: a
      attribute: href
"#,
    )
    .unwrap();
    assert!(needs_flaresolverr(&def));
    // No solver configured: surface the direct failure and say what to set.
    let err = fetch_def(&cx(""), &def, "t", "x", "All", 3).unwrap_err();
    assert!(err.contains("flaresolverr_url"), "{err}");
    // With a solver: the solved HTML is extracted.
    let rows = fetch_def(&cx(&fs_url), &def, "t", "x", "All", 3).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Solved Title");
    let req = seen.lock().unwrap().clone();
    assert!(req.contains("request.get"), "{req}");
    assert!(req.contains("127.0.0.1:1"), "{req}");
    // A definition without the marker never consults the solver.
    let plain = serde_saphyr::from_str::<Yaml>(
            "id: p\ntype: public\nsearch:\n  paths:\n    - path: \"http://127.0.0.1:1/\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n",
        )
        .unwrap();
    assert!(!needs_flaresolverr(&plain));
}

#[test]
fn cloudflare_challenge_page_triggers_solver_without_marker() {
    use std::io::{Read, Write};

    fn serve(status: &'static str, body: String) -> String {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", l.local_addr().unwrap());
        std::thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { break };
                let mut buf = [0u8; 8192];
                let _ = c.read(&mut buf);
                let _ = write!(
                    c,
                    "HTTP/1.1 {status}\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }
    let challenged = serve(
        "403 Forbidden",
        "<html><title>Just a moment...</title><body>cf-chl</body></html>".into(),
    );
    let fs = serve(
            "200 OK",
            serde_json::json!({
                "status": "ok",
                "solution": {"response": "<html><table><tr><td><a href=\"/t/1\">Solved Unmarked</a></td></tr></table></html>"}
            })
            .to_string(),
        );
    let def: Yaml = serde_saphyr::from_str(&format!(
            "id: u\ntype: public\nlinks:\n  - https://example.test/\nsearch:\n  paths:\n    - path: \"{challenged}/search\"\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        ))
        .unwrap();
    assert!(!needs_flaresolverr(&def));
    let err = fetch_def(&cx(""), &def, "u", "x", "All", 3).unwrap_err();
    assert!(
        err.contains("Cloudflare challenge") && err.contains("flaresolverr_url"),
        "{err}"
    );
    let rows = fetch_def(&cx(&fs), &def, "u", "x", "All", 3).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Solved Unmarked");
}

#[test]
fn def_path_falls_back_to_case_insensitive_file_name() {
    let d = std::env::temp_dir().join(format!("tx-defpath-{}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    fs::write(d.join("anirena.yml"), "id: aniRena\ntype: public\n").unwrap();
    assert!(def_path(&d, "aniRena").ends_with("anirena.yml"));
    assert!(def_path(&d, "missing").ends_with("missing.yml"));
    let _ = fs::remove_dir_all(&d);
}

#[test]
fn relative_path_falls_back_to_the_next_link() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let ok = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut buf = [0u8; 8192];
            let _ = c.read(&mut buf);
            let body = "<table><tr><td><a href=\"/t/9\">Second Link Title</a></td></tr></table>";
            let _ = write!(
                c,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    let def: Yaml = serde_saphyr::from_str(&format!(
            "id: l\ntype: public\nlinks:\n  - http://127.0.0.1:1/\n  - {ok}/\nsearch:\n  paths:\n    - path: search/{{{{ .Keywords }}}}\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n    details:\n      selector: a\n      attribute: href\n"
        ))
        .unwrap();
    let rows = fetch_def(&cx(""), &def, "l", "ubuntu", "All", 3).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Second Link Title");
    // Details resolve against the link that answered, not links[0].
    assert!(
        rows[0].details.as_deref().unwrap().starts_with(&ok),
        "{:?}",
        rows[0].details
    );
}

#[test]
fn cold_403_is_retried_with_a_cookie_primed_session() {
    use std::io::{Read, Write};
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for c in l.incoming() {
            let Ok(mut c) = c else { break };
            let mut buf = [0u8; 8192];
            let n = c.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
            if path == "/" {
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nSet-Cookie: sid=ok; Path=/\r\nContent-Length: 2\r\nConnection: close\r\n\r\nhi"
                );
            } else if req.to_lowercase().contains("cookie: sid=ok") {
                let body = "<table><tr><td><a href=\"/t/1\">Primed Title</a></td></tr></table>";
                let _ = write!(
                    c,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            } else {
                let body = "<title>403 - Search from the site's pages</title>";
                let _ = write!(
                    c,
                    "HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        }
    });
    let def: Yaml = serde_saphyr::from_str(&format!(
            "id: v\ntype: public\nlinks:\n  - {base}/\nsearch:\n  paths:\n    - path: search\n  inputs:\n    q: \"{{{{ .Keywords }}}}\"\n    m: load\n  rows:\n    selector: tr\n  fields:\n    title:\n      selector: a\n"
        ))
        .unwrap();
    let rows = fetch_def(&cx(""), &def, "v", "ubuntu", "All", 3).unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Primed Title");
}

#[test]
fn address_page_rotating_subdomain_matches_the_page_js() {
    let page = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/cardigann/52bt-address-page.html"),
    )
    .unwrap();
    let (domains, interval, len, salt) = address_page_config(&page).unwrap();
    assert_eq!(domains, vec!["529075.xyz", "529076.xyz"]);
    assert_eq!((interval, len, salt.as_str()), (30, 8, "address-page-2026"));
    let hosts = rotating_hosts(&domains, interval, len, &salt, 1_766_400_000_000);
    // Computed by running the page's own seededCode() in node at slot 981333.
    assert_eq!(
        hosts,
        vec![
            "jyxczsz3.529075.xyz".to_string(),
            "zrq36cy7.529076.xyz".to_string()
        ]
    );
}

#[test]
fn fixture_52bt_search_page_yields_rows() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/cardigann");
    let yml = crate::testutil::def_text("52bt.yml");
    let def: Yaml = serde_saphyr::from_str(yml.trim_start_matches('\u{feff}')).unwrap();
    let cfg = config_defaults(&def);
    let body = fs::read_to_string(dir.join("52bt-ubuntu.html")).unwrap();
    let rows = extract::extract(&def, &body, &cfg, "ubuntu", &[]);
    assert!(!rows.is_empty(), "52bt search page parsed to zero rows");
}

#[test]
fn cloudflare_access_denied_page_is_a_failure() {
    let denied = "<title>Access denied | torrentbyte.cc used Cloudflare to restrict \
                      access | torrentbyte.cc | Cloudflare</title>";
    assert!(looks_like_browser_error(denied));
    assert!(!looks_like_browser_error("<title>ubuntu - 52BT</title>"));
}

#[test]
fn path_inputs_override_search_level_inputs() {
    let def: Yaml = serde_saphyr::from_str(
        r#"
id: t
type: public
search:
  paths:
    - path: /
      inputs:
        q: "{{ .Keywords }}"
  inputs:
    f: "0"
    q: "ignored"
  rows:
    selector: tr
  fields:
    title:
      selector: a
"#,
    )
    .unwrap();
    let cfg = std::collections::BTreeMap::new();
    let url = append_inputs(&def, "https://x/".into(), &cfg, "matrix", &[], 0);
    assert_eq!(url, "https://x/?f=0&q=matrix");
}

#[test]
fn runnable_ids_skips_a_blocked_definition() {
    let dir = crate::testutil::defs_dir();
    assert_eq!(
        runnable_ids(&dir),
        vec![
            "1337x".to_string(),
            "52bt".to_string(),
            "thepiratebay".to_string(),
            "yts".to_string()
        ]
    );
}

#[test]
fn jackett_category_labels_survive_matches_cat() {
    let keep = |cat: &str, label: &str| {
        let d = label.replacen('/', " / ", 1);
        crate::util::matches_cat(cat, Some(&d))
    };
    assert!(keep("Movies", "Movies/HD"));
    assert!(keep("TV", "TV/HD"));
    assert!(keep("PC Games", "PC/Games"));
    assert!(keep("Software", "PC/Other"));
    assert!(!keep("TV", "Movies/HD"));
}

#[test]
fn fixture_1337x_audit_is_pinned() {
    let dir = crate::testutil::defs_dir();
    let a = audit_dir(&dir);
    assert_eq!(a.public, 4, "{:?}", a.errors);
    let by_id = |id: &str| -> Vec<String> {
        a.defs
            .iter()
            .find(|d| d.id == id)
            .map(|d| d.unsupported.clone())
            .unwrap_or_default()
    };
    // 1337x's Cloudflare marker is handled by the FlareSolverr fallback now.
    assert!(
        by_id("1337x").is_empty(),
        "1337x audit changed: {:?}",
        by_id("1337x")
    );
    assert!(
        by_id("thepiratebay").is_empty(),
        "thepiratebay is the runnable smoke target"
    );
}

//! `cardigann-server` — thin HTTP JSON facade over the engine so non-Rust apps
//! and Docker deployments can search without linking the library.
//!
//! Routes (all JSON):
//!   GET  /health                     -> {"status":"ok","definitions":N}
//!   GET  /audit                      -> Audit
//!   POST /sync                       -> {"definitions":N}
//!   GET  /search?q=&id=&cat=&limit=  -> {"query","id","count","rows":[...]}
//!   GET  /definitions                -> runnable ids
//!
//! Env: CARDIGANN_BIND (0.0.0.0), CARDIGANN_PORT (8080), CARDIGANN_DIR,
//! CARDIGANN_FLARESOLVERR_URL, CARDIGANN_TIMEOUT.

use cardigann::{Client, Config, util::urldecode};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;

fn query_params(qs: &str) -> BTreeMap<String, String> {
    qs.split('&')
        .filter_map(|kv| {
            let (k, v) = kv.split_once('=').unwrap_or((kv, ""));
            (!k.is_empty()).then(|| (urldecode(k), urldecode(v)))
        })
        .collect()
}

fn respond(mut s: TcpStream, status: u16, body: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Internal Server Error",
    };
    let _ = write!(
        s,
        "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\nAccess-Control-Allow-Origin: *\r\n\r\n{body}",
        body.len()
    );
}

fn handle(cx: &Client, mut s: TcpStream) {
    let mut buf = [0u8; 16 * 1024];
    let n = s.read(&mut buf).unwrap_or(0);
    if n == 0 {
        return;
    }
    let req = String::from_utf8_lossy(&buf[..n]).to_string();
    let line = req.lines().next().unwrap_or("");
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts.next().unwrap_or("/");
    let (path, qs) = target.split_once('?').unwrap_or((target, ""));
    let p = query_params(qs);
    let json = |v: serde_json::Value| v.to_string();
    match (method, path) {
        ("GET", "/health") => {
            let n = cx.runnable_ids().len();
            respond(
                s,
                200,
                &json(serde_json::json!({"status": "ok", "definitions": n})),
            );
        }
        ("GET", "/definitions") => {
            let ids: Vec<String> = cx.runnable_ids();
            respond(
                s,
                200,
                &json(serde_json::json!({"count": ids.len(), "ids": ids})),
            );
        }
        ("GET", "/audit") => {
            let a = cx.audit();
            respond(s, 200, &json(serde_json::to_value(a).unwrap_or_default()));
        }
        ("POST", "/sync") => match cx.sync(true) {
            Ok(n) => respond(s, 200, &json(serde_json::json!({"definitions": n}))),
            Err(e) => respond(s, 500, &json(serde_json::json!({"error": e}))),
        },
        ("GET", "/search") => {
            let q = p
                .get("q")
                .map(String::as_str)
                .unwrap_or("")
                .trim()
                .to_string();
            if q.is_empty() {
                respond(s, 400, &json(serde_json::json!({"error": "missing q"})));
                return;
            }
            let cat = p.get("cat").map(String::as_str).unwrap_or("All");
            let id = p.get("id").map(String::as_str).unwrap_or("");
            let limit: usize = p.get("limit").and_then(|v| v.parse().ok()).unwrap_or(100);
            let res = if id.is_empty() {
                if let Err(e) = cx.sync(false) {
                    eprintln!("sync: {e}");
                }
                cx.search_all(&q, cat)
            } else {
                cx.search(id, &q, cat)
            };
            match res {
                Ok(mut rows) => {
                    rows.truncate(limit);
                    respond(
                        s,
                        200,
                        &json(serde_json::json!({
                            "query": q, "id": id, "cat": cat,
                            "count": rows.len(), "rows": rows,
                        })),
                    );
                }
                Err(e) => respond(s, 500, &json(serde_json::json!({"error": e}))),
            }
        }
        _ => respond(s, 404, &json(serde_json::json!({"error": "not found"}))),
    }
}

fn main() {
    let bind = std::env::var("CARDIGANN_BIND").unwrap_or_else(|_| "0.0.0.0".into());
    let port = std::env::var("CARDIGANN_PORT").unwrap_or_else(|_| "8080".into());
    let addr = format!("{bind}:{port}");
    let cx = Arc::new(Client::new(Config::from_env()));
    let listener = match TcpListener::bind(&addr) {
        Ok(l) => l,
        Err(e) => {
            eprintln!("cardigann-server: bind {addr}: {e}");
            std::process::exit(1);
        }
    };
    eprintln!(
        "cardigann-server listening on http://{addr} (definitions: {})",
        cx.cfg.defs_dir.display()
    );
    for conn in listener.incoming() {
        let Ok(s) = conn else { continue };
        let cx = Arc::clone(&cx);
        std::thread::spawn(move || handle(&cx, s));
    }
}

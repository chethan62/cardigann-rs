//! `cardigann` command line: search, audit, sync, list.

use cardigann::{Audit, Client, Config, Torrent};
use std::collections::BTreeMap;

const HELP: &str = "cardigann — Cardigann (Jackett YAML) public indexer engine

USAGE:
  cardigann search <query> [--id <definition>] [--cat <name>] [--json]
                           [--timeout <secs>] [--dir <definitions>] [--flaresolverr <url>]
  cardigann audit [--json] [--refresh] [--dir <definitions>]
  cardigann sync [--force] [--dir <definitions>]
  cardigann list [--dir <definitions>]
  cardigann version

search  without --id fans out over every runnable public definition
        --json prints one array of rows on stdout, otherwise a short table
audit   reports which definitions fit the supported subset
sync    fetches/refreshes the definitions cache from Jackett's GitHub
list    prints runnable definition ids (one per line)

Environment: CARDIGANN_DIR, CARDIGANN_FLARESOLVERR_URL, CARDIGANN_TIMEOUT";

fn cfg_from(args: &[String]) -> Config {
    let mut c = Config::from_env();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--dir" if i + 1 < args.len() => {
                c.defs_dir = args[i + 1].clone().into();
                i += 1;
            }
            "--flaresolverr" if i + 1 < args.len() => {
                c.flaresolverr_url = args[i + 1].clone();
                i += 1;
            }
            "--timeout" if i + 1 < args.len() => {
                if let Ok(n) = args[i + 1].parse::<u64>() {
                    c.timeout_secs = n.clamp(1, 120);
                }
                i += 1;
            }
            _ => {}
        }
        i += 1;
    }
    c
}

fn print_audit(a: &Audit, json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(a).unwrap_or_default());
        return;
    }
    println!(
        "definitions: {} total, {} public, {} runnable ({} private skipped)",
        a.total, a.public, a.runnable, a.private
    );
    println!("blocked public definitions:");
    for d in a.defs.iter().filter(|d| !d.unsupported.is_empty()) {
        println!("  {:<24} {}", d.id, d.unsupported.join(", "));
    }
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for d in &a.defs {
        for u in &d.unsupported {
            *counts.entry(u.as_str()).or_default() += 1;
        }
    }
    let mut c: Vec<(&str, usize)> = counts.into_iter().collect();
    c.sort_by(|x, y| y.1.cmp(&x.1).then(x.0.cmp(y.0)));
    println!("unsupported features (public defs):");
    for (f, n) in c {
        println!("  {n:>3}  {f}");
    }
    for e in &a.errors {
        eprintln!("cardigann: {e}");
    }
}

fn print_rows(rows: &[Torrent], json: bool) {
    if json {
        println!("{}", serde_json::to_string_pretty(rows).unwrap_or_default());
        return;
    }
    for r in rows {
        println!(
            "{}\t{}\tS:{}\t{}",
            r.title,
            r.size.map_or("-".to_string(), |s| s.to_string()),
            r.seeders.map_or("-".to_string(), |s| s.to_string()),
            r.tracker.as_deref().unwrap_or("-")
        );
    }
    eprintln!("{} rows", rows.len());
}

fn main() {
    // `cardigann ... | head` should stop quietly, not panic on EPIPE.
    #[cfg(unix)]
    unsafe {
        libc::signal(libc::SIGPIPE, libc::SIG_DFL);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let cmd = args.first().map(String::as_str).unwrap_or("");
    let rest = &args[args.len().min(1)..];
    match cmd {
        "" | "-h" | "--help" | "help" => println!("{HELP}"),
        "version" | "--version" | "-V" => println!("cardigann {}", env!("CARGO_PKG_VERSION")),
        "search" => {
            let query: Vec<&String> = rest.iter().take_while(|a| !a.starts_with("--")).collect();
            let query = query
                .iter()
                .map(|s| s.as_str())
                .collect::<Vec<_>>()
                .join(" ");
            if query.is_empty() {
                eprintln!("cardigann: search needs a query\n\n{HELP}");
                std::process::exit(2);
            }
            let json = rest.iter().any(|a| a == "--json");
            let id = rest
                .iter()
                .position(|a| a == "--id")
                .and_then(|p| rest.get(p + 1).cloned());
            let cat = rest
                .iter()
                .position(|a| a == "--cat")
                .and_then(|p| rest.get(p + 1).cloned())
                .unwrap_or_else(|| "All".to_string());
            let cx = Client::new(cfg_from(rest));
            let res = match id.as_deref() {
                Some(id) => cx.search(id, &query, &cat),
                None => {
                    if let Err(e) = cx.sync(false) {
                        eprintln!("cardigann: sync: {e}");
                    }
                    cx.search_all(&query, &cat)
                }
            };
            match res {
                Ok(rows) => print_rows(&rows, json),
                Err(e) => {
                    eprintln!("cardigann: {e}");
                    std::process::exit(2);
                }
            }
        }
        "audit" => {
            let cx = Client::new(cfg_from(rest));
            let refresh = rest.iter().any(|a| a == "--refresh");
            if rest.iter().any(|a| a == "--dir") {
                // explicit dir: no sync
            } else if let Err(e) = cx.sync(refresh) {
                eprintln!("cardigann: sync: {e}");
            }
            print_audit(&cx.audit(), rest.iter().any(|a| a == "--json"));
        }
        "sync" => {
            let cx = Client::new(cfg_from(rest));
            match cx.sync(rest.iter().any(|a| a == "--force")) {
                Ok(n) => println!("{n} definitions in {}", cx.cfg.defs_dir.display()),
                Err(e) => {
                    eprintln!("cardigann: {e}");
                    std::process::exit(2);
                }
            }
        }
        "list" => {
            let cx = Client::new(cfg_from(rest));
            if let Err(e) = cx.sync(false) {
                eprintln!("cardigann: sync: {e}");
            }
            for id in cx.runnable_ids() {
                println!("{id}");
            }
        }
        other => {
            eprintln!("cardigann: unknown command `{other}`\n\n{HELP}");
            std::process::exit(2);
        }
    }
}

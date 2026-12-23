//! Test fixtures from Jackett's GPL-2.0 definition set.
//!
//! The definitions are never committed here; tests download them at a pinned
//! Jackett commit into `target/cardigann-defs/` (or `$CARDIGANN_TEST_DEFS`).

use std::fs;
use std::path::PathBuf;

const JACKETT_REV: &str = "c3bfb53d0e8564592b85b3009165fe35ed0567f2";
const RAW: &str = "https://raw.githubusercontent.com/Jackett/Jackett";

const DEFS: &[&str] = &["1337x.yml", "52bt.yml", "thepiratebay.yml", "yts.yml"];

pub fn defs_dir() -> PathBuf {
    let dir = match std::env::var("CARDIGANN_TEST_DEFS") {
        Ok(d) => d.into(),
        Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/cardigann-defs"),
    };
    for name in DEFS {
        ensure(&dir, name);
    }
    dir
}

pub fn def_text(name: &str) -> String {
    let dir = match std::env::var("CARDIGANN_TEST_DEFS") {
        Ok(d) => d.into(),
        Err(_) => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/cardigann-defs"),
    };
    ensure(&dir, name);
    fs::read_to_string(dir.join(name)).unwrap()
}

fn ensure(dir: &std::path::Path, name: &str) {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = LOCK.lock().unwrap();
    let path = dir.join(name);
    if path.exists() {
        return;
    }
    fs::create_dir_all(dir).unwrap();
    let url = format!("{RAW}/{JACKETT_REV}/src/Jackett.Common/Definitions/{name}");
    let client = reqwest::blocking::Client::builder()
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .unwrap();
    let mut last = String::new();
    for attempt in 0..4 {
        if attempt > 0 {
            std::thread::sleep(std::time::Duration::from_millis(500 * attempt));
        }
        match client
            .get(&url)
            .header("User-Agent", "cardigann-rs-tests")
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.text())
        {
            Ok(body) => {
                let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
                fs::write(&tmp, body).unwrap();
                fs::rename(&tmp, &path).unwrap();
                return;
            }
            Err(e) => last = e.to_string(),
        }
    }
    panic!("fetch {name} from Jackett: {last}");
}

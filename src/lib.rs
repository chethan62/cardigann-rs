//! # cardigann
//!
//! Clean-room Cardigann (Jackett YAML) engine for public indexers. Definitions
//! are GPL-2.0 content from Jackett and are fetched at runtime from GitHub —
//! never bundled — so this crate stays MIT.
//!
//! - [`Client`] searches one definition or fans out over every runnable one.
//! - [`Client::sync`] fetches/refreshes the definitions cache.
//! - [`Client::audit`] reports which definitions fit the supported subset.
//!
//! ```no_run
//! use cardigann::{Client, Config};
//! let mut cfg = Config::from_env();
//! cfg.flaresolverr_url = "http://127.0.0.1:8191".into();
//! let cx = Client::new(cfg);
//! let rows = cx.search("thepiratebay", "ubuntu", "All").unwrap();
//! println!("{} rows, first: {}", rows.len(), rows[0].title);
//! ```

pub mod extract;
pub mod ffi;
#[cfg(feature = "jni")]
pub mod jni_bridge;
pub mod tpl;
pub mod util;

mod defs;
mod engine;
mod model;

pub use model::{Audit, DefAudit, Torrent};

/// Streaming emitter for [`Client::search_all_stream`]: `(def_id, result)`,
/// called from worker threads as each definition finishes.
pub type StreamEmit<'a> = dyn Fn(&str, Result<Vec<Torrent>, String>) + Sync + 'a;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// Client configuration. Every field is plain data: clone it, tweak it, hand
/// it to [`Client::new`].
#[derive(Clone, Debug)]
pub struct Config {
    /// Where the YAML definitions live (synced into this dir on demand).
    pub defs_dir: PathBuf,
    /// FlareSolverr base URL (e.g. `http://127.0.0.1:8191`). Empty = off.
    pub flaresolverr_url: String,
    /// Extra links per definition id, tried before the definition's own
    /// `links:` — e.g. `magnetissimo` pointed at a local bitmagnet torznab.
    pub links: BTreeMap<String, Vec<String>>,
    /// Definition ids excluded from `search_all` / the streaming search
    /// (per-definition enable/disable); single-id `search` still runs them.
    pub disabled: BTreeSet<String>,
    /// Per-definition user overrides for the definition's `settings:` values
    /// (`{{ .Config.<key> }}`): `def_id -> key -> value`. An empty value masks
    /// the definition's default; missing keys fall back to the default.
    pub config: BTreeMap<String, BTreeMap<String, String>>,
    /// Per-definition request budget, seconds.
    pub timeout_secs: u64,
    /// User-Agent for direct requests.
    pub user_agent: String,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            defs_dir: defs::default_defs_dir(),
            flaresolverr_url: String::new(),
            links: BTreeMap::new(),
            disabled: BTreeSet::new(),
            config: BTreeMap::new(),
            timeout_secs: 15,
            user_agent: "Mozilla/5.0 (X11; Linux x86_64) cardigann-rs".to_string(),
        }
    }
}

impl Config {
    /// Read `CARDIGANN_DIR`, `CARDIGANN_FLARESOLVERR_URL`, `CARDIGANN_TIMEOUT`
    /// from the environment, falling back to defaults.
    pub fn from_env() -> Self {
        let mut c = Config::default();
        if let Ok(v) = std::env::var("CARDIGANN_DIR")
            && !v.trim().is_empty()
        {
            c.defs_dir = PathBuf::from(v);
        }
        if let Ok(v) = std::env::var("CARDIGANN_FLARESOLVERR_URL") {
            c.flaresolverr_url = v;
        }
        if let Ok(v) = std::env::var("CARDIGANN_TIMEOUT")
            && let Ok(n) = v.trim().parse::<u64>()
        {
            c.timeout_secs = n.clamp(1, 120);
        }
        c
    }
}

/// The engine handle. Holds one pooled HTTP client; cheap to create, safe to
/// share across threads (`Client` is `Send + Sync`).
pub struct Client {
    pub cfg: Config,
    pub(crate) http: reqwest::blocking::Client,
}

impl Client {
    pub fn new(cfg: Config) -> Self {
        let http = util::client_builder()
            .build()
            .unwrap_or_else(|_| reqwest::blocking::Client::new());
        Client { cfg, http }
    }

    pub fn from_env() -> Self {
        Self::new(Config::from_env())
    }

    /// Fetch/refresh the definitions cache (a day old is "fresh" unless
    /// `force`); returns how many definitions are on disk.
    pub fn sync(&self, force: bool) -> Result<usize, String> {
        defs::sync_defs(&self.http, &self.cfg.defs_dir, force)
    }

    /// Coverage report for the definitions directory.
    pub fn audit(&self) -> Audit {
        defs::audit_dir(&self.cfg.defs_dir)
    }

    /// Ids of definitions the audit marks runnable.
    pub fn runnable_ids(&self) -> Vec<String> {
        defs::runnable_ids(&self.cfg.defs_dir)
    }

    /// JSON catalogue of every public definition with its editable `settings:`
    /// inputs — what a settings UI needs to render the form.
    pub fn definitions(&self) -> String {
        serde_json::to_string(&defs::definitions_meta(&self.cfg.defs_dir))
            .unwrap_or_else(|_| "[]".into())
    }

    /// Search one definition (syncs on first use when the cache is missing).
    pub fn search(&self, id: &str, keywords: &str, cat: &str) -> Result<Vec<Torrent>, String> {
        engine::search_one(self, id, keywords, cat)
    }

    /// Search every runnable definition under one call.
    pub fn search_all(&self, keywords: &str, cat: &str) -> Result<Vec<Torrent>, String> {
        engine::search_all(self, keywords, cat)
    }

    /// Streaming fan-out: calls `emit(def_id, result)` from worker threads as
    /// each runnable definition finishes (rows or an error per definition).
    /// `cancel` is checked before each definition starts. Returns how many
    /// definitions answered; the caller aggregates.
    pub fn search_all_stream(
        &self,
        keywords: &str,
        cat: &str,
        cancel: &std::sync::atomic::AtomicBool,
        emit: &StreamEmit<'_>,
    ) -> Result<usize, String> {
        engine::search_all_stream(self, keywords, cat, cancel, emit)
    }

    /// Load one definition file as JSON (for callers that want to inspect it).
    pub fn definition(&self, id: &str) -> Result<serde_json::Value, String> {
        let path = defs::def_path(&self.cfg.defs_dir, id);
        defs::load_def(&path, id)
    }
}

#[cfg(test)]
mod testutil;

#[cfg(test)]
mod tests;

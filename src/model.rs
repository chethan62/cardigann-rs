//! Public data types.

use serde::{Deserialize, Serialize};

/// One search result row. Field names mirror common feed conventions so a JSON
/// consumer can map them straight onto an app's `TorrentResult`.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
pub struct Torrent {
    #[serde(default)]
    pub title: String,
    /// Indexer display name (the definition's `name:`).
    pub tracker: Option<String>,
    pub category_desc: Option<String>,
    pub size: Option<u64>,
    pub seeders: Option<u32>,
    pub peers: Option<u32>,
    pub publish_date: Option<String>,
    pub magnet_uri: Option<String>,
    /// Direct download URL (`.torrent`), when the source gives one.
    pub link: Option<String>,
    pub details: Option<String>,
    /// Other trackers that carry the same infohash (filled by the caller's
    /// dedupe, never parsed from a feed).
    #[serde(skip)]
    pub also_on: Vec<String>,
}

/// Per-definition audit entry: `unsupported` empty means the definition runs.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct DefAudit {
    pub id: String,
    pub unsupported: Vec<String>,
}

/// Coverage report over a definitions directory.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Audit {
    pub total: usize,
    pub public: usize,
    pub private: usize,
    pub runnable: usize,
    pub defs: Vec<DefAudit>,
    pub errors: Vec<String>,
}

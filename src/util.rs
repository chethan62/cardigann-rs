//! Small shared helpers: percent-encoding, magnet URIs, category buckets, time
//! and the HTTP client builder.

/// Percent-encode UTF-8 bytes (not code points); space becomes `+`
/// (application/x-www-form-urlencoded).
pub fn urlenc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Percent-decode a query-string component (`+` → space, `%XX` bytes).
pub fn urldecode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < b.len() => match u8::from_str_radix(&s[i + 1..i + 3], 16) {
                Ok(v) => {
                    out.push(v);
                    i += 3;
                }
                Err(_) => {
                    out.push(b'%');
                    i += 1;
                }
            },
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Trackers attached to every magnet synthesised from a bare info hash.
const TRACKERS: [&str; 6] = [
    "udp://tracker.opentrackr.org:1337/announce",
    "udp://open.stealth.si:80/announce",
    "udp://tracker.torrent.eu.org:451/announce",
    "udp://explodie.org:6969/announce",
    "udp://tracker.openbittorrent.com:80/announce",
    "udp://tracker.dler.org:6969/announce",
];

/// Build a magnet URI from an infohash and a display name.
pub fn magnet(hash: &str, name: &str) -> String {
    let mut m = format!("magnet:?xt=urn:btih:{hash}&dn={}", urlenc(name));
    for t in TRACKERS {
        m.push_str("&tr=");
        m.push_str(&urlenc(t));
    }
    m
}

/// Does a row's category description belong in the picker's bucket?
/// `"Movies / HD"` is a movie; unknown labels filter nothing (hiding every row
/// would look like a broken search rather than an unmapped category).
pub fn matches_cat(cat: &str, desc: Option<&str>) -> bool {
    let Some(desc) = desc else {
        return cat == "All";
    };
    let d = desc.to_ascii_lowercase();
    let (group, sub) = d.split_once(" / ").unwrap_or((d.as_str(), ""));
    match cat {
        "All" => true,
        "Movies" => group == "movies",
        "TV" => group == "tv",
        "Music" => group == "audio",
        "Anime" => group == "anime",
        "Books" => group == "books",
        "XXX" => group == "xxx",
        "PC Games" => group == "pc" && sub.starts_with("game"),
        "Software" => group == "pc" && !sub.starts_with("game"),
        _ => true,
    }
}

pub(crate) fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// reqwest builder shared by every request the crate makes: 10 s connect cap,
/// bounded total budget, rustls (no OpenSSL to link against).
pub(crate) fn client_builder() -> reqwest::blocking::ClientBuilder {
    #[allow(unused_mut)]
    let mut b = reqwest::blocking::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(10))
        .timeout(std::time::Duration::from_secs(30));
    // reqwest 0.13 verifies with rustls-platform-verifier, whose Android backend
    // needs a JVM/keystore integration this crate does not ship. Bundled Mozilla
    // roots are the one store that exists on every target (same as TorrentX).
    #[cfg(target_os = "android")]
    {
        b = b.tls_certs_only(
            webpki_root_certs::TLS_SERVER_ROOT_CERTS
                .iter()
                .filter_map(|der| reqwest::Certificate::from_der(der.as_ref()).ok()),
        );
    }
    b
}

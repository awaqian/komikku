//! Conditional HTTP update validator store (`ETag` / `Last-Modified` / BLAKE3 body hash).
//!
//! Enables `304 Not Modified` fast-path during Global Library Updates, cutting bandwidth
//! and HTML re-parsing time when manga pages have not changed.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpValidatorEntry {
    pub url: String,
    pub etag: String,
    pub last_modified: String,
    pub content_hash_hex: String,
}

static ETAG_STORE: OnceLock<Mutex<HashMap<String, HttpValidatorEntry>>> = OnceLock::new();

fn store() -> &'static Mutex<HashMap<String, HttpValidatorEntry>> {
    ETAG_STORE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Inserts or updates the cached `ETag`, `Last-Modified`, and BLAKE3 content hash for `url`.
/// Returns `true` if the content hash changed (or was never seen before).
pub fn etag_record_response(
    url: &str,
    etag: &str,
    last_modified: &str,
    body_bytes: &[u8],
) -> bool {
    let hash_hex = blake3::hash(body_bytes).to_hex().to_string();
    let mut map = store().lock().unwrap_or_else(|e| e.into_inner());
    let changed = map
        .get(url)
        .is_none_or(|prev| prev.content_hash_hex != hash_hex);
    map.insert(
        url.to_owned(),
        HttpValidatorEntry {
            url: url.to_owned(),
            etag: etag.to_owned(),
            last_modified: last_modified.to_owned(),
            content_hash_hex: hash_hex,
        },
    );
    changed
}

/// Looks up the cached validator headers for `url` so the HTTP client can send
/// `If-None-Match` and `If-Modified-Since`.
pub fn etag_lookup(url: &str) -> Option<HttpValidatorEntry> {
    let map = store().lock().unwrap_or_else(|e| e.into_inner());
    map.get(url).cloned()
}

/// Clears all cached validators and returns the number of entries evicted.
pub fn etag_clear_all() -> u32 {
    let mut map = store().lock().unwrap_or_else(|e| e.into_inner());
    let n = map.len() as u32;
    map.clear();
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn etag_detects_unchanged_and_changed_bodies() {
        let url = "https://example.com/manga/12345";
        assert!(etag_record_response(url, "\"v1\"", "Mon, 01 Jan 2026 00:00:00 GMT", b"<html>ch1</html>"));
        assert!(!etag_record_response(url, "\"v1\"", "Mon, 01 Jan 2026 00:00:00 GMT", b"<html>ch1</html>"));
        assert!(etag_record_response(url, "\"v2\"", "Tue, 02 Jan 2026 00:00:00 GMT", b"<html>ch1,ch2</html>"));
        let entry = etag_lookup(url).expect("validator stored");
        assert_eq!(entry.etag, "\"v2\"");
    }
}

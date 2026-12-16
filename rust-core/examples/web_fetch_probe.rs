//! Live probe: fetch a real source page through the Rust web client.
//! Usage: cargo run --example web_fetch_probe -- <url>
use komikku_rust_core::web_client::{eval_js, web_fetch};
use std::collections::BTreeMap;

fn main() {
    let url = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "https://api.mangadex.org/manga?limit=1".into());
    let ua = "Mozilla/5.0 (Linux; Android 15) Komikku/1.14.2";
    let r = web_fetch(&url, ua, &BTreeMap::new(), "");
    println!(
        "status={} final={} bytes={} challenge={} set_cookies={} error={}",
        r.status,
        r.final_url,
        r.body.len(),
        r.challenge.code(),
        r.set_cookies.len(),
        r.error
    );
    println!(
        "body_head={}",
        String::from_utf8_lossy(&r.body[..r.body.len().min(200)])
    );
    println!(
        "js={:?}",
        eval_js("JSON.stringify({a:[1,2,3].map(x=>x*x)})")
    );
}

use komikku_parsing::{extract_og_url, normalize_comic, parse_manga_details, MangaDetails};
use std::{hint::black_box, time::Instant};

fn bench(label: &str, iters: usize, mut f: impl FnMut()) {
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    println!(
        "{label}: {:.1} ns/op ({iters} iterations)",
        start.elapsed().as_nanos() as f64 / iters as f64
    );
}

fn main() {
    let json = br#"{"title":"Example","author":"A","artist":"B","description":"D","genre":["Action","Drama"],"status":1}"#;
    let html = String::from(
        r#"<html><head><meta content="https://example.invalid/a?x=1&amp;y=2" property="og:url"></head></html>"#,
    );
    bench("json Rust exported parser", 100_000, || {
        black_box(parse_manga_details(black_box(json.to_vec())).unwrap());
    });
    bench("json serde-only lower bound", 100_000, || {
        black_box(serde_json::from_slice::<MangaDetails>(black_box(json)).unwrap());
    });
    bench("ComicInfo normalization", 100_000, || {
        black_box(normalize_comic(
            Some("Action, Drama".into()),
            Some("Action".into()),
            None,
            Some("Ongoing".into()),
        ));
    });
    let repeated = format!(
        "{}<meta property=og:url content='{}'>",
        "<script></script>".repeat(1000),
        "&".repeat(8192)
    );
    bench("HTML repeated", 100, || {
        black_box(extract_og_url(black_box(repeated.clone())).unwrap());
    });
    bench("HTML meta extraction", 100_000, || {
        black_box(extract_og_url(black_box(html.clone())).unwrap());
    });
}

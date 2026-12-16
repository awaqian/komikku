use komikku_rust_ui::{BrowseModel, LibraryModel, MangaEntry, SourceEntry};
use std::time::Instant;
fn main() {
    for n in [100usize, 1000, 10000] {
        let mut m = LibraryModel { query: "manga 99".into(), entries: (0..n).map(|i| MangaEntry { title: format!("Manga {i}"), unread: (i % 7) as i32, downloaded: 0 }).collect() };
        let t = Instant::now(); let mut hits = 0;
        for _ in 0..100 { hits += m.visible().len(); }
        println!("library filter n={n} hits={} avg={:?}", hits / 100, t.elapsed() / 100);
        m.query.clear();
        let t = Instant::now(); for _ in 0..100 { std::hint::black_box(m.total_unread()); }
        println!("library unread n={n} avg={:?}", t.elapsed() / 100);
    }
    let b = BrowseModel { sources: (0..1731).map(|i| SourceEntry { name: format!("Source {i:04}"), lang: "en".into(), pinned: i % 97 == 0 }).collect() };
    let t = Instant::now(); for _ in 0..100 { std::hint::black_box(b.ordered().len()); }
    println!("browse order n=1731 avg={:?}", t.elapsed() / 100);
}

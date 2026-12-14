//! Host-only measurements. Run with cargo run --release --example bench_archive.
use komikku_rust_core::{cbz::*, image_cache::*};
use std::{
    hint::black_box,
    io::{Cursor, Write},
    time::Instant,
};
use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

fn measure<T>(label: &str, n: u32, f: impl Fn() -> T) {
    black_box(f());
    let mut samples = [0; 7];
    for sample in &mut samples {
        let start = Instant::now();
        for _ in 0..n {
            black_box(f());
        }
        *sample = start.elapsed().as_nanos() / u128::from(n);
    }
    samples.sort_unstable();
    println!("{label}: {} ns/op", samples[3]);
}

fn main() {
    let mut w = ZipWriter::new(Cursor::new(Vec::new()));
    let page = vec![42; 65536];
    for i in 0..64 {
        w.start_file(
            format!("{i}.jpg"),
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
        w.write_all(&page).unwrap();
    }
    let bytes = w.finish().unwrap().into_inner();
    assert_eq!(cbz_entries(&bytes).unwrap().len(), 64);
    assert_eq!(cbz_page(&bytes, "63.jpg").unwrap(), page);
    assert!(cbz_valid(&bytes));
    measure("entries", 100, || cbz_entries(black_box(&bytes)));
    measure("page", 100, || cbz_page(black_box(&bytes), "63.jpg"));
    measure("valid", 40, || cbz_valid(black_box(&bytes)));
    measure("copy", 40, || black_box(&bytes).clone());
    measure("key", 20000, || {
        image_cache_key(black_box("https://example.org/manga/章/63.jpg"))
    });
    let sizes = [65536; 4096];
    assert_eq!(eviction_count(&sizes, 75 << 20), 2896);
    measure("evict", 10000, || {
        eviction_count(black_box(&sizes), 75 << 20)
    });
}

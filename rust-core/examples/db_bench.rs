// Bench jujur sektor database: batch vs per-item di host.
// Jalankan: cargo run --release --example db_bench (butuh feature uniffi? tidak)
use komikku_rust_core::db_batch::*;
use std::time::Instant;

fn main() {
    for n in [10usize, 100, 1000, 5000] {
        let names: Vec<String> = (0..n)
            .map(|i| format!("  One Piece - Chapter {i} : "))
            .collect();
        let t = Instant::now();
        let batch = sanitize_chapter_names_batch(&names, "One Piece");
        let batch_us = t.elapsed().as_micros();
        let t = Instant::now();
        let per: Vec<String> = names
            .iter()
            .map(|s| sanitize_chapter_name(s, "One Piece"))
            .collect();
        let per_us = t.elapsed().as_micros();
        assert_eq!(batch, per);
        println!("sanitize n={n} batch={batch_us}us per-item={per_us}us");
    }
    let ids: Vec<i64> = (0..100_000).collect();
    let t = Instant::now();
    let chunks = plan_in_chunks(&ids, 900);
    println!(
        "in-chunks n=100000 chunks={} {}us",
        chunks.len(),
        t.elapsed().as_micros()
    );
}

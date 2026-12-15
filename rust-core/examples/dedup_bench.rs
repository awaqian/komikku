// KMK -->
//! Host bench: dedup batch (hash-indexed) vs the old Kotlin algorithm
//! (O(source x db) linear scans, ported 1:1). No JDK on this VM, so the
//! Kotlin side is the same algorithm in Rust; JVM/UniFFI numbers are in
//! `benches/DedupBatchBench.kt` for a machine with kotlinc + JNA.
//! Run: cargo run --release --example dedup_bench
use komikku_rust_core::dedup::{
    dedup_keep_indices, detect_new_chapters, duplicate_manga_groups, DedupMangaEntry,
};
use std::hint::black_box;
use std::time::Instant;

fn median_ns(iters: u32, mut f: impl FnMut() -> usize) -> u128 {
    let mut samples: Vec<u128> = (0..9)
        .map(|_| {
            let t = Instant::now();
            let mut acc = 0usize;
            for _ in 0..iters {
                acc += black_box(f());
            }
            black_box(acc);
            t.elapsed().as_nanos() / u128::from(iters)
        })
        .collect();
    samples.sort_unstable();
    samples[4]
}

fn report(name: &str, kotlin_algo_ns: u128, rust_ns: u128) {
    println!(
        "{name:<42} | Kotlin-algo: {kotlin_algo_ns:>10} ns | Rust batch: {rust_ns:>10} ns | {:.2}x",
        kotlin_algo_ns as f64 / rust_ns as f64
    );
}

// Old Kotlin SyncChaptersWithSource: removed = filterNot { any }, new = find.
fn kotlin_detect(source: &[String], db: &[String]) -> usize {
    let removed = db.iter().filter(|d| !source.contains(d)).count();
    let new = source.iter().filter(|s| !db.contains(s)).count();
    removed + new
}

fn main() {
    println!("=== Dedup: Rust batch vs Kotlin algorithm (host, release) ===");
    for n in [100usize, 1000, 5000] {
        let db: Vec<String> = (0..n).map(|i| format!("/manga/chapter-{i}")).collect();
        let mut source: Vec<String> =
            (n / 10..n).map(|i| format!("/manga/chapter-{i}")).collect();
        source.extend((0..n / 10).map(|i| format!("/manga/new-{i}")));
        assert_eq!(
            detect_new_chapters(&source, &db).new_indices.len()
                + detect_new_chapters(&source, &db).removed_db_indices.len(),
            kotlin_detect(&source, &db)
        );
        let iters = if n >= 5000 { 50 } else { 500 };
        report(
            &format!("detect new/removed n={n}"),
            median_ns(iters, || kotlin_detect(&source, &db)),
            median_ns(iters, || {
                let r = detect_new_chapters(&source, &db);
                r.new_indices.len() + r.removed_db_indices.len()
            }),
        );

        let mut with_dups = source.clone();
        with_dups.extend(source.iter().take(n / 10).cloned());
        report(
            &format!("distinctBy url n={}", with_dups.len()),
            median_ns(iters, || {
                // Kotlin distinctBy: hash set, first wins.
                let mut seen = std::collections::HashSet::new();
                with_dups.iter().filter(|u| seen.insert(u.as_str())).count()
            }),
            median_ns(iters, || dedup_keep_indices(&with_dups).len()),
        );
    }
    for n in [1000usize, 10000] {
        let entries: Vec<DedupMangaEntry> = (0..n)
            .map(|i| DedupMangaEntry {
                id: i as i64,
                title: format!("Title {}", i % (n / 2)),
            })
            .collect();
        report(
            &format!("duplicate manga groups n={n}"),
            median_ns(100, || {
                // Kotlin groupBy lowercase.
                let mut map: std::collections::HashMap<String, usize> = Default::default();
                for e in &entries {
                    *map.entry(e.title.to_lowercase()).or_default() += 1;
                }
                map.values().filter(|&&c| c >= 2).count()
            }),
            median_ns(100, || duplicate_manga_groups(&entries).len()),
        );
    }
}
// KMK <--

// Bench: migration planning batch vs per-item (host, release).
// Run: cargo run --release --example migration_bench
use komikku_rust_core::migration::{
    migration_runs, plan_migration_batch, remap_source_id, remap_source_ids_batch,
    MigrationSourceIdPair, ALWAYS,
};
use std::time::Instant;

fn bench(name: &str, iters: u32, mut f: impl FnMut()) {
    f();
    let start = Instant::now();
    for _ in 0..iters {
        f();
    }
    let per = start.elapsed().as_nanos() as f64 / iters as f64;
    println!("{name}: {per:.0} ns/iter");
}

fn main() {
    // Realistic list: ~50 migrations, versions spread over app history.
    let versions: Vec<f32> = (0..50)
        .map(|i| if i % 17 == 0 { ALWAYS } else { (i * 2) as f32 })
        .collect();
    bench("plan batch n=50", 20_000, || {
        std::hint::black_box(plan_migration_batch(70, 82, versions.clone()));
    });
    bench("plan per-item n=50", 20_000, || {
        let v: Vec<bool> = versions.iter().map(|v| migration_runs(70, 82, *v)).collect();
        std::hint::black_box(v);
    });

    let pairs: Vec<MigrationSourceIdPair> = (0..8)
        .map(|i| MigrationSourceIdPair {
            old_id: i * 100,
            new_id: i * 100 + 1,
        })
        .collect();
    let ids: Vec<i64> = (0..10_000).map(|i| i % 900).collect();
    bench("remap batch n=10000", 2_000, || {
        std::hint::black_box(remap_source_ids_batch(ids.clone(), pairs.clone()));
    });
    bench("remap per-item n=10000", 2_000, || {
        let v: Vec<i64> = ids.iter().map(|id| remap_source_id(*id, &pairs)).collect();
        std::hint::black_box(v);
    });
}

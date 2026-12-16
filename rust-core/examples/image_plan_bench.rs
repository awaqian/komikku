// KMK -->
//! Bench: image decode-plan + prefetch-priority batch vs per-item, and a
//! 1:1 Rust port of the legacy Kotlin sample-size loop as baseline.
use komikku_rust_core::image_plan::{
    plan_decode, plan_decode_batch, plan_prefetch_priority, DecodePlanRequest, PrefetchCandidate,
};
use std::hint::black_box;
use std::time::Instant;

fn legacy_sample(w: u32, h: u32) -> u32 {
    let mut s = 1u32;
    while w / (s * 2) >= 1600 || h / (s * 2) >= 2400 {
        s *= 2;
    }
    s
}

fn bench<F: FnMut() -> u64>(label: &str, iters: u32, mut f: F) {
    let start = Instant::now();
    let mut acc = 0u64;
    for _ in 0..iters {
        acc = acc.wrapping_add(black_box(f()));
    }
    let us = start.elapsed().as_secs_f64() * 1e6 / f64::from(iters);
    println!("{label}: {us:.2} us/call (acc {acc})");
}

fn main() {
    for n in [10usize, 100, 1000] {
        let reqs: Vec<DecodePlanRequest> = (0..n)
            .map(|i| DecodePlanRequest {
                src_width: 800 + (i as u32 % 97) * 61,
                src_height: 1200 + (i as u32 % 89) * 73,
                target_width: 1600,
                target_height: 2400,
                max_dimension: 4096,
                split_wide: true,
                side_padding: 0,
            })
            .collect();
        let iters = if n >= 1000 { 2000 } else { 20000 };
        bench(&format!("decode batch n={n}"), iters, || {
            plan_decode_batch(black_box(&reqs))
                .iter()
                .map(|p| u64::from(p.sample_size))
                .sum()
        });
        bench(&format!("decode per-item n={n}"), iters, || {
            reqs.iter().map(|r| u64::from(plan_decode(r).sample_size)).sum()
        });
        bench(&format!("legacy kotlin-loop port n={n}"), iters, || {
            reqs.iter()
                .map(|r| u64::from(legacy_sample(r.src_width, r.src_height)))
                .sum()
        });
        let pool: Vec<PrefetchCandidate> = (0..n)
            .map(|i| PrefetchCandidate {
                index: i as u32,
                distance: i as i32 - (n / 2) as i32,
                state: 2 + (i as u32 % 2),
                est_bytes: 500_000,
            })
            .collect();
        bench(&format!("prefetch priority n={n}"), iters, || {
            plan_prefetch_priority(black_box(&pool), 20, 20_000_000)
                .iter()
                .map(|&i| u64::from(i))
                .sum()
        });
    }
}
// KMK <--

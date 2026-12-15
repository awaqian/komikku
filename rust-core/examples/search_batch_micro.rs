// Isolates the pure-Rust cost of the search batch primitives from the UniFFI
// bridge cost, so the host benchmark can attribute the difference.
//
// Deliberately contains no `uniffi::setup_scaffolding!()` (a second scaffolding
// in the crate would produce duplicate symbols), so it links the library as a
// plain rlib.
//
// Method: each primitive is measured twice -- once with the input clone included
// (what a bridge crossing actually pays) and once as a bare clone of the same
// payload (what the marshalling alone costs). The difference is the Rust-side
// compute for that payload.
use komikku_rust_core::search::{
    rank_recommendation_urls, rank_recommendation_urls_multi, score_title_similarities,
    score_title_similarities_multi, SmartSearchQuery,
};
use std::{hint::black_box, time::Instant};

fn measure(label: &str, ops: usize, mut block: impl FnMut()) {
    for _ in 0..200 {
        block();
    }
    let mut samples = [0u128; 31];
    for sample in samples.iter_mut() {
        let start = Instant::now();
        for _ in 0..ops {
            block();
        }
        *sample = start.elapsed().as_nanos() / ops as u128;
    }
    samples.sort_unstable();
    println!(
        "{label:<40} median {:>10} ns/op   min {:>10} ns/op",
        samples[15], samples[0]
    );
}

fn main() {
    for size in [100usize, 1000, 4096] {
        println!("--- size={size} ---");

        let urls: Vec<String> = (0..size)
            .map(|i| {
                format!(
                    "https://example.org/source{}/manga/{}",
                    i % 5,
                    i % (size / 4)
                )
            })
            .collect();

        // Bare clone of the same payload: the marshalling-only cost.
        measure("urls: clone only", 10, || {
            black_box(black_box(&urls).clone());
        });

        // Clone + rank: what one bridge crossing of a URL list costs in total.
        measure("urls: clone + rank", 10, || {
            black_box(rank_recommendation_urls(black_box(&urls).clone()));
        });

        // Same call without the clone: the Rust-side compute for that payload.
        let owned = urls.clone();
        let mut spare = owned.clone();
        measure("urls: rank (no clone)", 10, || {
            spare = owned.clone();
            black_box(rank_recommendation_urls(std::mem::take(&mut spare)));
        });

        // 5 grouped lists, the production shape.
        let groups: Vec<Vec<String>> = (0..5).map(|_| urls.clone()).collect();
        measure("urls: clone groups only", 10, || {
            black_box(black_box(&groups).clone());
        });
        measure("urls: clone groups + rank_multi", 10, || {
            black_box(rank_recommendation_urls_multi(black_box(&groups).clone()));
        });

        let titles: Vec<String> = (0..size)
            .map(|i| format!("Dungeon Meshi - Vol. {i} ({})", i % 7))
            .collect();
        let query = "dungeon meshi vol 1";

        measure("titles: clone only", 10, || {
            black_box(black_box(&titles).clone());
        });
        measure("titles: clone + score (1 query)", 10, || {
            black_box(score_title_similarities(
                black_box(query.to_string()),
                black_box(&titles).clone(),
            ));
        });
        let five = vec![
            SmartSearchQuery {
                query: query.to_string(),
                titles: titles.clone(),
            };
            5
        ];
        measure("titles: clone 5 queries + score_multi", 10, || {
            black_box(score_title_similarities_multi(black_box(&five).clone()));
        });
    }
}

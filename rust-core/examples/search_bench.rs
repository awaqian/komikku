use komikku_rust_core::search::*;
use std::{hint::black_box, time::Instant};

fn main() {
    macro_rules! measure {
        ($label:literal, $expr:expr) => {{
            for _ in 0..200 {
                black_box($expr);
            }
            let mut samples = [0; 31];
            for sample in &mut samples {
                let start = Instant::now();
                for _ in 0..10 {
                    black_box($expr);
                }
                *sample = start.elapsed().as_nanos() / 10;
            }
            samples.sort_unstable();
            println!("{} {} ns/op", $label, samples[15]);
        }};
    }
    let mut urls = Vec::new();
    let mut chapters = Vec::new();
    let mut days = Vec::new();
    let mut candidates = Vec::new();
    for i in 0..4096 {
        urls.push(format!("/m/{}", i % 1000));
        chapters.push(LibraryChapterCount {
            total: 100,
            read: i % 100,
        });
        days.push(ReadDay {
            epoch_day: i % 365,
            chapter_count: 1,
            duration_seconds: 60,
        });
        candidates.push(SearchCandidate {
            id: i.to_string(),
            title: format!("– Comic {i}… "),
        });
    }
    measure!("urls", rank_recommendation_urls(black_box(&urls).clone()));
    measure!(
        "chapters",
        aggregate_library_chapters(black_box(&chapters).clone())
    );
    measure!(
        "days",
        aggregate_reading_stats(black_box(&days).clone(), 364)
    );
    measure!(
        "normalize",
        normalize_search_text(black_box("– Comic 123… ").into())
    );
    measure!(
        "rank",
        rank_search_candidates("comic 123".into(), black_box(&candidates).clone(), 0.0)
    );
}

// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0
// KMK -->
//! Host-side benchmark for the whole-chapter reader batch APIs.
//!
//! The "legacy" column deliberately calls the same exported UniFFI entry point once per item,
//! which is what the pre-batch Kotlin loop did across the bridge. For chapter ordering there was
//! no Rust call at all, so the baseline is a Rust transcription of the old Kotlin loop.
//!
//! Run from the repository root:
//!   cargo run --release --manifest-path rust-core/Cargo.toml --example batch_bench

use std::hint::black_box;
use std::time::Instant;

use komikku_rust_core::uniffi_api::{
    chapter_prefetch_order, dominant_colors_batch, half_starts_batch, merge_regions_batch,
    place_overlays_batch, prefetch_plans_batch, BatchOcrBlock, BatchOcrMergeRequest,
    BatchOverlayRequest, BatchPrefetchRequest, BatchSplitRequest, BubbleLayout, RectF,
};

fn time_batch<T, F: FnMut() -> T>(label: &str, iters: u32, n: usize, mut call: F) -> f64 {
    let start = Instant::now();
    for _ in 0..iters {
        black_box(call());
    }
    let total_ns = start.elapsed().as_nanos() as f64;
    let per_batch = total_ns / f64::from(iters);
    println!(
        "{label:<22} {n:>6} {iters:>7} {per_batch:>14.0} {:>14.0}",
        per_batch / n as f64
    );
    per_batch
}

fn row(label: &str, batch_ns: f64, legacy_ns: f64, n: usize) {
    let ratio = legacy_ns / batch_ns;
    println!(
        "{label:<22} {n:>6} {ratio:>11.2}x batch / legacy ns-per-batch {batch_ns:>12.0} / {legacy_ns:>12.0}"
    );
}

fn rect(i: usize) -> RectF {
    let x = (i % 9) as f32 / 10.0;
    let y = (i % 7) as f32 / 10.0;
    RectF {
        left: x,
        top: y,
        right: (x + 0.18).min(1.0),
        bottom: (y + 0.12).min(1.0),
    }
}

fn prefetch_requests(n: usize) -> Vec<BatchPrefetchRequest> {
    (0..n)
        .map(|i| BatchPrefetchRequest {
            current_index: i as i32,
            page_count: n as i32,
            forward: 4,
            backward: 2,
        })
        .collect()
}

fn split_requests(n: usize) -> Vec<BatchSplitRequest> {
    (0..n)
        .map(|i| BatchSplitRequest {
            width: 1080 + (i % 17) as i32,
            rtl: i % 2 == 0,
            inserted: i % 3 == 0,
            invert: i % 5 == 0,
        })
        .collect()
}

fn overlay_requests(n: usize) -> Vec<BatchOverlayRequest> {
    (0..n)
        .map(|i| BatchOverlayRequest {
            bubbles: (0..4)
                .map(|j| BubbleLayout {
                    id: format!("p{i}-b{j}"),
                    rect: rect(i + j),
                    lines: vec!["短い台詞".to_string(), "second line".to_string()],
                    font_size_sp: 14.0,
                    line_height_sp: 18.0,
                    horizontal_padding_dp: 6.0,
                    vertical_padding_dp: 4.0,
                })
                .collect(),
            viewport_width_px: 1080.0,
            viewport_height_px: 1920.0,
            density: 3.0,
            font_scale: 1.0,
            min_width_dp: 76.0,
            max_width_dp: 260.0,
            min_font_sp: 10.0,
            inset_px: 12.0,
        })
        .collect()
}

fn ocr_requests(n: usize) -> Vec<BatchOcrMergeRequest> {
    (0..n)
        .map(|i| BatchOcrMergeRequest {
            bubbles: (0..8).map(|j| rect(i + j)).collect(),
            blocks: (0..8)
                .map(|j| BatchOcrBlock {
                    rect: rect(i + j),
                    text: format!("block {i}-{j}"),
                })
                .collect(),
            rtl_reading_order: i % 2 == 0,
        })
        .collect()
}

fn palette_pages(n: usize) -> Vec<Vec<u32>> {
    (0..n)
        .map(|i| {
            (0..4096)
                .map(|p| {
                    let r = ((i + p) % 256) as u32;
                    let g = ((i * 3 + p) % 256) as u32;
                    let b = ((i * 7 + p) % 256) as u32;
                    0xff00_0000 | (r << 16) | (g << 8) | b
                })
                .collect()
        })
        .collect()
}

/// Rust transcription of the old Kotlin loop in `ChapterTranslationManager`: walk the window,
/// then the rest of the chapter. No FFI conversion, no Rust planner.
fn kotlin_like_chapter_order(
    current_index: u32,
    page_count: u32,
    forward: u32,
    backward: u32,
) -> Vec<u32> {
    let mut order = Vec::with_capacity(page_count.saturating_sub(1) as usize);
    if page_count == 0 || current_index >= page_count {
        return order;
    }
    let from = current_index + 1;
    let to = page_count.min(from.saturating_add(forward.min(32)));
    for idx in from..to {
        order.push(idx);
    }
    let back_from = current_index.saturating_sub(backward.min(32));
    for idx in (back_from..current_index).rev() {
        order.push(idx);
    }
    for idx in to..page_count {
        order.push(idx);
    }
    let mut behind = back_from;
    while behind > 0 {
        behind -= 1;
        order.push(behind);
    }
    order
}

fn main() {
    println!("kind                     items    iters   ns/batch       ns/item");
    for n in [100usize, 1000] {
        // Sanity: the batched entry points must produce exactly the per-item results.
        let prefetch = prefetch_requests(n);
        let mut per_item = Vec::with_capacity(n);
        for req in &prefetch {
            per_item.extend(prefetch_plans_batch(vec![*req]));
        }
        assert_eq!(prefetch_plans_batch(prefetch.clone()), per_item);

        let split = split_requests(n);
        let per_item: Vec<u32> = split
            .iter()
            .map(|req| half_starts_batch(vec![*req])[0])
            .collect();
        assert_eq!(half_starts_batch(split.clone()), per_item);

        let overlays = overlay_requests(n);
        let mut per_item = Vec::with_capacity(n);
        for req in &overlays {
            per_item.extend(place_overlays_batch(vec![req.clone()]));
        }
        assert_eq!(place_overlays_batch(overlays.clone()), per_item);

        let ocr = ocr_requests(n);
        let mut per_item = Vec::with_capacity(n);
        for req in &ocr {
            per_item.extend(merge_regions_batch(vec![req.clone()]));
        }
        assert_eq!(merge_regions_batch(ocr.clone()), per_item);

        let pages = palette_pages(n);
        let per_item: Vec<Option<u32>> = pages
            .iter()
            .map(|page| dominant_colors_batch(vec![page.clone()])[0])
            .collect();
        assert_eq!(dominant_colors_batch(pages.clone()), per_item);

        let current = (n / 3) as i32;
        let mut batch_order = chapter_prefetch_order(current, n as i32, 4, 2);
        let mut legacy_order = kotlin_like_chapter_order(current as u32, n as u32, 4, 2);
        batch_order.sort_unstable();
        legacy_order.sort_unstable();
        assert_eq!(batch_order, legacy_order);

        // Prefetch plans: one UniFFI call for all pages vs one call per page.
        let iters = if n == 100 { 20_000 } else { 4_000 };
        let batch = time_batch("prefetch batch", iters, n, || {
            black_box(prefetch_plans_batch(prefetch.clone()))
        });
        let legacy = time_batch("prefetch per-item", iters, n, || {
            for req in &prefetch {
                black_box(prefetch_plans_batch(vec![*req]));
            }
        });
        row("prefetch", batch, legacy, n);

        // Whole-chapter order: exported Rust planner vs a Rust transcription of the Kotlin loop.
        let iters = if n == 100 { 20_000 } else { 4_000 };
        let batch = time_batch("order batch", iters, n, || {
            black_box(chapter_prefetch_order(current, n as i32, 4, 2))
        });
        let legacy = time_batch("order Kotlin-like", iters, n, || {
            black_box(kotlin_like_chapter_order(current as u32, n as u32, 4, 2))
        });
        row("chapter order", batch, legacy, n);

        // Split offsets: one call for the whole spread list vs one per page.
        let iters = if n == 100 { 20_000 } else { 4_000 };
        let batch = time_batch("split batch", iters, n, || {
            black_box(half_starts_batch(split.clone()))
        });
        let legacy = time_batch("split per-item", iters, n, || {
            for req in &split {
                black_box(half_starts_batch(vec![*req]));
            }
        });
        row("split", batch, legacy, n);

        // OCR merge: one call for all pages vs the pre-batch per-page loop.
        let iters = if n == 100 { 400 } else { 80 };
        let batch = time_batch("ocr batch", iters, n, || {
            black_box(merge_regions_batch(ocr.clone()))
        });
        let legacy = time_batch("ocr per-item", iters, n, || {
            for req in &ocr {
                black_box(merge_regions_batch(vec![req.clone()]));
            }
        });
        row("ocr merge", batch, legacy, n);

        // Overlay placement: one call for all pages vs one per page.
        let iters = if n == 100 { 200 } else { 40 };
        let batch = time_batch("overlay batch", iters, n, || {
            black_box(place_overlays_batch(overlays.clone()))
        });
        let legacy = time_batch("overlay per-item", iters, n, || {
            for req in &overlays {
                black_box(place_overlays_batch(vec![req.clone()]));
            }
        });
        row("overlay", batch, legacy, n);

        // Palette: one call for all pages vs one per page.
        let iters = if n == 100 { 150 } else { 30 };
        let batch = time_batch("palette batch", iters, n, || {
            black_box(dominant_colors_batch(pages.clone()))
        });
        let legacy = time_batch("palette per-item", iters, n, || {
            for page in &pages {
                black_box(dominant_colors_batch(vec![page.clone()]));
            }
        });
        row("palette", batch, legacy, n);
        println!();
    }
}
// KMK <--

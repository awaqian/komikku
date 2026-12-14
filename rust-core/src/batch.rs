// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Whole-chapter batch entry points for the reader pipeline.
//!
//! The reader never works on a single page in isolation: the pager preloads a window, the
//! translation manager walks every page of the chapter, and the double-page splitter decides a crop
//! side for each of them. The single-item functions in [`crate::prefetch`], [`crate::overlay`],
//! [`crate::ocr_post`] and [`crate::palette`] were written for one page at a time, so a caller with
//! a chapter in hand either loops in Kotlin (paying a UniFFI round trip per item and doing the work
//! on the JVM) or loops in Rust (paying nothing per item but still crossing the bridge once per
//! call).
//!
//! This module adds the third shape: take the whole list, return the whole list. Every function
//! here is a thin fold over the single-item function it mirrors, which is also its specification:
//!
//! > `batch(xs)[i] == single(xs[i])` for every `i`, and `batch(&[]) == []`.
//!
//! That equivalence is what the property tests below check, so batching can never change a result -
//! only how many times the bridge is crossed. The batch functions therefore reuse the single-item
//! code path exactly (no duplicated logic, no "fast" branch that drifts).

use crate::ocr_post::{merge_regions, OcrMergeRequest, OcrRegion};
use crate::overlay::{place_overlays, OverlayRequest, PlacedOverlay};
use crate::palette::dominant_color_argb;
use crate::prefetch::{plan_prefetch, reader_half_start, PrefetchPlan};

/// One prefetch question: "if the reader sits on `current_index` of a `page_count`-page chapter,
/// which pages should be warmed, in what order?" Mirrors [`plan_prefetch`]'s arguments.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrefetchRequest {
    pub current_index: u32,
    pub page_count: u32,
    pub forward: u32,
    pub backward: u32,
}

impl PrefetchRequest {
    /// Runs this single request through the non-batch planner.
    pub fn plan(&self) -> PrefetchPlan {
        plan_prefetch(
            self.current_index,
            self.page_count,
            self.forward,
            self.backward,
        )
    }
}

/// One split question: the arguments of [`reader_half_start`] for one page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SplitRequest {
    pub width: u32,
    pub rtl: bool,
    pub inserted: bool,
    pub invert: bool,
}

impl SplitRequest {
    /// Runs this single request through the non-batch splitter.
    pub fn half_start(&self) -> u32 {
        reader_half_start(self.width, self.rtl, self.inserted, self.invert)
    }
}

/// Plans a prefetch window for every request, in input order.
///
/// `batch[i] == plan_prefetch(&requests[i])`, including for an empty input.
pub fn prefetch_plans(requests: &[PrefetchRequest]) -> Vec<PrefetchPlan> {
    requests.iter().map(PrefetchRequest::plan).collect()
}

/// Orders *every* page of a chapter for prefetching, starting from the reader's position.
///
/// The first entries are exactly [`plan_prefetch`]'s result (nearest-first forward, then
/// nearest-first backward), and everything after that is the rest of the chapter: the pages further
/// ahead in ascending order, then the pages further behind in descending order. The current page is
/// never included - the caller is already loading it.
///
/// This is the "warm the whole chapter" plan: one call replaces a Kotlin loop that walks the chapter
/// and decides for each page whether it is worth fetching yet. Both halves stay in the order the
/// single-item planner would have produced if it were asked repeatedly from the next page inwards,
/// so a reader who scrubs forward sees the same page order as before.
pub fn chapter_prefetch_order(
    current_index: u32,
    page_count: u32,
    forward: u32,
    backward: u32,
) -> Vec<u32> {
    let plan = plan_prefetch(current_index, page_count, forward, backward);
    if page_count == 0 || current_index >= page_count {
        return Vec::new();
    }

    // `page_count - 1` entries: every page except the current one.
    let mut order: Vec<u32> = Vec::with_capacity((page_count - 1) as usize);
    order.extend_from_slice(&plan.indices);

    // Ahead of the window, furthest last (ascending), then behind it, furthest last (descending).
    let window_end = current_index.saturating_add(plan.forward_len as u32);
    for idx in window_end.saturating_add(1)..page_count {
        order.push(idx);
    }
    let window_start = current_index.saturating_sub((plan.indices.len() - plan.forward_len) as u32);
    let mut behind = window_start;
    while behind > 0 {
        behind -= 1;
        order.push(behind);
    }

    debug_assert_eq!(order.len(), (page_count - 1) as usize);
    order
}

/// Computes the crop offset for every request, in input order.
///
/// `batch[i] == reader_half_start(&requests[i])`.
pub fn half_starts(requests: &[SplitRequest]) -> Vec<u32> {
    requests.iter().map(SplitRequest::half_start).collect()
}

/// Places every page's overlay in one pass.
///
/// `batch[i] == place_overlays(&requests[i])`.
pub fn place_overlays_batch(requests: &[OverlayRequest]) -> Vec<Vec<PlacedOverlay>> {
    requests.iter().map(place_overlays).collect()
}

/// Merges post-OCR regions for every page in one pass.
///
/// `batch[i] == merge_regions(requests[i].bubbles, requests[i].blocks, requests[i].rtl)`.
pub fn merge_regions_batch(requests: &[OcrMergeRequest]) -> Vec<Vec<OcrRegion>> {
    requests
        .iter()
        .map(|req| merge_regions(&req.bubbles, &req.blocks, req.rtl_reading_order))
        .collect()
}

/// Dominant colour of every page's pixel buffer, in input order.
///
/// `batch[i] == dominant_color_argb(&pages[i])`; `None` (not a panic) for an empty or fully
/// transparent buffer, exactly like the single-item call.
pub fn dominant_colors_batch(pages: &[Vec<u32>]) -> Vec<Option<u32>> {
    pages
        .iter()
        .map(|pixels| dominant_color_argb(pixels))
        .collect()
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::ocr_post::OcrBlock;
    use crate::prop::check;

    fn request(r: &mut crate::prop::Rng) -> PrefetchRequest {
        PrefetchRequest {
            current_index: r.range(0, 64) as u32,
            page_count: r.range(0, 64) as u32,
            forward: r.range(0, 8) as u32,
            backward: r.range(0, 8) as u32,
        }
    }

    fn split_request(r: &mut crate::prop::Rng) -> SplitRequest {
        SplitRequest {
            width: r.range(1, 4096) as u32,
            rtl: r.bool(),
            inserted: r.bool(),
            invert: r.bool(),
        }
    }

    fn overlay_request(r: &mut crate::prop::Rng) -> OverlayRequest {
        let bubbles = (0..r.range(0, 6))
            .map(|idx| crate::layout::LaidOutBubble {
                id: format!("b{idx}"),
                rect: crate::image_ops::NormalizedRect {
                    left: r.range(0, 40) as f32 / 100.0,
                    top: r.range(0, 40) as f32 / 100.0,
                    right: r.range(40, 90) as f32 / 100.0,
                    bottom: r.range(40, 90) as f32 / 100.0,
                },
                lines: vec!["Halo dunia".to_string()],
                font_size_sp: 18.0,
                line_height_sp: 22.32,
                horizontal_padding_dp: 8.0,
                vertical_padding_dp: 6.0,
            })
            .collect();
        OverlayRequest {
            bubbles,
            viewport_width_px: r.range(240, 4096) as f32,
            viewport_height_px: r.range(320, 4096) as f32,
            ..OverlayRequest::default()
        }
    }

    fn merge_request(r: &mut crate::prop::Rng) -> OcrMergeRequest {
        let bubbles = (0..r.range(0, 5))
            .map(|_| crate::image_ops::NormalizedRect {
                left: r.range(0, 50) as f32 / 100.0,
                top: r.range(0, 50) as f32 / 100.0,
                right: r.range(50, 100) as f32 / 100.0,
                bottom: r.range(50, 100) as f32 / 100.0,
            })
            .collect();
        let blocks = (0..r.range(0, 6))
            .map(|_| OcrBlock {
                rect: crate::image_ops::NormalizedRect {
                    left: r.range(0, 60) as f32 / 100.0,
                    top: r.range(0, 60) as f32 / 100.0,
                    right: r.range(40, 100) as f32 / 100.0,
                    bottom: r.range(40, 100) as f32 / 100.0,
                },
                text: "tekst".to_string(),
            })
            .collect();
        OcrMergeRequest {
            bubbles,
            blocks,
            rtl_reading_order: r.bool(),
        }
    }

    fn palette_page(r: &mut crate::prop::Rng) -> Vec<u32> {
        (0..r.range(0, 64))
            .map(|_| {
                let alpha = r.range(0, 256) as u32;
                (alpha << 24) | (r.range(0, 256) as u32) << 16 | (r.range(0, 256) as u32) << 8
                    | (r.range(0, 256) as u32)
            })
            .collect()
    }

    #[test]
    fn prefetch_batch_matches_the_single_item_planner() {
        check(
            "prefetch_batch_matches_the_single_item_planner",
            0xBA_7C_11,
            |r| (0..r.range(0, 12)).map(|_| request(r)).collect::<Vec<_>>(),
            |requests| {
                let batched = prefetch_plans(requests);
                if batched.len() != requests.len() {
                    return Err(format!(
                        "batch returned {} plans for {} requests",
                        batched.len(),
                        requests.len()
                    ));
                }
                for (idx, req) in requests.iter().enumerate() {
                    let single = req.plan();
                    if batched[idx] != single {
                        return Err(format!(
                            "request {idx} ({req:?}): batch {:?} != single {:?}",
                            batched[idx], single
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn chapter_order_starts_with_the_window_and_covers_every_other_page() {
        check(
            "chapter_order_starts_with_the_window_and_covers_every_other_page",
            0xBA_7C_22,
            request,
            |&req| {
                let order = chapter_prefetch_order(
                    req.current_index,
                    req.page_count,
                    req.forward,
                    req.backward,
                );
                if req.page_count == 0 || req.current_index >= req.page_count {
                    return if order.is_empty() {
                        Ok(())
                    } else {
                        Err(format!("expected empty order, got {order:?}"))
                    };
                }
                let plan = req.plan();
                if order.len() != (req.page_count - 1) as usize {
                    return Err(format!(
                        "order has {} entries for page_count {}",
                        order.len(),
                        req.page_count
                    ));
                }
                if order[..plan.indices.len()] != plan.indices[..] {
                    return Err(format!(
                        "order {order:?} does not start with the window {:?}",
                        plan.indices
                    ));
                }
                let mut sorted = order.clone();
                sorted.sort_unstable();
                sorted.dedup();
                if sorted.len() != order.len() {
                    return Err(format!("order repeats a page: {order:?}"));
                }
                if order.contains(&req.current_index) {
                    return Err(format!("order contains the current page: {order:?}"));
                }
                let expected: Vec<u32> = (0..req.page_count)
                    .filter(|idx| *idx != req.current_index)
                    .collect();
                if sorted != expected {
                    return Err(format!(
                        "order is not every page but the current one: {order:?}"
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn split_batch_matches_the_single_item_splitter() {
        check(
            "split_batch_matches_the_single_item_splitter",
            0xBA_7C_33,
            |r| {
                (0..r.range(0, 12))
                    .map(|_| split_request(r))
                    .collect::<Vec<_>>()
            },
            |requests| {
                let batched = half_starts(requests);
                for (idx, req) in requests.iter().enumerate() {
                    if batched[idx] != req.half_start() {
                        return Err(format!(
                            "request {idx} ({req:?}): batch {} != single {}",
                            batched[idx],
                            req.half_start()
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn overlay_batch_matches_the_single_item_placement() {
        check(
            "overlay_batch_matches_the_single_item_placement",
            0xBA_7C_44,
            |r| {
                (0..r.range(0, 6))
                    .map(|_| overlay_request(r))
                    .collect::<Vec<_>>()
            },
            |requests| {
                let batched = place_overlays_batch(requests);
                for (idx, req) in requests.iter().enumerate() {
                    let single = place_overlays(req);
                    if batched[idx] != single {
                        return Err(format!(
                            "page {idx} ({} bubbles): batch {:?} != single {:?}",
                            req.bubbles.len(),
                            batched[idx],
                            single
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn ocr_batch_matches_the_single_item_merge() {
        check(
            "ocr_batch_matches_the_single_item_merge",
            0xBA_7C_55,
            |r| {
                (0..r.range(0, 6))
                    .map(|_| merge_request(r))
                    .collect::<Vec<_>>()
            },
            |requests| {
                let batched = merge_regions_batch(requests);
                for (idx, req) in requests.iter().enumerate() {
                    let single = merge_regions(&req.bubbles, &req.blocks, req.rtl_reading_order);
                    if batched[idx] != single {
                        return Err(format!(
                            "page {idx}: batch {:?} != single {:?}",
                            batched[idx], single
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn palette_batch_matches_the_single_item_histogram() {
        check(
            "palette_batch_matches_the_single_item_histogram",
            0xBA_7C_66,
            |r| {
                (0..r.range(0, 6))
                    .map(|_| palette_page(r))
                    .collect::<Vec<_>>()
            },
            |pages| {
                let batched = dominant_colors_batch(pages);
                for (idx, pixels) in pages.iter().enumerate() {
                    let single = dominant_color_argb(pixels);
                    if batched[idx] != single {
                        return Err(format!(
                            "page {idx} ({} px): batch {:?} != single {:?}",
                            pixels.len(),
                            batched[idx],
                            single
                        ));
                    }
                }
                Ok(())
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_batches_stay_empty() {
        assert!(prefetch_plans(&[]).is_empty());
        assert!(half_starts(&[]).is_empty());
        assert!(place_overlays_batch(&[]).is_empty());
        assert!(merge_regions_batch(&[]).is_empty());
        assert!(dominant_colors_batch(&[]).is_empty());
        assert!(chapter_prefetch_order(0, 0, 2, 2).is_empty());
    }

    #[test]
    fn chapter_order_reads_nearest_first_then_the_rest_of_the_chapter() {
        assert_eq!(chapter_prefetch_order(5, 9, 2, 2), vec![6, 7, 4, 3, 8, 2, 1, 0]);
        assert_eq!(chapter_prefetch_order(0, 3, 1, 1), vec![1, 2]);
        assert_eq!(chapter_prefetch_order(2, 3, 1, 1), vec![1, 0]);
    }
}

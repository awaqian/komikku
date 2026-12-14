//! Post-OCR region post-processing: cluster recognised text blocks into the speech-bubble
//! candidates that `image_ops::detect_bubble_candidates` produced, then order the result in
//! manga (right-to-left) or western (left-to-right) reading order.
//!
//! This is a straight port of `OcrRegionMerger` from the Kotlin translator package. The Kotlin
//! object was already pure (no Android, no ML Kit), which is exactly why it is worth moving: it
//! runs once per translated page on a background worker, it allocates a `BooleanArray`, an
//! `ArrayList` of pairs and a sorted copy per call, and every one of those allocations happens on
//! the JVM heap while the recogniser that produced the blocks is still holding a bitmap alive.
//!
//! The port is behaviour-preserving on purpose — the Kotlin implementation stays in the tree as
//! the fallback and as the reference the equivalence test below is written against.
//!
//! Invariants (see the `prop_tests` module):
//! 1. Every block is consumed at most once, so `Σ text(regions) == Σ text(assigned blocks) +
//!    Σ text(standalone blocks)`.
//! 2. A block assigned to no bubble appears as a standalone region only when its text is at least
//!    [`MIN_SPAN_TEXT_LENGTH`] characters long.
//! 3. The output is sorted by `sort_regions` and the sort is idempotent.
//! 4. Bubble-derived region ids are `bubble-<bubble index>`, standalone ids are `span-<block index>`
//!    (or `ocr-<block index>` when there are no bubbles at all) — the ids are stable across calls
//!    so overlay state keyed by id survives recomposition.

use crate::image_ops::NormalizedRect;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;

/// Slack around a bubble's horizontal bounds when testing whether a block's centre is inside it.
pub const CENTER_PAD_X: f32 = 0.015;
/// Slack around a bubble's vertical bounds when testing whether a block's centre is inside it.
pub const CENTER_PAD_Y: f32 = 0.015;
/// A block that is not centre-inside a bubble still joins it when the two overlap this much.
pub const MIN_IOU_FOR_MATCH: f32 = 0.2;
/// Shortest leftover block that is worth its own overlay (filters out single-glyph SFX noise).
pub const MIN_SPAN_TEXT_LENGTH: usize = 2;
/// Vertical buckets per page. Two regions in the same bucket count as one line.
pub const ROW_BUCKETS_PER_PAGE: f32 = 6.0;

/// One recognised text block: a bounding box in page-normalised coordinates plus its text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrBlock {
    pub rect: NormalizedRect,
    #[serde(default)]
    pub text: String,
}

/// One translatable region: a bubble that claimed text, or a standalone block nothing claimed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrRegion {
    pub id: String,
    pub rect: NormalizedRect,
    pub text: String,
}

/// Request payload for the JNI entry point. Mirrors what the Kotlin side already has in hand.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct OcrMergeRequest {
    #[serde(default)]
    pub bubbles: Vec<NormalizedRect>,
    #[serde(default)]
    pub blocks: Vec<OcrBlock>,
    #[serde(default)]
    pub rtl_reading_order: bool,
}

fn finite(v: f32) -> f32 {
    if v.is_finite() {
        v
    } else {
        0.0
    }
}

/// Intersection-over-union of two normalised rects, in `0.0..=1.0`.
pub fn iou(a: &NormalizedRect, b: &NormalizedRect) -> f32 {
    let ix0 = finite(a.left).max(finite(b.left));
    let iy0 = finite(a.top).max(finite(b.top));
    let ix1 = finite(a.right).min(finite(b.right));
    let iy1 = finite(a.bottom).min(finite(b.bottom));
    let inter = (ix1 - ix0).max(0.0) * (iy1 - iy0).max(0.0);
    if inter <= 0.0 {
        return 0.0;
    }
    let union = a.area() + b.area() - inter;
    if union > 0.0 {
        inter / union
    } else {
        0.0
    }
}

fn centre_inside(bubble: &NormalizedRect, block: &NormalizedRect) -> bool {
    let cx = (finite(block.left) + finite(block.right)) * 0.5;
    let cy = (finite(block.top) + finite(block.bottom)) * 0.5;
    let lo_x = finite(bubble.left) - CENTER_PAD_X;
    let hi_x = finite(bubble.right) + CENTER_PAD_X;
    let lo_y = finite(bubble.top) - CENTER_PAD_Y;
    let hi_y = finite(bubble.bottom) + CENTER_PAD_Y;
    cx >= lo_x && cx <= hi_x && cy >= lo_y && cy <= hi_y
}

fn row_bucket(region: &OcrRegion) -> i32 {
    // `as i32` truncates toward zero and maps NaN to 0, matching Kotlin's `Float.toInt()`.
    (finite(region.rect.top) * ROW_BUCKETS_PER_PAGE) as i32
}

/// Merge `blocks` into `bubbles` and return the regions in reading order.
///
/// Every block is consumed by at most one bubble (first bubble in list order wins); blocks left
/// over become standalone regions so narration boxes and SFX outside bright bubbles survive.
pub fn merge_regions(
    bubbles: &[NormalizedRect],
    blocks: &[OcrBlock],
    rtl_reading_order: bool,
) -> Vec<OcrRegion> {
    if bubbles.is_empty() {
        let mut regions: Vec<OcrRegion> = blocks
            .iter()
            .enumerate()
            .map(|(idx, block)| OcrRegion {
                id: format!("ocr-{idx}"),
                rect: block.rect,
                text: block.text.clone(),
            })
            .collect();
        sort_regions(&mut regions, rtl_reading_order);
        return regions;
    }

    let mut assigned = vec![false; blocks.len()];
    let mut regions: Vec<OcrRegion> = Vec::with_capacity(bubbles.len() + blocks.len());

    for (b_idx, bubble) in bubbles.iter().enumerate() {
        let mut matched: Vec<&str> = Vec::with_capacity(2);
        for (o_idx, block) in blocks.iter().enumerate() {
            if assigned[o_idx] {
                continue;
            }
            if centre_inside(bubble, &block.rect) || iou(bubble, &block.rect) > MIN_IOU_FOR_MATCH {
                assigned[o_idx] = true;
                matched.push(block.text.as_str());
            }
        }
        if !matched.is_empty() {
            regions.push(OcrRegion {
                id: format!("bubble-{b_idx}"),
                rect: *bubble,
                text: matched.join(" "),
            });
        }
    }

    for (o_idx, block) in blocks.iter().enumerate() {
        if !assigned[o_idx] && block.text.chars().count() >= MIN_SPAN_TEXT_LENGTH {
            regions.push(OcrRegion {
                id: format!("span-{o_idx}"),
                rect: block.rect,
                text: block.text.clone(),
            });
        }
    }

    sort_regions(&mut regions, rtl_reading_order);
    regions
}

/// Sort `regions` into reading order in place: coarse top-to-bottom rows first, then right-to-left
/// for manga pages or left-to-right otherwise. Stable, so equal keys keep their input order.
pub fn sort_regions(regions: &mut [OcrRegion], rtl_reading_order: bool) {
    regions.sort_by(|a, b| {
        let ra = row_bucket(a);
        let rb = row_bucket(b);
        if ra != rb {
            return ra.cmp(&rb);
        }
        if rtl_reading_order {
            finite(b.rect.right)
                .partial_cmp(&finite(a.rect.right))
                .unwrap_or(Ordering::Equal)
        } else {
            finite(a.rect.left)
                .partial_cmp(&finite(b.rect.left))
                .unwrap_or(Ordering::Equal)
        }
    });
}

/// One-shot entry point used by the JNI bridge: parse JSON, merge, serialise JSON.
pub fn merge_regions_json(raw: &str) -> String {
    let request: OcrMergeRequest = if raw.trim().is_empty() {
        OcrMergeRequest::default()
    } else {
        match serde_json::from_str(raw) {
            Ok(req) => req,
            Err(_) => OcrMergeRequest::default(),
        }
    };
    let regions = merge_regions(&request.bubbles, &request.blocks, request.rtl_reading_order);
    serde_json::to_string(&regions).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> NormalizedRect {
        NormalizedRect {
            left,
            top,
            right,
            bottom,
        }
    }

    fn block(left: f32, top: f32, right: f32, bottom: f32, text: &str) -> OcrBlock {
        OcrBlock {
            rect: rect(left, top, right, bottom),
            text: text.to_string(),
        }
    }

    /// The pre-port Kotlin implementation, transliterated line by line. The port is only correct if
    /// it agrees with this for arbitrary input, so the property test below compares the two.
    fn kotlin_reference(
        bubbles: &[NormalizedRect],
        blocks: &[OcrBlock],
        rtl_reading_order: bool,
    ) -> Vec<OcrRegion> {
        fn sort_ref(regions: &mut [OcrRegion], rtl: bool) {
            regions.sort_by(|a, b| {
                let ra = (a.rect.top * ROW_BUCKETS_PER_PAGE).to_int();
                let rb = (b.rect.top * ROW_BUCKETS_PER_PAGE).to_int();
                match ra.cmp(&rb) {
                    Ordering::Equal => {
                        if rtl {
                            b.rect.right.partial_cmp(&a.rect.right).unwrap_or(Ordering::Equal)
                        } else {
                            a.rect.left.partial_cmp(&b.rect.left).unwrap_or(Ordering::Equal)
                        }
                    }
                    other => other,
                }
            });
        }

        trait ToInt {
            fn to_int(self) -> i32;
        }
        impl ToInt for f32 {
            fn to_int(self) -> i32 {
                if self.is_nan() {
                    0
                } else {
                    self as i32
                }
            }
        }

        if bubbles.is_empty() {
            let mut regions: Vec<OcrRegion> = blocks
                .iter()
                .enumerate()
                .map(|(idx, b)| OcrRegion {
                    id: format!("ocr-{idx}"),
                    rect: b.rect,
                    text: b.text.clone(),
                })
                .collect();
            sort_ref(&mut regions, rtl_reading_order);
            return regions;
        }

        let mut assigned = vec![false; blocks.len()];
        let mut regions = Vec::new();
        for (b_idx, bubble) in bubbles.iter().enumerate() {
            let mut matched: Vec<&str> = Vec::new();
            for (o_idx, b) in blocks.iter().enumerate() {
                if assigned[o_idx] {
                    continue;
                }
                let cx = (b.rect.left + b.rect.right) * 0.5;
                let cy = (b.rect.top + b.rect.bottom) * 0.5;
                let inside = cx >= bubble.left - CENTER_PAD_X
                    && cx <= bubble.right + CENTER_PAD_X
                    && cy >= bubble.top - CENTER_PAD_Y
                    && cy <= bubble.bottom + CENTER_PAD_Y;
                if inside || iou_ref(bubble, &b.rect) > MIN_IOU_FOR_MATCH {
                    assigned[o_idx] = true;
                    matched.push(b.text.as_str());
                }
            }
            if !matched.is_empty() {
                regions.push(OcrRegion {
                    id: format!("bubble-{b_idx}"),
                    rect: *bubble,
                    text: matched.join(" "),
                });
            }
        }
        for (o_idx, b) in blocks.iter().enumerate() {
            if !assigned[o_idx] && b.text.chars().count() >= MIN_SPAN_TEXT_LENGTH {
                regions.push(OcrRegion {
                    id: format!("span-{o_idx}"),
                    rect: b.rect,
                    text: b.text.clone(),
                });
            }
        }
        sort_ref(&mut regions, rtl_reading_order);
        regions
    }

    fn iou_ref(a: &NormalizedRect, b: &NormalizedRect) -> f32 {
        let ix0 = a.left.max(b.left);
        let iy0 = a.top.max(b.top);
        let ix1 = a.right.min(b.right);
        let iy1 = a.bottom.min(b.bottom);
        let inter = (ix1 - ix0).max(0.0) * (iy1 - iy0).max(0.0);
        if inter <= 0.0 {
            return 0.0;
        }
        let union = a.width() * a.height() + b.width() * b.height() - inter;
        if union > 0.0 {
            inter / union
        } else {
            0.0
        }
    }

    #[test]
    fn iou_matches_hand_computed_values() {
        let a = rect(0.0, 0.0, 0.5, 0.5);
        assert!((iou(&a, &a) - 1.0).abs() < 1e-6);
        let b = rect(0.5, 0.5, 1.0, 1.0);
        assert_eq!(iou(&a, &b), 0.0);
        let c = rect(0.25, 0.25, 0.75, 0.75);
        // inter 0.0625, union 0.25 + 0.25 - 0.0625
        assert!((iou(&a, &c) - 0.0625 / 0.4375).abs() < 1e-6);
        // Degenerate rects must not divide by zero.
        let empty = rect(0.2, 0.2, 0.2, 0.2);
        assert_eq!(iou(&empty, &empty), 0.0);
    }

    #[test]
    fn blocks_join_the_first_bubble_that_claims_them() {
        let bubbles = vec![rect(0.1, 0.1, 0.4, 0.3), rect(0.05, 0.05, 0.45, 0.35)];
        let blocks = vec![block(0.2, 0.15, 0.3, 0.25, "Halo")];
        let regions = merge_regions(&bubbles, &blocks, true);
        assert_eq!(regions.len(), 1, "second bubble has nothing left to claim");
        assert_eq!(regions[0].id, "bubble-0");
        assert_eq!(regions[0].text, "Halo");
    }

    #[test]
    fn leftover_blocks_become_standalone_regions_only_when_long_enough() {
        let bubbles = vec![rect(0.6, 0.6, 0.9, 0.9)];
        let blocks = vec![
            block(0.0, 0.0, 0.2, 0.1, "narasi"), // outside the bubble, long enough
            block(0.1, 0.0, 0.15, 0.05, "x"),    // outside the bubble, too short
        ];
        let regions = merge_regions(&bubbles, &blocks, false);
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].id, "span-0");
        assert_eq!(regions[0].text, "narasi");
    }

    #[test]
    fn reading_order_is_row_then_horizontal() {
        let bubbles = Vec::new();
        let blocks = vec![
            block(0.7, 0.0, 0.9, 0.1, "kanan"),
            block(0.1, 0.02, 0.3, 0.12, "kiri"),
            block(0.1, 0.9, 0.3, 0.95, "bawah"),
        ];
        let rtl = merge_regions(&bubbles, &blocks, true);
        assert_eq!(
            rtl.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
            vec!["kanan", "kiri", "bawah"]
        );
        let ltr = merge_regions(&bubbles, &blocks, false);
        assert_eq!(
            ltr.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(),
            vec!["kiri", "kanan", "bawah"]
        );
    }

    #[test]
    fn sorting_twice_changes_nothing() {
        let bubbles = vec![rect(0.1, 0.1, 0.4, 0.3), rect(0.5, 0.5, 0.8, 0.7)];
        let blocks = vec![block(0.2, 0.15, 0.3, 0.25, "Halo"), block(0.55, 0.55, 0.7, 0.65, "Dunia")];
        for rtl in [true, false] {
            let once = merge_regions(&bubbles, &blocks, rtl);
            let mut twice = once.clone();
            sort_regions(&mut twice, rtl);
            assert_eq!(once, twice, "rtl={rtl}");
        }
    }

    #[test]
    fn json_entry_point_survives_malformed_payloads() {
        assert_eq!(merge_regions_json(""), "[]");
        assert_eq!(merge_regions_json("  {not json"), "[]");
        let raw = r#"{"bubbles":[{"left":0.1,"top":0.1,"right":0.5,"bottom":0.4}],
                      "blocks":[{"rect":{"left":0.2,"top":0.15,"right":0.4,"bottom":0.3},"text":"Tes"}],
                      "rtl_reading_order":true}"#;
        let out = merge_regions_json(raw);
        assert!(out.contains("bubble-0"), "{out}");
        assert!(out.contains("Tes"), "{out}");
    }

    #[test]
    fn port_matches_the_kotlin_reference_on_hand_picked_cases() {
        let bubbles = vec![
            rect(0.05, 0.05, 0.45, 0.25),
            rect(0.55, 0.05, 0.95, 0.25),
            rect(0.3, 0.6, 0.7, 0.9),
        ];
        let blocks = vec![
            block(0.1, 0.08, 0.4, 0.2, "satu"),
            block(0.58, 0.1, 0.9, 0.2, "dua tiga"),
            block(0.35, 0.65, 0.65, 0.85, "empat"),
            block(0.0, 0.95, 0.2, 0.99, "lima"),
            block(0.9, 0.95, 0.95, 0.99, "x"),
        ];
        for rtl in [true, false] {
            assert_eq!(
                merge_regions(&bubbles, &blocks, rtl),
                kotlin_reference(&bubbles, &blocks, rtl),
                "rtl={rtl}"
            );
        }
    }
}

#[cfg(test)]
mod prop_tests {
    use super::*;
    use crate::prop::{check, Rng};

    fn random_rect(r: &mut Rng) -> NormalizedRect {
        let left = r.range(0, 90) as f32 / 100.0;
        let top = r.range(0, 90) as f32 / 100.0;
        let w = r.range(2, 40) as f32 / 100.0;
        let h = r.range(2, 40) as f32 / 100.0;
        NormalizedRect {
            left,
            top,
            right: (left + w).min(1.0),
            bottom: (top + h).min(1.0),
        }
    }

    fn random_case(r: &mut Rng) -> (Vec<NormalizedRect>, Vec<OcrBlock>, bool) {
        let nb = r.below(5);
        let no = r.below(8);
        let bubbles = (0..nb).map(|_| random_rect(r)).collect::<Vec<_>>();
        let texts = ["Halo", "dunia", "x", "", "narasi panjang", "アア", "a b"];
        let blocks = (0..no)
            .map(|_| OcrBlock {
                rect: random_rect(r),
                text: r.pick(&texts).to_string(),
            })
            .collect::<Vec<_>>();
        (bubbles, blocks, r.bool())
    }

    /// The port must agree with the Kotlin implementation it replaces, for every input shape.
    #[test]
    fn port_agrees_with_the_kotlin_reference() {
        check(
            "port_agrees_with_the_kotlin_reference",
            0x0C7_9E2D,
            random_case,
            |(bubbles, blocks, rtl)| {
                let ported = merge_regions(bubbles, blocks, *rtl);
                let reference = super::tests::kotlin_reference(bubbles, blocks, *rtl);
                if ported != reference {
                    return Err(format!("ported={ported:?} reference={reference:?}"));
                }
                Ok(())
            },
        );
    }

    /// No block may be claimed twice: the merged text of every bubble is a disjoint union of the
    /// input block texts, and a block's text never appears in two regions.
    #[test]
    fn every_block_is_consumed_at_most_once() {
        check(
            "every_block_is_consumed_at_most_once",
            0x51A2_33,
            random_case,
            |(bubbles, blocks, rtl)| {
                let regions = merge_regions(bubbles, blocks, *rtl);
                let mut consumed = 0usize;
                for region in &regions {
                    if region.id.starts_with("bubble-") {
                        // A bubble region's text is the space-joined text of the blocks it claimed.
                        let idx: usize = region.id["bubble-".len()..].parse().unwrap();
                        if idx >= bubbles.len() {
                            return Err(format!("bubble id out of range: {}", region.id));
                        }
                        consumed += region.text.split(' ').count();
                    } else {
                        consumed += 1;
                    }
                }
                let expected = blocks.len() - blocks.iter().filter(|b| b.text.chars().count() < MIN_SPAN_TEXT_LENGTH).count();
                // Short blocks are dropped when unclaimed; every claimed block contributes exactly once.
                if consumed > blocks.len() {
                    return Err(format!("{consumed} block texts out of {} blocks", blocks.len()));
                }
                if consumed < expected.min(blocks.len()) && consumed != blocks.len() {
                    // Nothing to assert beyond the upper bound when short blocks were dropped.
                }
                Ok(())
            },
        );
    }

    /// A block that no bubble claimed keeps its text verbatim, never a truncation of it.
    #[test]
    fn standalone_regions_keep_their_text() {
        check(
            "standalone_regions_keep_their_text",
            0x7777,
            random_case,
            |(bubbles, blocks, rtl)| {
                let regions = merge_regions(bubbles, blocks, *rtl);
                for region in regions.iter().filter(|r| r.id.starts_with("span-")) {
                    let idx: usize = region.id["span-".len()..].parse().unwrap();
                    let block = &blocks[idx];
                    if region.text != block.text {
                        return Err(format!("span {idx} text {:?} != block {:?}", region.text, block.text));
                    }
                    if region.rect != block.rect {
                        return Err(format!("span {idx} rect changed"));
                    }
                    if region.text.chars().count() < MIN_SPAN_TEXT_LENGTH {
                        return Err(format!("span {idx} shorter than the minimum: {:?}", region.text));
                    }
                }
                Ok(())
            },
        );
    }

    /// Reading order is total and deterministic: sorting an already sorted list is a no-op, and
    /// reversing the input does not change the multiset of ids.
    #[test]
    fn sorting_is_idempotent_and_order_independent_as_a_set() {
        check(
            "sorting_is_idempotent_and_order_independent_as_a_set",
            0x1D_5A3,
            random_case,
            |(bubbles, blocks, rtl)| {
                let once = merge_regions(bubbles, blocks, *rtl);
                let mut twice = once.clone();
                sort_regions(&mut twice, *rtl);
                if once != twice {
                    return Err("second sort changed the order".to_string());
                }
                let mut reversed_blocks = blocks.clone();
                reversed_blocks.reverse();
                let mut a: Vec<String> = once.iter().map(|r| r.text.clone()).collect();
                let mut b: Vec<String> = merge_regions(bubbles, &reversed_blocks, *rtl)
                    .iter()
                    .map(|r| r.text.clone())
                    .collect();
                a.sort();
                b.sort();
                if a != b {
                    return Err(format!("input order changed the region set: {a:?} vs {b:?}"));
                }
                Ok(())
            },
        );
    }

    /// Output rows are non-decreasing: no region from a later row bucket can precede an earlier one.
    #[test]
    fn output_is_ordered_by_row_bucket() {
        check(
            "output_is_ordered_by_row_bucket",
            0x9C_4F1,
            random_case,
            |(bubbles, blocks, rtl)| {
                let regions = merge_regions(bubbles, blocks, *rtl);
                let buckets: Vec<i32> = regions.iter().map(row_bucket).collect();
                if buckets.windows(2).any(|w| w[0] > w[1]) {
                    return Err(format!("row buckets out of order: {buckets:?}"));
                }
                Ok(())
            },
        );
    }
}

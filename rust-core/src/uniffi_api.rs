// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! UniFFI surface of `komikku_rust_core`.
//!
//! This module is the *only* bridge between Rust and Kotlin. It replaces the
//! hand-written JNI table (`jni_bridge.rs`, 12 `Java_...` exports) with typed
//! `#[uniffi::export]` functions, so:
//!
//! * no `serde_json` string marshalling crosses the boundary any more (records
//!   are converted field-by-field by the generated scaffolding),
//! * no `jobject`/`JString`/`jbyteArray` lifetime juggling, and
//! * Kotlin gets compile-time checked signatures instead of `external fun`.
//!
//! ## Contract rules (mirror of the old JNI behaviour)
//!
//! * Every numeric argument is clamped exactly like the JNI version did
//!   (`decode` size 1..=16_384, JPEG quality 40..=98, `max_regions` 0..=64,
//!   viewport 240..=4096 x 320..=4096).
//! * `prompt_version` / `current_page` keep the `max(0)` cast that protected the
//!   `u32`/`usize` conversion.
//! * Expected failures never unwind into Kotlin: `decode_and_resize` returns an
//!   empty buffer, `detect_bubble_candidates` returns an empty list. The Kotlin
//!   facade treats "empty" as "fall back to pure Kotlin", identical to before.
//! * Unexpected panics are converted into a UniFFI internal error by the
//!   generated `rust_call` wrapper (the old `catch_unwind` guard).
//!
//! ## Adding a function
//!
//! 1. Add a plain Rust function in the owning core module (`hash.rs`,
//!    `image_ops.rs`, `layout.rs`, `queue.rs`, ...) with a unit test.
//! 2. If the signature uses a type Kotlin cannot express, add a `uniffi::Record`
//!    DTO here plus `From` conversions in both directions.
//! 3. Add a `#[uniffi::export]` wrapper below with the same clamps/fallbacks.
//! 4. Regenerate the bindings (see `scripts/generate-bindings.sh`) and commit the
//!    regenerated Kotlin together with the Rust change.

use crate::image_ops::NormalizedRect;
use crate::layout::LayoutInputBubble;
use crate::queue::{ChapterProgress, TranslationJob, TranslationQueue};
use crate::CORE_VERSION;

// ---------------------------------------------------------------------------
// Records (Kotlin: data classes in `eu.kanade.tachiyomi.core.rust.uniffi`)
// ---------------------------------------------------------------------------

/// Normalized (0..1) rectangle. Kotlin: `RectF`.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct RectF {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

/// One OCR bubble handed to the layout engine. Kotlin: `BubbleInput`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BubbleInput {
    pub id: String,
    pub rect: RectF,
    pub text: String,
    pub font_scale: f32,
}

/// One laid-out bubble produced by the layout engine. Kotlin: `BubbleLayout`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BubbleLayout {
    pub id: String,
    pub rect: RectF,
    pub lines: Vec<String>,
    pub font_size_sp: f32,
    pub line_height_sp: f32,
    pub horizontal_padding_dp: f32,
    pub vertical_padding_dp: f32,
}

/// Translation queue job as exchanged with Kotlin. Kotlin: `TranslationJobSpec`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TranslationJobSpec {
    pub job_id: String,
    pub chapter_id: i64,
    /// Signed on the wire so Kotlin `Int` maps 1:1; clamped with `max(0)`.
    pub page_index: i32,
    pub cache_key: String,
    pub priority: i32,
}

/// Per-chapter progress snapshot. Kotlin: `TranslationProgress`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct TranslationProgress {
    pub chapter_id: i64,
    pub total: i32,
    pub completed: i32,
    pub failed: i32,
    pub pending: i32,
    pub in_flight: i32,
}

/// One prefetch request in a whole-chapter batch. Kotlin: `BatchPrefetchRequest`.
/// Signed on the wire so Kotlin `Int` maps 1:1; negative values are clamped to 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct BatchPrefetchRequest {
    pub current_index: i32,
    pub page_count: i32,
    pub forward: i32,
    pub backward: i32,
}

/// One prefetch plan returned by [`prefetch_plans_batch`]. Kotlin: `BatchPrefetchPlan`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct BatchPrefetchPlan {
    pub indices: Vec<u32>,
    pub forward_len: i32,
}

/// One double-page split request in a batch. Kotlin: `BatchSplitRequest`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct BatchSplitRequest {
    pub width: i32,
    pub rtl: bool,
    pub inserted: bool,
    pub invert: bool,
}

/// One page's overlay request in a batch. Kotlin: `BatchOverlayRequest`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatchOverlayRequest {
    pub bubbles: Vec<BubbleLayout>,
    pub viewport_width_px: f32,
    pub viewport_height_px: f32,
    pub density: f32,
    pub font_scale: f32,
    pub min_width_dp: f32,
    pub max_width_dp: f32,
    pub min_font_sp: f32,
    pub inset_px: f32,
}

/// One placed overlay returned by [`place_overlays_batch`]. Kotlin: `BatchPlacedOverlay`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatchPlacedOverlay {
    pub id: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub font_size_sp: f32,
    pub text_scale: f32,
    pub fits: bool,
    pub clamped: bool,
}

/// One recognised OCR block in a batch merge request. Kotlin: `BatchOcrBlock`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatchOcrBlock {
    pub rect: RectF,
    pub text: String,
}

/// One page's post-OCR merge request. Kotlin: `BatchOcrMergeRequest`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatchOcrMergeRequest {
    pub bubbles: Vec<RectF>,
    pub blocks: Vec<BatchOcrBlock>,
    pub rtl_reading_order: bool,
}

/// One merged OCR region returned by [`merge_regions_batch`]. Kotlin: `BatchOcrRegion`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct BatchOcrRegion {
    pub id: String,
    pub rect: RectF,
    pub text: String,
}

// ---------------------------------------------------------------------------
// Conversions
// ---------------------------------------------------------------------------

impl From<NormalizedRect> for RectF {
    fn from(value: NormalizedRect) -> Self {
        Self {
            left: value.left,
            top: value.top,
            right: value.right,
            bottom: value.bottom,
        }
    }
}

impl From<RectF> for NormalizedRect {
    fn from(value: RectF) -> Self {
        Self {
            left: value.left,
            top: value.top,
            right: value.right,
            bottom: value.bottom,
        }
    }
}

impl From<LayoutInputBubble> for BubbleInput {
    fn from(value: LayoutInputBubble) -> Self {
        Self {
            id: value.id,
            rect: value.rect.into(),
            text: value.text,
            font_scale: value.font_scale,
        }
    }
}

impl From<BubbleInput> for LayoutInputBubble {
    fn from(value: BubbleInput) -> Self {
        Self {
            id: value.id,
            rect: value.rect.into(),
            text: value.text,
            font_scale: value.font_scale,
        }
    }
}

impl From<crate::layout::LaidOutBubble> for BubbleLayout {
    fn from(value: crate::layout::LaidOutBubble) -> Self {
        Self {
            id: value.id,
            rect: value.rect.into(),
            lines: value.lines,
            font_size_sp: value.font_size_sp,
            line_height_sp: value.line_height_sp,
            horizontal_padding_dp: value.horizontal_padding_dp,
            vertical_padding_dp: value.vertical_padding_dp,
        }
    }
}

impl From<BubbleLayout> for crate::layout::LaidOutBubble {
    fn from(value: BubbleLayout) -> Self {
        Self {
            id: value.id,
            rect: value.rect.into(),
            lines: value.lines,
            font_size_sp: value.font_size_sp,
            line_height_sp: value.line_height_sp,
            horizontal_padding_dp: value.horizontal_padding_dp,
            vertical_padding_dp: value.vertical_padding_dp,
        }
    }
}

impl From<TranslationJobSpec> for TranslationJob {
    fn from(value: TranslationJobSpec) -> Self {
        Self {
            job_id: value.job_id,
            chapter_id: value.chapter_id,
            page_index: value.page_index.max(0) as usize,
            cache_key: value.cache_key,
            priority: value.priority,
        }
    }
}

impl From<TranslationJob> for TranslationJobSpec {
    fn from(value: TranslationJob) -> Self {
        Self {
            job_id: value.job_id,
            chapter_id: value.chapter_id,
            page_index: saturating_i32(value.page_index),
            cache_key: value.cache_key,
            priority: value.priority,
        }
    }
}

impl From<ChapterProgress> for TranslationProgress {
    fn from(value: ChapterProgress) -> Self {
        Self {
            chapter_id: value.chapter_id,
            total: saturating_i32(value.total),
            completed: saturating_i32(value.completed),
            failed: saturating_i32(value.failed),
            pending: saturating_i32(value.pending),
            in_flight: saturating_i32(value.in_flight),
        }
    }
}

impl From<crate::overlay::PlacedOverlay> for BatchPlacedOverlay {
    fn from(value: crate::overlay::PlacedOverlay) -> Self {
        Self {
            id: value.id,
            x: value.x,
            y: value.y,
            width: value.width,
            height: value.height,
            font_size_sp: value.font_size_sp,
            text_scale: value.text_scale,
            fits: value.fits,
            clamped: value.clamped,
        }
    }
}

impl From<BatchOcrBlock> for crate::ocr_post::OcrBlock {
    fn from(value: BatchOcrBlock) -> Self {
        Self {
            rect: value.rect.into(),
            text: value.text,
        }
    }
}

impl From<crate::ocr_post::OcrRegion> for BatchOcrRegion {
    fn from(value: crate::ocr_post::OcrRegion) -> Self {
        Self {
            id: value.id,
            rect: value.rect.into(),
            text: value.text,
        }
    }
}

fn saturating_i32(value: usize) -> i32 {
    i32::try_from(value).unwrap_or(i32::MAX)
}

// ---------------------------------------------------------------------------
// Boundary clamps (1:1 with the removed `jni_bridge` helpers)
// ---------------------------------------------------------------------------

/// Clamps the decode/resize request into the range the image pipeline accepts.
fn clamp_decode_params(max_width: i32, max_height: i32, jpeg_quality: i32) -> (u32, u32, u8) {
    let width = max_width.clamp(1, 16_384) as u32;
    let height = max_height.clamp(1, 16_384) as u32;
    let quality = jpeg_quality.clamp(40, 98) as u8;
    (width, height, quality)
}

/// Clamps the bubble count request into `0..=64`.
fn clamp_max_regions(max_regions: i32) -> usize {
    max_regions.clamp(0, 64) as usize
}

/// Clamps the viewport used by the layout engine.
fn clamp_viewport_dp(viewport_width_dp: i32, viewport_height_dp: i32) -> (f32, f32) {
    let width = viewport_width_dp.clamp(240, 4096) as f32;
    let height = viewport_height_dp.clamp(320, 4096) as f32;
    (width, height)
}

// ---------------------------------------------------------------------------
// Exported API
// ---------------------------------------------------------------------------

/// Version of the Rust core, surfaced in `RustCoreBridge.engineSummary()`.
#[uniffi::export]
pub fn core_version() -> String {
    CORE_VERSION.to_string()
}

/// BLAKE3 hex digest of the raw page bytes.
#[uniffi::export]
pub fn page_bytes_hash(bytes: Vec<u8>) -> String {
    crate::hash::hash_page_bytes(&bytes)
}

/// Cache key for a translated page. `prompt_version` is clamped with `max(0)`.
#[uniffi::export]
pub fn translation_cache_key(
    page_hash: String,
    target_lang: String,
    model_id: String,
    prompt_version: i32,
) -> String {
    crate::hash::translation_cache_key(
        &page_hash,
        &target_lang,
        &model_id,
        prompt_version.max(0) as u32,
    )
}

/// Decode + downscale + re-encode a page image. Returns an empty buffer when the
/// payload cannot be decoded (Kotlin then falls back to `BitmapFactory`).
#[uniffi::export]
pub fn decode_and_resize(
    bytes: Vec<u8>,
    max_width: i32,
    max_height: i32,
    jpeg_quality: i32,
) -> Vec<u8> {
    let (width, height, quality) = clamp_decode_params(max_width, max_height, jpeg_quality);
    crate::image_ops::decode_and_resize(&bytes, width, height, quality).unwrap_or_default()
}

/// Detects speech-bubble candidates (bright, connected, text-dense blobs).
#[uniffi::export]
pub fn detect_bubble_candidates(
    bytes: Vec<u8>,
    max_regions: i32,
    rtl_reading_order: bool,
) -> Vec<RectF> {
    let rects = crate::image_ops::detect_bubble_candidates(
        &bytes,
        clamp_max_regions(max_regions),
        rtl_reading_order,
    )
    .unwrap_or_default();
    rects.into_iter().map(RectF::from).collect()
}

/// Wraps text into bubbles and resolves overlaps for the given viewport.
#[uniffi::export]
pub fn layout_bubbles(
    bubbles: Vec<BubbleInput>,
    viewport_width_dp: i32,
    viewport_height_dp: i32,
) -> Vec<BubbleLayout> {
    let inputs: Vec<LayoutInputBubble> = bubbles.into_iter().map(LayoutInputBubble::from).collect();
    let (width, height) = clamp_viewport_dp(viewport_width_dp, viewport_height_dp);
    crate::layout::compute_bubble_layouts(&inputs, width, height)
        .into_iter()
        .map(BubbleLayout::from)
        .collect()
}

/// Enqueues a chapter's jobs, returning how many were actually accepted.
#[uniffi::export]
pub fn queue_enqueue_chapter(chapter_id: i64, jobs: Vec<TranslationJobSpec>) -> i32 {
    // The legacy JSON decoder rejected the entire Vec on a negative usize.
    if jobs.iter().any(|job| job.page_index < 0) {
        return 0;
    }
    let jobs: Vec<TranslationJob> = jobs.into_iter().map(TranslationJob::from).collect();
    saturating_i32(TranslationQueue::global().enqueue_chapter(chapter_id, jobs))
}

/// Re-scores pending jobs so `current_page` runs first.
#[uniffi::export]
pub fn queue_reprioritize(chapter_id: i64, current_page: i32) {
    TranslationQueue::global().reprioritize(chapter_id, current_page.max(0) as usize);
}

/// Pops the next job to translate, or `None` when the queue is empty.
#[uniffi::export]
pub fn queue_next_job() -> Option<TranslationJobSpec> {
    TranslationQueue::global()
        .next_job()
        .map(TranslationJobSpec::from)
}

/// Reports a job as finished.
#[uniffi::export]
pub fn queue_mark_done(chapter_id: i64, job_id: String, success: bool) {
    TranslationQueue::global().mark_done(chapter_id, &job_id, success);
}

/// Drops every pending job of a chapter.
#[uniffi::export]
pub fn queue_cancel_chapter(chapter_id: i64) {
    TranslationQueue::global().cancel_chapter(chapter_id);
}

/// Progress snapshot for a chapter.
#[uniffi::export]
pub fn queue_progress(chapter_id: i64) -> TranslationProgress {
    TranslationProgress::from(TranslationQueue::global().progress(chapter_id))
}

/// Plans a prefetch window for every request in one bridge call.
#[uniffi::export]
pub fn prefetch_plans_batch(requests: Vec<BatchPrefetchRequest>) -> Vec<BatchPrefetchPlan> {
    let requests: Vec<crate::batch::PrefetchRequest> = requests
        .into_iter()
        .map(|req| crate::batch::PrefetchRequest {
            current_index: req.current_index.max(0) as u32,
            page_count: req.page_count.max(0) as u32,
            forward: req.forward.max(0) as u32,
            backward: req.backward.max(0) as u32,
        })
        .collect();
    crate::batch::prefetch_plans(&requests)
        .into_iter()
        .map(|plan| BatchPrefetchPlan {
            indices: plan.indices,
            forward_len: saturating_i32(plan.forward_len),
        })
        .collect()
}

/// Orders every page of a chapter for prefetching, nearest-first around `current_index`.
#[uniffi::export]
pub fn chapter_prefetch_order(
    current_index: i32,
    page_count: i32,
    forward: i32,
    backward: i32,
) -> Vec<u32> {
    crate::batch::chapter_prefetch_order(
        current_index.max(0) as u32,
        page_count.max(0) as u32,
        forward.max(0) as u32,
        backward.max(0) as u32,
    )
}

/// Computes the crop offset for every split request in one bridge call.
#[uniffi::export]
pub fn half_starts_batch(requests: Vec<BatchSplitRequest>) -> Vec<u32> {
    let requests: Vec<crate::batch::SplitRequest> = requests
        .into_iter()
        .map(|req| crate::batch::SplitRequest {
            width: req.width.max(0) as u32,
            rtl: req.rtl,
            inserted: req.inserted,
            invert: req.invert,
        })
        .collect();
    crate::batch::half_starts(&requests)
}

/// Places every page's translated overlays in one bridge call.
#[uniffi::export]
pub fn place_overlays_batch(
    requests: Vec<BatchOverlayRequest>,
) -> Vec<Vec<BatchPlacedOverlay>> {
    let requests: Vec<crate::overlay::OverlayRequest> = requests
        .into_iter()
        .map(|req| crate::overlay::OverlayRequest {
            bubbles: req.bubbles.into_iter().map(Into::into).collect(),
            viewport_width_px: req.viewport_width_px,
            viewport_height_px: req.viewport_height_px,
            density: req.density,
            font_scale: req.font_scale,
            min_width_dp: req.min_width_dp,
            max_width_dp: req.max_width_dp,
            min_font_sp: req.min_font_sp,
            inset_px: req.inset_px,
        })
        .collect();
    crate::batch::place_overlays_batch(&requests)
        .into_iter()
        .map(|page| page.into_iter().map(BatchPlacedOverlay::from).collect())
        .collect()
}

/// Merges post-OCR regions for every page in one bridge call.
#[uniffi::export]
pub fn merge_regions_batch(
    requests: Vec<BatchOcrMergeRequest>,
) -> Vec<Vec<BatchOcrRegion>> {
    let requests: Vec<crate::ocr_post::OcrMergeRequest> = requests
        .into_iter()
        .map(|req| crate::ocr_post::OcrMergeRequest {
            bubbles: req.bubbles.into_iter().map(Into::into).collect(),
            blocks: req.blocks.into_iter().map(Into::into).collect(),
            rtl_reading_order: req.rtl_reading_order,
        })
        .collect();
    crate::batch::merge_regions_batch(&requests)
        .into_iter()
        .map(|page| page.into_iter().map(BatchOcrRegion::from).collect())
        .collect()
}

/// Computes the dominant ARGB colour for every pixel buffer in one bridge call.
#[uniffi::export]
pub fn dominant_colors_batch(pages: Vec<Vec<u32>>) -> Vec<Option<u32>> {
    crate::batch::dominant_colors_batch(&pages)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::LaidOutBubble;

    #[test]
    fn boundary_clamping_handles_negative_and_extreme_values() {
        assert_eq!(clamp_decode_params(-10, 0, 10), (1, 1, 40));
        assert_eq!(
            clamp_decode_params(99_999, 50_000, 150),
            (16_384, 16_384, 98)
        );
        assert_eq!(clamp_max_regions(-5), 0);
        assert_eq!(clamp_max_regions(500), 64);
        assert_eq!(clamp_viewport_dp(-1, 100), (240.0, 320.0));
        assert_eq!(clamp_viewport_dp(10_000, 10_000), (4096.0, 4096.0));
    }

    #[test]
    fn version_and_hash_match_core() {
        assert_eq!(core_version(), CORE_VERSION.to_string());
        let payload = b"page-bytes".to_vec();
        assert_eq!(page_bytes_hash(payload.clone()), crate::hash::hash_page_bytes(&payload));
        assert_eq!(
            page_bytes_hash(Vec::new()),
            crate::hash::hash_page_bytes(&[]),
            "empty payload must hash like the JNI version (no null shortcut on the typed path)"
        );
    }

    #[test]
    fn negative_prompt_version_is_clamped_like_jni() {
        let expected = crate::hash::translation_cache_key("h", "id", "m", 0);
        assert_eq!(translation_cache_key("h".into(), "id".into(), "m".into(), -7), expected);
    }

    #[test]
    fn decode_resize_returns_empty_buffer_for_garbage() {
        assert!(decode_and_resize(vec![0, 1, 2, 3], 1440, 2048, 85).is_empty());
        assert!(decode_and_resize(Vec::new(), 1440, 2048, 85).is_empty());
    }

    #[test]
    fn detect_candidates_respects_zero_budget_and_garbage_input() {
        assert!(detect_bubble_candidates(vec![0; 16], 0, true).is_empty());
        assert!(detect_bubble_candidates(vec![0; 16], 24, true).is_empty());
    }

    #[test]
    fn layout_pipeline_handles_malformed_numbers_without_panicking() {
        // Same seed/payload as the removed `jni_bridge` JSON test.
        let input = vec![BubbleInput {
            id: "a".to_string(),
            rect: RectF {
                left: -0.5,
                top: 0.02,
                right: 1.5,
                bottom: 0.2,
            },
            text: "hello there this is a fairly long bubble text".to_string(),
            font_scale: 0.0,
        }];
        let laid = layout_bubbles(input, 0, -100);
        assert_eq!(laid.len(), 1);
        assert!(laid[0].font_size_sp >= 7.0);
    }

    #[test]
    fn rect_and_progress_conversions_are_lossless() {
        let rect = NormalizedRect {
            left: 0.125,
            top: 0.25,
            right: 0.5,
            bottom: 0.75,
        };
        assert_eq!(NormalizedRect::from(RectF::from(rect)), rect);

        let progress = ChapterProgress {
            chapter_id: 42,
            total: 7,
            completed: 3,
            failed: 1,
            pending: 3,
            in_flight: 1,
        };
        let dto = TranslationProgress::from(progress);
        assert_eq!(dto.chapter_id, 42);
        assert_eq!(
            (dto.total, dto.completed, dto.failed, dto.pending, dto.in_flight),
            (7, 3, 1, 3, 1)
        );
        assert_eq!(saturating_i32(usize::MAX), i32::MAX);
    }

    /// The typed UniFFI path must produce exactly what the old JSON transport
    /// produced: same records in, same records out.
    #[test]
    fn equivalence_with_legacy_json_transport_for_layouts() {
        let payload = r#"[
            {"id":"a","rect":{"left":0.1,"top":0.05,"right":0.9,"bottom":0.4},"text":"first bubble text","font_scale":1.0},
            {"id":"b","rect":{"left":0.12,"top":0.08,"right":0.88,"bottom":0.42},"text":"second overlapping bubble","font_scale":1.25},
            {"id":"c","rect":{"left":0.2,"top":0.6,"right":0.8,"bottom":0.95},"text":"third bubble near the bottom edge"}
        ]"#;

        // Legacy path: JSON string -> serde -> core.
        let parsed: Vec<LayoutInputBubble> = serde_json::from_str(payload).expect("parse bubbles");
        let legacy: Vec<LaidOutBubble> = crate::layout::compute_bubble_layouts(&parsed, 360.0, 640.0);

        // UniFFI path: records -> core (same clamps applied to the viewport).
        let typed: Vec<BubbleInput> = parsed.iter().map(|b| BubbleInput::from(b.clone())).collect();
        let migrated: Vec<BubbleLayout> = layout_bubbles(typed, 360, 640);

        assert_eq!(legacy.len(), migrated.len());
        for (old, new) in legacy.iter().zip(migrated.iter()) {
            assert_eq!(BubbleLayout::from(old.clone()), *new);
        }
    }

    /// Same equivalence proof for the queue: one job list via JSON, one via records.
    #[test]
    fn uniffi_record_round_trip_preserves_wire_values() {
        let input = TranslationJobSpec {
            job_id: "job".into(),
            chapter_id: -7,
            page_index: i32::MIN,
            cache_key: "cache".into(),
            priority: i32::MAX,
        };
        let internal = TranslationJob::from(input.clone());
        assert_eq!(internal.page_index, 0);
        assert_eq!(TranslationJobSpec::from(internal).page_index, 0);
        assert_eq!(queue_enqueue_chapter(-7, vec![input]), 0);
    }

    proptest::proptest! {
        #[test]
        fn bridge_matches_core(bytes in proptest::collection::vec(0u8..=255, 0..128),
            text in ".{0,40}", n in i32::MIN..=i32::MAX, rtl in proptest::bool::ANY) {
            use proptest::prop_assert_eq;
            prop_assert_eq!(core_version(), env!("CARGO_PKG_VERSION"));
            let hash = page_bytes_hash(bytes.clone());
            prop_assert_eq!(&hash, &crate::hash_page_bytes(&bytes));
            prop_assert_eq!(translation_cache_key(hash.clone(), "JA".into(), text.clone(), n),
                crate::translation_cache_key(&hash, "JA", &text, n.max(0) as u32));
            let w = n.clamp(1, 16384) as u32;
            prop_assert_eq!(decode_and_resize(bytes.clone(), n, 32, n),
                crate::decode_and_resize(&bytes, w, 32, n.clamp(40,98) as u8).unwrap_or_default());
            let limit = n.clamp(0,64) as usize;
            prop_assert_eq!(clamp_max_regions(n), limit);
            let expected = crate::detect_bubble_candidates(&bytes, limit, rtl).unwrap_or_default();
            prop_assert_eq!(detect_bubble_candidates(bytes, n, rtl),
                expected.into_iter().map(RectF::from).collect::<Vec<_>>());
            let input = LayoutInputBubble {
                id: hash, text, font_scale: 1.0,
                rect: NormalizedRect { left: 0.1, top: 0.2, right: 0.8, bottom: 0.9 },
            };
            let expected = crate::compute_bubble_layouts(std::slice::from_ref(&input), n.clamp(240,4096) as f32, 640.0);
            prop_assert_eq!(layout_bubbles(vec![input.into()], n, 640),
                expected.into_iter().map(BubbleLayout::from).collect::<Vec<_>>());
        }

        // Only this property drains the process-wide queue.
        #[test]
        fn queue_cycle_preserves_job_and_counts(chapter in 1i64..i64::MAX, page in 0..1024i32,
            success in proptest::bool::ANY, key in ".{1,20}") {
            use proptest::prop_assert_eq;
            let mut job = TranslationJobSpec { job_id: chapter.to_string(), chapter_id: chapter,
                page_index: page, cache_key: key, priority: 0 };
            let added = queue_enqueue_chapter(chapter, vec![job.clone(), job.clone()]);
            queue_reprioritize(chapter, page);
            let next = queue_next_job();
            let active = queue_progress(chapter);
            queue_mark_done(chapter, job.job_id.clone(), success);
            let done = queue_progress(chapter);
            queue_cancel_chapter(chapter);
            job.priority = 10_000;
            prop_assert_eq!(added, 1);
            prop_assert_eq!(next, Some(job));
            prop_assert_eq!((active.total, active.in_flight), (1,1));
            prop_assert_eq!((done.completed, done.failed, done.pending, done.in_flight),
                (i32::from(success), i32::from(!success), 0, 0));
            prop_assert_eq!(queue_progress(chapter).total, 0);
        }
        #[test]
        fn clamp_decode_params_always_stays_inside_native_contract(
            width in i32::MIN..=i32::MAX,
            height in i32::MIN..=i32::MAX,
            quality in i32::MIN..=i32::MAX,
        ) {
            let (width, height, quality) = clamp_decode_params(width, height, quality);
            proptest::prop_assert!((1..=16_384).contains(&width));
            proptest::prop_assert!((1..=16_384).contains(&height));
            proptest::prop_assert!((40..=98).contains(&quality));
        }

        #[test]
        fn clamp_viewport_always_stays_inside_layout_contract(
            width in i32::MIN..=i32::MAX,
            height in i32::MIN..=i32::MAX,
        ) {
            let (width, height) = clamp_viewport_dp(width, height);
            proptest::prop_assert!((240.0..=4096.0).contains(&width));
            proptest::prop_assert!((320.0..=4096.0).contains(&height));
        }
    }

    #[test]
    fn equivalence_with_legacy_json_transport_for_queue() {
        let payload = r#"[
            {"job_id":"j1","chapter_id":0,"page_index":2,"cache_key":"k2","priority":100},
            {"job_id":"j2","chapter_id":0,"page_index":0,"cache_key":"k0","priority":100},
            {"job_id":"j3","chapter_id":0,"page_index":1,"cache_key":"k1","priority":50}
        ]"#;

        let parsed: Vec<TranslationJob> = serde_json::from_str(payload).expect("parse jobs");
        let legacy_queue = TranslationQueue::new();
        let legacy_added = legacy_queue.enqueue_chapter(9001, parsed.clone());

        let typed_queue = TranslationQueue::new();
        let typed: Vec<TranslationJobSpec> = parsed.iter().map(|j| TranslationJobSpec::from(j.clone())).collect();
        let migrated_added = typed_queue.enqueue_chapter(9001, typed.into_iter().map(TranslationJob::from).collect());

        assert_eq!(legacy_added, migrated_added);
        assert_eq!(legacy_queue.next_job().map(TranslationJobSpec::from), typed_queue.next_job().map(TranslationJobSpec::from));

        legacy_queue.mark_done(9001, "j1", true);
        typed_queue.mark_done(9001, "j1", true);
        assert_eq!(
            TranslationProgress::from(legacy_queue.progress(9001)),
            TranslationProgress::from(typed_queue.progress(9001)),
        );
    }
}

// KMK --> backup sector exports (integrator merge)
use crate::backup::{
    backup_digest_hex, classify_backup, compress_backup, decompress_backup, verify_backup_digest,
    BackupError, SealParams,
};
use crate::phash::{dhash_luma, dhash_rgb, duplicate_groups, hamming, luma_from_rgb};


/// Outcome of a fallible codec call.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BackupResult {
    /// `true` when `code == 0`.
    pub ok: bool,
    /// `0` on success, otherwise a stable `BackupError` code.
    pub code: i32,
    pub bytes: Vec<u8>,
}

impl BackupResult {
    fn from(result: Result<Vec<u8>, BackupError>) -> Self {
        match result {
            Ok(bytes) => Self {
                ok: true,
                code: 0,
                bytes,
            },
            Err(e) => Self {
                ok: false,
                code: e.code(),
                bytes: Vec::new(),
            },
        }
    }
}

/// Format code of a blob: 0 empty, 1 protobuf, 2 gzip, 3 sealed, 4 json, 5 unknown.
#[uniffi::export]
pub fn ffi_classify_backup(blob: Vec<u8>) -> i32 {
    classify_backup(&blob).code()
}

/// Deterministic gzip compression of a protobuf payload.
#[uniffi::export]
pub fn ffi_compress_backup(raw: Vec<u8>) -> BackupResult {
    BackupResult::from(compress_backup(&raw))
}

/// Decompresses a legacy gzip backup or passes raw protobuf through.
#[uniffi::export]
pub fn ffi_decompress_backup(blob: Vec<u8>) -> BackupResult {
    BackupResult::from(decompress_backup(&blob))
}

/// BLAKE3 hex digest of the decompressed payload.
#[uniffi::export]
pub fn ffi_backup_digest_hex(raw: Vec<u8>) -> String {
    backup_digest_hex(&raw)
}

/// Constant-time digest check.
#[uniffi::export]
pub fn ffi_verify_backup_digest(raw: Vec<u8>, expected_hex: String) -> bool {
    verify_backup_digest(&raw, &expected_hex)
}

/// Seals `raw` with AES-256-GCM under an Argon2id key derived from `password`.
#[uniffi::export]
pub fn ffi_seal_backup(
    password: String,
    raw: Vec<u8>,
    m_cost_kib: u32,
    t_cost: u32,
    p_cost: u32,
) -> BackupResult {
    let params = SealParams {
        m_cost_kib,
        t_cost,
        p_cost,
    };
    BackupResult::from(crate::backup::seal_backup(&password, &raw, params))
}

/// Requires an authenticated envelope. Use ffi_decompress_backup for legacy files.
#[uniffi::export]
pub fn ffi_open_backup(password: String, blob: Vec<u8>) -> BackupResult {
    BackupResult::from(crate::backup::open_sealed(&password, &blob))
}

/// 64-bit difference hash of a single-channel image, or null on bad input.
#[uniffi::export]
pub fn ffi_dhash_luma(luma: Vec<u8>, width: u32, height: u32) -> Option<u64> {
    dhash_luma(&luma, width, height)
}

/// 64-bit difference hash of a packed RGB8 image, or null on bad input.
#[uniffi::export]
pub fn ffi_dhash_rgb(rgb: Vec<u8>, width: u32, height: u32) -> Option<u64> {
    dhash_rgb(&rgb, width, height)
}

/// Luma plane of a packed RGB8 image; empty when the buffer size is wrong.
#[uniffi::export]
pub fn ffi_luma_from_rgb(rgb: Vec<u8>, width: u32, height: u32) -> Vec<u8> {
    luma_from_rgb(&rgb, width, height).unwrap_or_default()
}

/// Hamming distance between two 64-bit hashes.
#[uniffi::export]
pub fn ffi_hash_distance(a: u64, b: u64) -> u32 {
    hamming(a, b)
}

/// Connected components of the "distance <= max_distance" graph, as index lists.
#[uniffi::export]
pub fn ffi_duplicate_groups(hashes: Vec<u64>, max_distance: u32) -> Vec<Vec<u32>> {
    duplicate_groups(&hashes, max_distance)
        .into_iter()
        .map(|group| group.into_iter().map(|i| i as u32).collect())
        .collect()
}

#[cfg(test)]
mod backup_tests {
    use super::*;

    use proptest::prelude::*;

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]
        #[test]
        fn bridge_round_trips(raw in prop::collection::vec(any::<u8>(), 0..2048), index in any::<usize>()) {
            let gzip = ffi_compress_backup(raw.clone()).bytes;
            prop_assert_eq!(ffi_classify_backup(gzip.clone()), 2);
            let decoded = ffi_decompress_backup(gzip);
            prop_assert!(decoded.ok);
            prop_assert_eq!(&decoded.bytes, &raw);
            prop_assert!(ffi_verify_backup_digest(decoded.bytes, ffi_backup_digest_hex(raw.clone())));
            let seal = || ffi_seal_backup("pw".into(), raw.clone(), 8, 1, 1).bytes;
            let mut blob = seal();
            prop_assert_ne!(&blob, &seal());
            prop_assert_eq!(crate::backup::sealed_params(&blob).unwrap().m_cost_kib, 8);
            prop_assert_eq!(crate::backup::open_backup("pw", &blob).unwrap(), raw.clone());
            let opened = ffi_open_backup("pw".into(), blob.clone());
            prop_assert!(opened.ok);
            prop_assert_eq!(&opened.bytes, &raw);
            let pos = index % blob.len();
            blob[pos] ^= 1;
            prop_assert!(!ffi_open_backup("pw".into(), blob).ok);
        }

        #[test]
        fn image_bridge(rgb in prop::collection::vec(any::<u8>(), 216), a in any::<u64>(), b in any::<u64>()) {
            let plane = ffi_luma_from_rgb(rgb.clone(), 9, 8);
            prop_assert_eq!(plane.len(), 72);
            prop_assert_eq!(ffi_dhash_rgb(rgb, 9, 8), ffi_dhash_luma(plane, 9, 8));
            prop_assert_eq!(ffi_hash_distance(a,b), (a^b).count_ones());
            prop_assert_eq!(ffi_duplicate_groups(vec![a,b], (a^b).count_ones()), vec![vec![0,1]]);
        }
    }

    #[test]
    fn invalid_is_distinct_from_descending_gradient() {
        let row = [90, 80, 70, 60, 50, 40, 30, 20, 10];
        assert_ne!(
            ffi_dhash_luma(row.repeat(8), 9, 8),
            ffi_dhash_luma(vec![], 9, 8)
        );
        let rgb = row.repeat(8).into_iter().flat_map(|v| [v; 3]).collect();
        assert_ne!(ffi_dhash_rgb(rgb, 9, 8), ffi_dhash_rgb(vec![], 9, 8));
    }

    #[test]
    fn password_restore_requires_authentication() {
        let mut blob = ffi_seal_backup("pw".into(), vec![42], 8, 1, 1).bytes;
        assert_eq!(ffi_open_backup("pw".into(), blob.clone()).bytes, [42]);
        blob[0] ^= 1;
        let rejected = ffi_open_backup("pw".into(), blob);
        assert!(!rejected.ok && rejected.bytes.is_empty());
        assert_eq!(rejected.code, BackupError::BadHeader.code());
    }

    #[test]
    fn records_carry_the_error_code() {
        let empty = ffi_decompress_backup(Vec::new());
        assert!(!empty.ok);
        assert_eq!(empty.code, BackupError::Empty.code());
        assert!(empty.bytes.is_empty());

        let ok = ffi_compress_backup(b"payload".to_vec());
        assert!(ok.ok);
        assert_eq!(ok.code, 0);
        assert_eq!(ffi_decompress_backup(ok.bytes).bytes, b"payload".to_vec());
    }

    #[test]
    fn batch_exports_match_single_item_functions() {
        assert!(prefetch_plans_batch(Vec::new()).is_empty());
        assert!(half_starts_batch(Vec::new()).is_empty());
        assert!(place_overlays_batch(Vec::new()).is_empty());
        assert!(merge_regions_batch(Vec::new()).is_empty());
        assert!(dominant_colors_batch(Vec::new()).is_empty());

        let prefetch = prefetch_plans_batch(vec![
            BatchPrefetchRequest {
                current_index: 5,
                page_count: 9,
                forward: 2,
                backward: 2,
            },
            BatchPrefetchRequest {
                current_index: -3,
                page_count: -1,
                forward: -2,
                backward: -1,
            },
        ]);
        assert_eq!(
            prefetch[0].indices,
            crate::prefetch::plan_prefetch(5, 9, 2, 2).indices
        );
        assert_eq!(prefetch[0].forward_len, 2);
        assert!(prefetch[1].indices.is_empty());
        assert_eq!(
            chapter_prefetch_order(5, 9, 2, 2),
            crate::batch::chapter_prefetch_order(5, 9, 2, 2)
        );
        assert_eq!(
            chapter_prefetch_order(-1, 9, 2, 2),
            chapter_prefetch_order(0, 9, 2, 2)
        );
        assert!(chapter_prefetch_order(0, 0, 2, 2).is_empty());

        let starts = half_starts_batch(vec![
            BatchSplitRequest {
                width: 1081,
                rtl: true,
                inserted: false,
                invert: false,
            },
            BatchSplitRequest {
                width: -10,
                rtl: false,
                inserted: false,
                invert: false,
            },
        ]);
        assert_eq!(starts, vec![541, 0]);
        assert_eq!(starts[0], crate::prefetch::reader_half_start(1081, true, false, false));

        let bubbles = vec![BubbleLayout {
            id: "b".to_string(),
            rect: RectF {
                left: 0.1,
                top: 0.2,
                right: 0.8,
                bottom: 0.5,
            },
            lines: vec!["Halo dunia".to_string()],
            font_size_sp: 16.0,
            line_height_sp: 20.0,
            horizontal_padding_dp: 6.0,
            vertical_padding_dp: 5.0,
        }];
        let overlay_req = BatchOverlayRequest {
            bubbles: bubbles.clone(),
            viewport_width_px: 360.0,
            viewport_height_px: 640.0,
            density: 1.0,
            font_scale: 1.0,
            min_width_dp: 76.0,
            max_width_dp: 260.0,
            min_font_sp: 10.0,
            inset_px: 0.0,
        };
        let placed = place_overlays_batch(vec![overlay_req.clone()]);
        let single = crate::overlay::place_overlays(&crate::overlay::OverlayRequest {
            bubbles: bubbles
                .iter()
                .cloned()
                .map(crate::layout::LaidOutBubble::from)
                .collect(),
            viewport_width_px: 360.0,
            viewport_height_px: 640.0,
            ..Default::default()
        });
        assert_eq!(placed.len(), 1);
        assert_eq!(
            placed[0][0],
            BatchPlacedOverlay::from(single[0].clone())
        );

        let merge_req = BatchOcrMergeRequest {
            bubbles: vec![RectF {
                left: 0.1,
                top: 0.2,
                right: 0.8,
                bottom: 0.5,
            }],
            blocks: vec![BatchOcrBlock {
                rect: RectF {
                    left: 0.1,
                    top: 0.2,
                    right: 0.8,
                    bottom: 0.5,
                },
                text: "Halo dunia".to_string(),
            }],
            rtl_reading_order: false,
        };
        let merged = merge_regions_batch(vec![merge_req]);
        let single_merged = crate::ocr_post::merge_regions(
            &[NormalizedRect {
                left: 0.1,
                top: 0.2,
                right: 0.8,
                bottom: 0.5,
            }],
            &[crate::ocr_post::OcrBlock {
                rect: NormalizedRect {
                    left: 0.1,
                    top: 0.2,
                    right: 0.8,
                    bottom: 0.5,
                },
                text: "Halo dunia".to_string(),
            }],
            false,
        );
        assert_eq!(
            merged[0],
            single_merged
                .into_iter()
                .map(BatchOcrRegion::from)
                .collect::<Vec<_>>()
        );

        let pages = vec![
            vec![0xff123456u32; 16],
            Vec::new(),
            vec![0x00123456u32; 16],
        ];
        let colors = dominant_colors_batch(pages.clone());
        assert_eq!(colors[0], crate::palette::dominant_color_argb(&pages[0]));
        assert_eq!(colors[1], None);
        assert_eq!(colors[2], None);
    }

    #[test]
    fn hash_helpers_agree_with_the_core_module() {
        let luma = vec![10u8; 32 * 32];
        assert_eq!(
            ffi_dhash_luma(luma.clone(), 32, 32),
            dhash_luma(&luma, 32, 32)
        );
        assert_eq!(ffi_dhash_luma(vec![0u8; 5], 32, 32), None);
        assert_eq!(ffi_hash_distance(0, u64::MAX), 64);
        assert_eq!(ffi_duplicate_groups(vec![7, 7, 8], 0), vec![vec![0u32, 1]]);
    }
}

// KMK <--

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

use crate::domain_batch::{
    DomainBatchRequest, DomainBatchResponse, DomainChapterReadFlag, DomainRetryAttempt,
    DomainRetryDelay, DomainScheduleInput, DomainScheduleOutput,
};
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

/// One page of an [`onnx_ocr_batch`] call. Kotlin: `OnnxOcrRequest`.
/// Model paths are plain files (app `filesDir/onnx-ocr/`); empty path = no model,
/// which the Kotlin side treats as "fall back to ML Kit".
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OnnxOcrRequest {
    pub page_index: i32,
    pub bytes: Vec<u8>,
    pub det_model_path: String,
    pub rec_model_path: String,
    pub charset_path: String,
}

/// One recognised block from [`onnx_ocr_batch`]. Kotlin: `OnnxOcrBlock`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OnnxOcrBlock {
    pub rect: RectF,
    pub text: String,
    pub confidence: f32,
}

/// Result row of [`onnx_ocr_batch`]. Kotlin: `OnnxOcrPageResult`.
/// `engine` is `onnx-ppocr` on success and empty when the page failed, so the
/// Kotlin facade can fall back to ML Kit per page.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct OnnxOcrPageResult {
    pub page_index: i32,
    pub engine: String,
    pub blocks: Vec<OnnxOcrBlock>,
    pub score: i64,
}

// ---------------------------------------------------------------------------
// Batch records (wave BATCH): one call carries a whole list/document
// ---------------------------------------------------------------------------

/// One cache-key lookup inside [`cache_keys_batch`]. Kotlin: `CacheKeyRequest`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct CacheKeyRequest {
    pub page_hash: String,
    pub target_lang: String,
    pub model_id: String,
    pub prompt_version: i32,
}

/// One page of a [`prepare_page_keys_batch`] call. Kotlin: `PageKeyRequest`.
///
/// `page_index` is an opaque tag echoed back in [`PageKeyResult`]; it is never
/// used to index anything, so a negative value is fine (the manager keys its
/// per-page map with it).
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PageKeyRequest {
    pub page_index: i32,
    pub bytes: Vec<u8>,
    pub target_lang: String,
    pub model_id: String,
    pub prompt_version: i32,
}

/// Result row of [`prepare_page_keys_batch`]. Kotlin: `PageKeyResult`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PageKeyResult {
    pub page_index: i32,
    pub page_hash: String,
    pub cache_key: String,
}

/// One page of a [`layout_bubbles_batch`] call. Kotlin: `PageLayoutRequest`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageLayoutRequest {
    pub page_index: i32,
    pub bubbles: Vec<BubbleInput>,
    pub viewport_width_dp: i32,
    pub viewport_height_dp: i32,
}

/// Result row of [`layout_bubbles_batch`]. Kotlin: `PageLayoutResult`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageLayoutResult {
    pub page_index: i32,
    pub bubbles: Vec<BubbleLayout>,
}

/// One page of a [`detect_bubbles_batch`] call. Kotlin: `PageDetectRequest`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageDetectRequest {
    pub page_index: i32,
    pub bytes: Vec<u8>,
    pub max_regions: i32,
    pub rtl_reading_order: bool,
}

/// Result row of [`detect_bubbles_batch`]. Kotlin: `PageDetectResult`.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PageDetectResult {
    pub page_index: i32,
    pub rects: Vec<RectF>,
}

/// One finished job reported to [`queue_mark_done_batch`] / [`queue_tick`].
/// Kotlin: `JobOutcome`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct JobOutcome {
    pub chapter_id: i64,
    pub job_id: String,
    pub success: bool,
}

/// Result of [`queue_tick`]: the jobs handed out for this round plus the
/// progress snapshot of the chapters the caller asked about.
/// Kotlin: `QueueBatchTick`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QueueBatchTick {
    pub jobs: Vec<TranslationJobSpec>,
    pub progress: Vec<TranslationProgress>,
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

/// Shared `prompt_version` clamp + cache-key derivation, used by the singular
/// export and every batch export so both paths cannot drift apart.
fn cache_key_for(page_hash: &str, target_lang: &str, model_id: &str, prompt_version: i32) -> String {
    crate::hash::translation_cache_key(page_hash, target_lang, model_id, prompt_version.max(0) as u32)
}

/// How many jobs one batch hand-out may carry. Bounded so a caller cannot ask
/// the queue for an unbounded `Vec` allocation.
fn clamp_batch_limit(limit: i32) -> usize {
    limit.clamp(0, 64) as usize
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
    cache_key_for(&page_hash, &target_lang, &model_id, prompt_version)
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

// ---------------------------------------------------------------------------
// Batch exports (wave BATCH)
//
// Every function below has the same per-item semantics as its singular
// counterpart: a list is processed inside one boundary crossing and the results
// come back in request order, so `batch([a, b]) == [per_item(a), per_item(b)]`.
// The property tests at the bottom of this module assert exactly that.
// ---------------------------------------------------------------------------

/// BLAKE3 hex digests for a whole page list in one crossing.
#[uniffi::export]
pub fn page_hashes_batch(pages: Vec<Vec<u8>>) -> Vec<String> {
    pages.iter().map(|page| crate::hash::hash_page_bytes(page)).collect()
}

/// Cache keys for a whole list of (hash, lang, model, version) tuples.
#[uniffi::export]
pub fn cache_keys_batch(requests: Vec<CacheKeyRequest>) -> Vec<String> {
    requests
        .iter()
        .map(|request| {
            cache_key_for(
                &request.page_hash,
                &request.target_lang,
                &request.model_id,
                request.prompt_version,
            )
        })
        .collect()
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

/// Page hash **and** cache key for a whole page list — the production hot path
/// of `ChapterTranslationManager.processPageJob`, which previously crossed the
/// boundary twice per page (`page_bytes_hash` + `translation_cache_key`).
#[uniffi::export]
pub fn prepare_page_keys_batch(requests: Vec<PageKeyRequest>) -> Vec<PageKeyResult> {
    // Fused production path, built on the two batch primitives so the whole
    // list is hashed in one pass and keyed in one pass.
    let hashes = page_hashes_batch(requests.iter().map(|request| request.bytes.clone()).collect());
    let cache_keys = cache_keys_batch(
        requests
            .iter()
            .zip(&hashes)
            .map(|(request, page_hash)| CacheKeyRequest {
                page_hash: page_hash.clone(),
                target_lang: request.target_lang.clone(),
                model_id: request.model_id.clone(),
                prompt_version: request.prompt_version,
            })
            .collect(),
    );
    requests
        .into_iter()
        .zip(hashes)
        .zip(cache_keys)
        .map(|((request, page_hash), cache_key)| PageKeyResult {
            page_index: request.page_index,
            page_hash,
            cache_key,
        })
        .collect()
}

/// Bubble detection for a whole list of page images.
#[uniffi::export]
pub fn detect_bubbles_batch(requests: Vec<PageDetectRequest>) -> Vec<PageDetectResult> {
    requests
        .into_iter()
        .map(|request| {
            let rects = crate::image_ops::detect_bubble_candidates(
                &request.bytes,
                clamp_max_regions(request.max_regions),
                request.rtl_reading_order,
            )
            .unwrap_or_default();
            PageDetectResult {
                page_index: request.page_index,
                rects: rects.into_iter().map(RectF::from).collect(),
            }
        })
        .collect()
}

/// Text layout for a whole list of pages, each with its own viewport.
#[uniffi::export]
pub fn layout_bubbles_batch(requests: Vec<PageLayoutRequest>) -> Vec<PageLayoutResult> {
    requests
        .into_iter()
        .map(|request| {
            let inputs: Vec<LayoutInputBubble> =
                request.bubbles.into_iter().map(LayoutInputBubble::from).collect();
            let (width, height) =
                clamp_viewport_dp(request.viewport_width_dp, request.viewport_height_dp);
            let bubbles = crate::layout::compute_bubble_layouts(&inputs, width, height)
                .into_iter()
                .map(BubbleLayout::from)
                .collect();
            PageLayoutResult {
                page_index: request.page_index,
                bubbles,
            }
        })
        .collect()
}

/// Pops up to `limit` jobs in the same order as repeated [`queue_next_job`] calls.
#[uniffi::export]
pub fn queue_next_jobs(limit: i32) -> Vec<TranslationJobSpec> {
    let queue = TranslationQueue::global();
    (0..clamp_batch_limit(limit))
        .filter_map(|_| queue.next_job())
        .map(TranslationJobSpec::from)
        .collect()
}

/// Reports a whole batch of finished jobs, returning one progress snapshot per
/// distinct chapter in the batch (first-appearance order). Stale/untracked
/// completions are ignored by the queue exactly like in [`queue_mark_done`].
#[uniffi::export]
pub fn queue_mark_done_batch(entries: Vec<JobOutcome>) -> Vec<TranslationProgress> {
    let queue = TranslationQueue::global();
    let mut touched: Vec<i64> = Vec::new();
    for entry in &entries {
        queue.mark_done(entry.chapter_id, &entry.job_id, entry.success);
        if !touched.contains(&entry.chapter_id) {
            touched.push(entry.chapter_id);
        }
    }
    touched
        .into_iter()
        .map(|chapter_id| TranslationProgress::from(queue.progress(chapter_id)))
        .collect()
}

/// Progress snapshots for a whole list of chapters, in request order.
#[uniffi::export]
pub fn queue_progress_batch(chapter_ids: Vec<i64>) -> Vec<TranslationProgress> {
    let queue = TranslationQueue::global();
    chapter_ids
        .into_iter()
        .map(|chapter_id| TranslationProgress::from(queue.progress(chapter_id)))
        .collect()
}

/// One worker round in a single crossing: report the jobs that just finished,
/// snapshot the progress the caller wants to display, and hand out the next
/// `next_limit` jobs.
///
/// The mutation order mirrors the Kotlin worker loop it replaces — `mark_done`
/// -> `progress` -> `next_job`, in that order — because handing a job out moves
/// it from `pending` to `in_flight`. Snapshotting after the hand-out would
/// report one page fewer as pending than the loop observes today, and
/// `ChapterTranslationManager` gates "still translating" on `pending`, so the
/// reader would flicker to finished while a page is still being processed.
#[uniffi::export]
pub fn queue_tick(
    next_limit: i32,
    done: Vec<JobOutcome>,
    progress_chapters: Vec<i64>,
) -> QueueBatchTick {
    // 1) report the previous round's results (same mutation order as the
    //    per-item `queue_mark_done`),
    // 2) snapshot the progress the caller displays *before* the hand-out,
    // 3) hand out the next jobs.
    queue_mark_done_batch(done);
    let progress = queue_progress_batch(progress_chapters);
    let jobs = queue_next_jobs(next_limit);
    QueueBatchTick { jobs, progress }
}

// Domain-rule batches
// ---------------------------------------------------------------------------
//
// The wave-A ports of the six domain rules crossed the bridge once per item, so
// the ~110 µs per-call cost dominated every measurement (`RUST50-REPORT-domain.md`).
// These wrappers take the *whole* list of a refresh and answer it in one crossing;
// the pure logic and the parity notes live in `crate::domain_batch`.

/// Schedules a whole library refresh. One call for every manga row.
#[uniffi::export]
pub fn batch_schedule(
    inputs: Vec<DomainScheduleInput>,
    window_lower: i64,
    window_upper: i64,
) -> Vec<DomainScheduleOutput> {
    crate::domain_batch::batch_schedule(inputs, window_lower, window_upper)
}

/// Retry delays for every attempt of every request of a chapter.
#[uniffi::export]
pub fn batch_retry_delays(attempts: Vec<DomainRetryAttempt>) -> Vec<DomainRetryDelay> {
    crate::domain_batch::batch_retry_delays(attempts)
}

/// Filesystem-safe cache names for a whole page batch.
#[uniffi::export]
pub fn batch_cache_names(keys: Vec<String>) -> Vec<String> {
    crate::domain_batch::batch_cache_names(keys)
}

/// JSON array slices for every reply of a chapter.
#[uniffi::export]
pub fn batch_response_slices(raws: Vec<String>) -> Vec<String> {
    crate::domain_batch::batch_response_slices(raws)
}

/// Indices kept by the unread filter of one chapter list.
#[uniffi::export]
pub fn batch_read_indices(flags: Vec<DomainChapterReadFlag>, read_mode: i32) -> Vec<i64> {
    crate::domain_batch::batch_read_indices(flags, read_mode)
}

/// Category ids with the system category removed.
#[uniffi::export]
pub fn batch_category_ids(ids: Vec<i64>) -> Vec<i64> {
    crate::domain_batch::batch_category_ids(ids)
}

/// Every domain rule of one refresh document in a single crossing.
#[uniffi::export]
pub fn batch_domain_plan(request: DomainBatchRequest) -> DomainBatchResponse {
    crate::domain_batch::batch_plan(request)
}

// KMK --> migration sector batch exports
/// Whole data-migration list planned in one crossing: strategy plus the
/// indices to run, in execution order. Mirrors `MigrationStrategyFactory`
/// and the strategy filters; migration bodies stay Kotlin.
#[uniffi::export]
pub fn plan_migration_batch(
    old: i32,
    new: i32,
    versions: Vec<f32>,
) -> crate::migration::MigrationPlan {
    crate::migration::plan_migration_batch(old, new, versions)
}

/// Every row's source id remapped through sequential renames, one crossing.
#[uniffi::export]
pub fn remap_source_ids_batch(
    ids: Vec<i64>,
    pairs: Vec<crate::migration::MigrationSourceIdPair>,
) -> Vec<i64> {
    crate::migration::remap_source_ids_batch(ids, pairs)
}

/// Pinned-source set after sequential renames, one crossing.
#[uniffi::export]
pub fn remap_pinned_sources_batch(
    pinned: Vec<String>,
    pairs: Vec<crate::migration::MigrationSourceIdPair>,
) -> Vec<String> {
    crate::migration::remap_pinned_sources_batch(pinned, pairs)
}
// KMK <--
// KMK --> parsing sector batch exports
/// One parsed legacy `details.json` document; mirrors
/// `core-metadata/.../MangaDetails.kt`. `error` is set instead of `details`
/// when that single document is rejected, so one bad file never fails a batch.
#[derive(Debug, PartialEq, uniffi::Record)]
pub struct MangaDetailsRecord {
    pub title: Option<String>,
    pub author: Option<String>,
    pub artist: Option<String>,
    pub description: Option<String>,
    pub genre: Option<Vec<String>>,
    pub status: Option<i32>,
}

#[derive(Debug, PartialEq, uniffi::Record)]
pub struct MangaDetailsBatchItem {
    pub index: u32,
    pub details: Option<MangaDetailsRecord>,
    pub error: Option<String>,
}

fn parse_manga_details_one(input: &[u8]) -> Result<MangaDetailsRecord, String> {
    const LIMIT: usize = 256 * 1024;
    if input.len() > LIMIT {
        return Err("metadata exceeds 256 KiB".to_owned());
    }
    let text = std::str::from_utf8(input).map_err(|_| "invalid UTF-8".to_owned())?;
    if !text
        .trim_start_matches([' ', '\t', '\n', '\r'])
        .starts_with('{')
    {
        return Err("expected a JSON object".to_owned());
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Raw {
        title: Option<String>,
        author: Option<String>,
        artist: Option<String>,
        description: Option<String>,
        genre: Option<Vec<String>>,
        status: Option<i32>,
    }
    let raw: Raw = serde_json::from_str(text)
        .map_err(|e| format!("invalid manga JSON at {}:{}", e.line(), e.column()))?;
    Ok(MangaDetailsRecord {
        title: raw.title,
        author: raw.author,
        artist: raw.artist,
        description: raw.description,
        genre: raw.genre,
        status: raw.status,
    })
}

/// Batch-parse many legacy `details.json` documents in one bridge crossing.
/// Order and indices are preserved; per-item results match parsing each
/// document on its own (property-tested in `rust-core/parsing`).
#[uniffi::export]
pub fn batch_parse_manga_details(inputs: Vec<Vec<u8>>) -> Vec<MangaDetailsBatchItem> {
    inputs
        .iter()
        .enumerate()
        .map(|(index, input)| match parse_manga_details_one(input) {
            Ok(details) => MangaDetailsBatchItem {
                index: index as u32,
                details: Some(details),
                error: None,
            },
            Err(error) => MangaDetailsBatchItem {
                index: index as u32,
                details: None,
                error: Some(error),
            },
        })
        .collect()
}
// KMK <--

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

/// On-device ONNX OCR (PP-OCR det+rec via tract) for a batch of pages: the ML Kit
/// replacement. A page whose models are missing or whose inference fails comes
/// back with an empty `engine`, which is the Kotlin side's cue to fall back to
/// ML Kit for that page. Page images never leave the device; only the recognised
/// text crosses to the translator, exactly like the ML Kit path.
#[uniffi::export]
pub fn onnx_ocr_batch(requests: Vec<OnnxOcrRequest>) -> Vec<OnnxOcrPageResult> {
    requests
        .into_iter()
        .map(|req| {
            let config = crate::onnx_ocr::OnnxOcrConfig {
                det_model_path: req.det_model_path,
                rec_model_path: req.rec_model_path,
                charset_path: req.charset_path,
                det_threshold: 0.0,
                box_threshold: 0.0,
                max_boxes: 0,
            };
            match crate::onnx_ocr::recognize_page(&req.bytes, &config) {
                Ok(blocks) => {
                    let score =
                        crate::onnx_ocr::score_texts(blocks.iter().map(|b| b.text.as_str()));
                    OnnxOcrPageResult {
                        page_index: req.page_index,
                        engine: "onnx-ppocr".to_string(),
                        blocks: blocks
                            .into_iter()
                            .map(|b| OnnxOcrBlock {
                                rect: b.rect.into(),
                                text: b.text,
                                confidence: b.confidence,
                            })
                            .collect(),
                        score,
                    }
                }
                Err(_) => OnnxOcrPageResult {
                    page_index: req.page_index,
                    engine: String::new(),
                    blocks: Vec::new(),
                    score: 0,
                },
            }
        })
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


// ===========================================================================
// Komikku Apex 2026 UniFFI Exports (Featherlight Engine)
// ===========================================================================

use crate::apex_features::{
    ApexSearchItem, CoverCandidate, GutterCropBounds, HttpHeaderPair, LibraryRepairCandidate,
    LibraryRepairReport, MissingChapterSummary, OpdsEntry, ReadingEvent, ReadingWrapReport,
    StreamingBackupChunk, TtsChunk, YomitanEntry,
};

#[uniffi::export]
pub fn apex_filter_library_boolean(
    items: Vec<ApexSearchItem>,
    query: String,
    content_pref: i32,
) -> Vec<i64> {
    crate::apex_features::filter_library_boolean_ast(&items, &query, content_pref)
}

#[uniffi::export]
pub fn apex_compute_reading_insights(
    events: Vec<ReadingEvent>,
    now_epoch_sec: i64,
) -> ReadingWrapReport {
    crate::apex_features::compute_reading_insights(&events, now_epoch_sec)
}

#[uniffi::export]
pub fn apex_lookup_yomitan(
    query: String,
    dictionary: Vec<YomitanEntry>,
    max_results: u32,
) -> Vec<YomitanEntry> {
    crate::apex_features::lookup_yomitan_terms(&query, &dictionary, max_results)
}

#[uniffi::export]
pub fn apex_pick_smart_cover(candidates: Vec<CoverCandidate>) -> i32 {
    crate::apex_features::pick_smart_cover_index(&candidates)
}

#[uniffi::export]
pub fn apex_detect_gutter_crop(luma: Vec<u8>, width: u32, height: u32) -> GutterCropBounds {
    crate::apex_features::detect_gutter_crop_bounds(&luma, width, height)
}

#[uniffi::export]
pub fn apex_should_block_webview_url(url: String, custom_blocked_hosts: Vec<String>) -> bool {
    crate::apex_features::should_block_webview_url(&url, &custom_blocked_hosts)
}

#[uniffi::export]
pub fn apex_redact_http_headers(headers: Vec<HttpHeaderPair>) -> Vec<HttpHeaderPair> {
    crate::apex_features::redact_http_headers(&headers)
}

#[uniffi::export]
pub fn apex_build_fingerprint_spoof_js(session_seed: u64) -> String {
    crate::apex_features::build_fingerprint_spoof_js(session_seed)
}

#[uniffi::export]
pub fn apex_analyze_missing_chapters(chapter_numbers: Vec<f32>) -> MissingChapterSummary {
    crate::apex_features::analyze_missing_chapters(&chapter_numbers)
}

#[uniffi::export]
pub fn apex_plan_library_repair(entries: Vec<LibraryRepairCandidate>) -> LibraryRepairReport {
    crate::apex_features::plan_library_repair(&entries)
}

#[uniffi::export]
pub fn apex_parse_opds_catalog(xml: String) -> Vec<OpdsEntry> {
    crate::apex_features::parse_opds_catalog(&xml)
}

#[uniffi::export]
pub fn apex_chunk_novel_for_tts(
    text: String,
    max_chars: u32,
    words_per_minute: u32,
) -> Vec<TtsChunk> {
    crate::apex_features::chunk_novel_for_tts(&text, max_chars, words_per_minute)
}

#[uniffi::export]
pub fn apex_split_backup_streaming(
    payload: Vec<u8>,
    chunk_size: u32,
) -> Vec<StreamingBackupChunk> {
    crate::apex_features::split_backup_streaming_chunks(&payload, chunk_size)
}

#[uniffi::export]
pub fn apex_reassemble_backup_streaming(chunks: Vec<StreamingBackupChunk>) -> Option<Vec<u8>> {
    crate::apex_features::reassemble_backup_streaming_chunks(&chunks)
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
        assert_eq!(
            page_bytes_hash(payload.clone()),
            crate::hash::hash_page_bytes(&payload)
        );
        assert_eq!(
            page_bytes_hash(Vec::new()),
            crate::hash::hash_page_bytes(&[]),
            "empty payload must hash like the JNI version (no null shortcut on the typed path)"
        );
    }

    #[test]
    fn negative_prompt_version_is_clamped_like_jni() {
        let expected = crate::hash::translation_cache_key("h", "id", "m", 0);
        assert_eq!(
            translation_cache_key("h".into(), "id".into(), "m".into(), -7),
            expected
        );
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
            (
                dto.total,
                dto.completed,
                dto.failed,
                dto.pending,
                dto.in_flight
            ),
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
        let legacy: Vec<LaidOutBubble> =
            crate::layout::compute_bubble_layouts(&parsed, 360.0, 640.0);

        // UniFFI path: records -> core (same clamps applied to the viewport).
        let typed: Vec<BubbleInput> = parsed
            .iter()
            .map(|b| BubbleInput::from(b.clone()))
            .collect();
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
            let _guard = queue_test_guard();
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
        let typed: Vec<TranslationJobSpec> = parsed
            .iter()
            .map(|j| TranslationJobSpec::from(j.clone()))
            .collect();
        let migrated_added = typed_queue
            .enqueue_chapter(9001, typed.into_iter().map(TranslationJob::from).collect());

        assert_eq!(legacy_added, migrated_added);
        assert_eq!(
            legacy_queue.next_job().map(TranslationJobSpec::from),
            typed_queue.next_job().map(TranslationJobSpec::from)
        );

        legacy_queue.mark_done(9001, "j1", true);
        typed_queue.mark_done(9001, "j1", true);
        assert_eq!(
            TranslationProgress::from(legacy_queue.progress(9001)),
            TranslationProgress::from(typed_queue.progress(9001)),
        );
    }

    // -----------------------------------------------------------------------
    // Wave BATCH: `batch(list) == [per_item(item) for item in list]`
    // -----------------------------------------------------------------------

    /// Serializes the tests that drain the process-wide queue. `next_job()` pops
    /// the globally best job, so two queue tests running in parallel would steal
    /// each other's hand-outs.
    static QUEUE_TEST_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// Every queue test starts (and ends) with a drained global queue: the queue
    /// outlives the test process, so a case that asserts "nothing to hand out"
    /// has to clean up after the tests that enqueue work.
    fn queue_test_guard() -> std::sync::MutexGuard<'static, ()> {
        let guard = QUEUE_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        TranslationQueue::global().clear_all();
        guard
    }

    fn spec(chapter_id: i64, job_id: &str, page_index: i32, priority: i32) -> TranslationJobSpec {
        TranslationJobSpec {
            job_id: job_id.to_string(),
            chapter_id,
            page_index,
            cache_key: format!("key-{page_index}"),
            priority,
        }
    }

    fn done(chapter_id: i64, job_id: &str, success: bool) -> JobOutcome {
        JobOutcome {
            chapter_id,
            job_id: job_id.to_string(),
            success,
        }
    }

    fn page_indices(jobs: &[TranslationJobSpec]) -> Vec<i32> {
        jobs.iter().map(|job| job.page_index).collect()
    }

    /// Synthetic page with one bright text bubble, encoded as PNG.
    fn bubble_page_png() -> Vec<u8> {
        use image::{DynamicImage, ImageBuffer, ImageFormat, Luma};
        let mut img = ImageBuffer::from_pixel(300, 400, Luma([24u8]));
        for y in 40..160 {
            for x in 40..200 {
                img.put_pixel(x, y, Luma([245u8]));
            }
        }
        for y in 60..140 {
            for x in [70u32, 75, 100, 105, 130, 135] {
                if (y % 12) < 9 {
                    img.put_pixel(x, y, Luma([15u8]));
                    img.put_pixel(x + 1, y, Luma([15u8]));
                }
            }
        }
        let mut out = std::io::Cursor::new(Vec::new());
        DynamicImage::ImageLuma8(img)
            .write_to(&mut out, ImageFormat::Png)
            .expect("encode synthetic page");
        out.into_inner()
    }

    #[test]
    fn empty_batches_stay_empty_and_the_job_limit_is_clamped() {
        assert!(page_hashes_batch(Vec::new()).is_empty());
        assert!(cache_keys_batch(Vec::new()).is_empty());
        assert!(prepare_page_keys_batch(Vec::new()).is_empty());
        assert!(layout_bubbles_batch(Vec::new()).is_empty());
        assert!(detect_bubbles_batch(Vec::new()).is_empty());
        assert_eq!(clamp_batch_limit(i32::MIN), 0);
        assert_eq!(clamp_batch_limit(0), 0);
        assert_eq!(clamp_batch_limit(-3), 0);
        assert_eq!(clamp_batch_limit(7), 7);
        assert_eq!(clamp_batch_limit(10_000), 64);

        let _guard = queue_test_guard();
        assert!(queue_next_jobs(0).is_empty());
        assert!(queue_next_jobs(-9).is_empty());
        assert!(queue_progress_batch(Vec::new()).is_empty());
        assert!(queue_mark_done_batch(Vec::new()).is_empty());
        let idle = queue_tick(2, Vec::new(), Vec::new());
        assert!(idle.jobs.is_empty());
        assert!(idle.progress.is_empty());
    }

    #[test]
    fn prepare_page_keys_batch_matches_per_item_results() {
        let pages: Vec<Vec<u8>> = vec![b"first page".to_vec(), Vec::new(), vec![0xABu8; 4096]];
        let requests: Vec<PageKeyRequest> = pages
            .iter()
            .enumerate()
            .map(|(i, bytes)| PageKeyRequest {
                page_index: i as i32,
                bytes: bytes.clone(),
                target_lang: "ID".to_string(),
                model_id: "gemini".to_string(),
                prompt_version: i as i32 - 1,
            })
            .collect();

        let batched = prepare_page_keys_batch(requests.clone());
        assert_eq!(batched.len(), requests.len());
        for (request, row) in requests.iter().zip(batched.iter()) {
            assert_eq!(row.page_index, request.page_index, "request order must survive");
            assert_eq!(row.page_hash, page_bytes_hash(request.bytes.clone()));
            assert_eq!(row.page_hash, crate::hash::hash_page_bytes(&request.bytes));
            assert_eq!(
                row.cache_key,
                translation_cache_key(
                    row.page_hash.clone(),
                    request.target_lang.clone(),
                    request.model_id.clone(),
                    request.prompt_version,
                )
            );
        }
    }

    #[test]
    fn hashes_and_cache_keys_batch_match_per_item_results() {
        let pages: Vec<Vec<u8>> = vec![vec![0u8; 7], b"second".to_vec(), vec![0x7Fu8; 512]];
        assert_eq!(
            page_hashes_batch(pages.clone()),
            pages
                .iter()
                .map(|page| page_bytes_hash(page.clone()))
                .collect::<Vec<_>>()
        );

        let requests: Vec<CacheKeyRequest> = pages
            .iter()
            .enumerate()
            .map(|(i, _)| CacheKeyRequest {
                page_hash: crate::hash::hash_page_bytes(&pages[i]),
                target_lang: "JA".to_string(),
                model_id: String::new(),
                prompt_version: -1,
            })
            .collect();
        assert_eq!(
            cache_keys_batch(requests.clone()),
            requests
                .iter()
                .map(|request| translation_cache_key(
                    request.page_hash.clone(),
                    request.target_lang.clone(),
                    request.model_id.clone(),
                    request.prompt_version,
                ))
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn layout_bubbles_batch_matches_per_item_results_and_keeps_order() {
        let bubble = |id: &str, left: f32| BubbleInput {
            id: id.to_string(),
            rect: RectF {
                left,
                top: 0.05,
                right: left + 0.35,
                bottom: 0.30,
            },
            text: format!("{id} bubble text with wrapping pressure"),
            font_scale: 1.0,
        };
        let requests = vec![
            PageLayoutRequest {
                page_index: 4,
                bubbles: vec![bubble("a", 0.05)],
                viewport_width_dp: 0,
                viewport_height_dp: -100,
            },
            PageLayoutRequest {
                page_index: 9,
                bubbles: Vec::new(),
                viewport_width_dp: 720,
                viewport_height_dp: 1280,
            },
            PageLayoutRequest {
                page_index: -1,
                bubbles: vec![bubble("c", 0.1), bubble("d", 0.15)],
                viewport_width_dp: 10_000,
                viewport_height_dp: 10_000,
            },
        ];

        let batched = layout_bubbles_batch(requests.clone());
        assert_eq!(batched.len(), requests.len());
        for (request, row) in requests.iter().zip(batched.iter()) {
            assert_eq!(row.page_index, request.page_index);
            assert_eq!(
                row.bubbles,
                layout_bubbles(
                    request.bubbles.clone(),
                    request.viewport_width_dp,
                    request.viewport_height_dp,
                )
            );
        }
    }

    #[test]
    fn detect_bubbles_batch_matches_per_item_results() {
        let png = bubble_page_png();
        assert!(
            !detect_bubble_candidates(png.clone(), 16, true).is_empty(),
            "synthetic page must yield at least one candidate, otherwise the equality below is vacuous"
        );

        let requests = vec![
            PageDetectRequest {
                page_index: 0,
                bytes: png.clone(),
                max_regions: 16,
                rtl_reading_order: true,
            },
            PageDetectRequest {
                page_index: 1,
                bytes: vec![0, 1, 2, 3],
                max_regions: 24,
                rtl_reading_order: false,
            },
            PageDetectRequest {
                page_index: 2,
                bytes: png.clone(),
                max_regions: 500,
                rtl_reading_order: false,
            },
        ];

        let batched = detect_bubbles_batch(requests.clone());
        assert_eq!(batched.len(), requests.len());
        for (request, row) in requests.iter().zip(batched.iter()) {
            assert_eq!(row.page_index, request.page_index);
            assert_eq!(
                row.rects,
                detect_bubble_candidates(request.bytes.clone(), request.max_regions, request.rtl_reading_order)
            );
        }
        assert!(!batched[0].rects.is_empty());
        assert!(batched[1].rects.is_empty(), "garbage input stays an empty list");
    }

    #[test]
    fn queue_next_jobs_batch_pops_exactly_like_repeated_single_pops() {
        let _guard = queue_test_guard();
        let batched_chapter = 910_001;
        let single_chapter = 910_002;
        let jobs = |chapter_id: i64, priority: i32| {
            vec![
                spec(chapter_id, &format!("{chapter_id}-p0"), 0, priority),
                spec(chapter_id, &format!("{chapter_id}-p1"), 1, priority),
                spec(chapter_id, &format!("{chapter_id}-p2"), 2, priority),
            ]
        };
        // The twin chapter is strictly lower priority, so the two hand-out
        // sequences can be compared on the one global queue.
        assert_eq!(queue_enqueue_chapter(batched_chapter, jobs(batched_chapter, 100)), 3);
        assert_eq!(queue_enqueue_chapter(single_chapter, jobs(single_chapter, 10)), 3);

        let batched = queue_next_jobs(3);
        let singles: Vec<TranslationJobSpec> = (0..3).filter_map(|_| queue_next_job()).collect();
        assert_eq!(page_indices(&batched), vec![0, 1, 2]);
        assert_eq!(page_indices(&singles), vec![0, 1, 2]);
        assert_eq!(page_indices(&batched), page_indices(&singles));
        assert!(batched.iter().all(|job| job.chapter_id == batched_chapter));
        assert!(singles.iter().all(|job| job.chapter_id == single_chapter));

        // Draining more than the queue holds returns only what existed.
        assert!(queue_next_jobs(8).is_empty());
        for job in batched.iter().chain(singles.iter()) {
            queue_mark_done(job.chapter_id, job.job_id.clone(), true);
        }
        queue_cancel_chapter(batched_chapter);
        queue_cancel_chapter(single_chapter);
    }

    #[test]
    fn queue_mark_done_batch_matches_per_item_results_and_reports_each_chapter() {
        let _guard = queue_test_guard();
        let first = 920_001;
        let second = 920_002;
        for chapter_id in [first, second] {
            assert_eq!(
                queue_enqueue_chapter(
                    chapter_id,
                    vec![
                        spec(chapter_id, &format!("{chapter_id}-a"), 0, 100),
                        spec(chapter_id, &format!("{chapter_id}-b"), 1, 90),
                        spec(chapter_id, &format!("{chapter_id}-c"), 2, 80),
                        spec(chapter_id, &format!("{chapter_id}-d"), 3, 70),
                    ],
                ),
                4
            );
            while queue_progress(chapter_id).in_flight < 4 {
                assert!(queue_next_job().is_some());
            }
        }

        let entries = vec![
            done(first, &format!("{first}-a"), true),
            done(first, &format!("{first}-b"), false),
            // Duplicate chapter: must not produce a second snapshot row.
            done(first, &format!("{first}-c"), true),
            // Stale completion: ignored by the queue, snapshot still returned.
            done(first, "not-in-flight", true),
            done(second, &format!("{second}-a"), false),
        ];
        let snapshots = queue_mark_done_batch(entries.clone());
        assert_eq!(snapshots.iter().map(|s| s.chapter_id).collect::<Vec<_>>(), vec![first, second]);

        let expected: Vec<TranslationProgress> = entries
            .iter()
            .fold(Vec::<i64>::new(), |mut touched, entry| {
                if !touched.contains(&entry.chapter_id) {
                    touched.push(entry.chapter_id);
                }
                touched
            })
            .into_iter()
            .map(queue_progress)
            .collect();
        assert_eq!(snapshots, expected);
        // Every row is the live snapshot of its own chapter, in first-appearance
        // order (`first` twice in `entries`, so exactly two rows).
        for snapshot in snapshots.iter() {
            assert_eq!(queue_progress(snapshot.chapter_id), *snapshot);
        }
        assert_eq!(queue_progress_batch(vec![first, second]), snapshots);
        let first_progress = queue_progress(first);
        assert_eq!(
            (first_progress.total, first_progress.completed, first_progress.failed, first_progress.pending, first_progress.in_flight),
            (4, 2, 1, 0, 1)
        );
        assert_eq!(
            queue_progress_batch(vec![first, second]),
            vec![first_progress, queue_progress(second)]
        );

        queue_cancel_chapter(first);
        queue_cancel_chapter(second);
    }

    /// The worker loop in `ChapterTranslationManager` issues
    /// `next_job` -> process -> `mark_done` -> `progress`, so the fused tick has
    /// to be observationally identical at every point the loop reads: the
    /// snapshot it returns is the one the loop would have read *before* its next
    /// hand-out (handing a job out moves it `pending` -> `in_flight`).
    #[test]
    fn queue_tick_snapshots_progress_before_the_next_handout() {
        let _guard = queue_test_guard();
        let chapter_id = 930_001;
        let jobs = (0..4)
            .map(|page| spec(chapter_id, &format!("{chapter_id}-p{page}"), page, 100))
            .collect::<Vec<_>>();
        assert_eq!(queue_enqueue_chapter(chapter_id, jobs), 4);

        let first_round = queue_tick(2, Vec::new(), vec![chapter_id]);
        assert_eq!(page_indices(&first_round.jobs), vec![0, 1]);
        assert_eq!(
            (
                first_round.progress[0].completed,
                first_round.progress[0].pending,
                first_round.progress[0].in_flight
            ),
            (0, 4, 0),
            "the snapshot is taken before the two jobs are handed out"
        );

        let second_round = queue_tick(
            2,
            vec![
                done(chapter_id, &format!("{chapter_id}-p0"), true),
                done(chapter_id, &format!("{chapter_id}-p1"), false),
            ],
            vec![chapter_id],
        );
        assert_eq!(page_indices(&second_round.jobs), vec![2, 3]);
        let snapshot = second_round.progress[0].clone();
        assert_eq!(
            (snapshot.total, snapshot.completed, snapshot.failed, snapshot.pending, snapshot.in_flight),
            (4, 1, 1, 2, 0),
            "done is applied first, the snapshot still counts pages 2..3 as pending"
        );

        // A tick can also report progress for chapters it did not touch.
        let idle_chapter = 930_002;
        let third_round = queue_tick(
            1,
            vec![done(chapter_id, &format!("{chapter_id}-p2"), true)],
            vec![idle_chapter, chapter_id],
        );
        assert!(third_round.jobs.is_empty(), "queue is drained: p3 is still in flight");
        assert_eq!(
            third_round.progress.iter().map(|s| s.chapter_id).collect::<Vec<_>>(),
            vec![idle_chapter, chapter_id]
        );
        assert_eq!(third_round.progress[0], queue_progress(idle_chapter));
        assert_eq!(
            (
                third_round.progress[1].completed,
                third_round.progress[1].pending,
                third_round.progress[1].in_flight
            ),
            (2, 0, 1),
            "p3 stays in flight, and nothing is pending"
        );

        queue_mark_done(chapter_id, format!("{chapter_id}-p3"), true);
        queue_cancel_chapter(chapter_id);
    }

    proptest::proptest! {
        /// Random page lists: the fused hash+key batch must equal the singular
        /// exports applied one page at a time.
        #[test]
        fn batch_page_keys_equal_per_item_results(
            pages in proptest::collection::vec(proptest::collection::vec(0u8..=255, 0..96), 0..8),
            lang in ".{0,12}",
            model in ".{0,12}",
            version in i32::MIN..=i32::MAX,
        ) {
            use proptest::prop_assert_eq;

            let requests: Vec<PageKeyRequest> = pages.iter().enumerate().map(|(i, bytes)| PageKeyRequest {
                page_index: i as i32,
                bytes: bytes.clone(),
                target_lang: lang.clone(),
                model_id: model.clone(),
                prompt_version: version,
            }).collect();
            let batched = prepare_page_keys_batch(requests.clone());
            let per_item: Vec<PageKeyResult> = requests.iter().map(|request| {
                let page_hash = page_bytes_hash(request.bytes.clone());
                PageKeyResult {
                    page_index: request.page_index,
                    cache_key: translation_cache_key(page_hash.clone(), request.target_lang.clone(),
                        request.model_id.clone(), request.prompt_version),
                    page_hash,
                }
            }).collect();
            prop_assert_eq!(batched, per_item);

            prop_assert_eq!(page_hashes_batch(pages.clone()),
                pages.iter().cloned().map(page_bytes_hash).collect::<Vec<_>>());
        }

        /// Random bubble lists + viewports: batch layout == per-page layout.
        #[test]
        fn batch_layout_equal_per_item_results(
            texts in proptest::collection::vec(".{0,80}", 1..4),
            width in i32::MIN..=i32::MAX,
            height in i32::MIN..=i32::MAX,
            scale in 0.0f32..3.0,
        ) {
            use proptest::prop_assert_eq;
            let bubbles: Vec<BubbleInput> = texts.iter().enumerate().map(|(i, text)| BubbleInput {
                id: format!("b{i}"),
                rect: RectF { left: 0.02, top: 0.03, right: 0.6, bottom: 0.4 },
                text: text.clone(),
                font_scale: scale,
            }).collect();
            let request = PageLayoutRequest {
                page_index: 0,
                bubbles: bubbles.clone(),
                viewport_width_dp: width,
                viewport_height_dp: height,
            };
            let batched = layout_bubbles_batch(vec![request]);
            prop_assert_eq!(batched.len(), 1);
            prop_assert_eq!(batched[0].bubbles.clone(), layout_bubbles(bubbles, width, height));
        }

        /// Random queue work: batched hand-outs/completions == repeated singles.
        ///
        /// The queue is a process-global singleton, so the two legs cannot be
        /// observed side by side on two live chapters: the second `next_job`
        /// would pop the *twin* chapter's job, not the one the first leg took.
        /// Each leg therefore runs on a freshly drained queue with identical
        /// input, and the two result vectors are what gets compared.
        #[test]
        fn batch_queue_equal_per_item_results(
            count in 1usize..6,
            limit in 0i32..8,
            success_bits in proptest::collection::vec(proptest::bool::ANY, 6),
        ) {
            use proptest::prop_assert_eq;
            let _guard = queue_test_guard();
            let chapter_id = 940_001;
            let limit = limit.min(count as i32);
            let specs = (0..count).map(|page|
                spec(chapter_id, &format!("{chapter_id}-p{page}"), page as i32, 100))
                .collect::<Vec<_>>();
            let outcomes = |jobs: &[TranslationJobSpec]| -> Vec<JobOutcome> {
                jobs.iter().enumerate().map(|(i, job)|
                    done(job.chapter_id, &job.job_id, success_bits[i % 6])).collect()
            };
            let drain = || {
                TranslationQueue::global().clear_all();
                assert_eq!(queue_enqueue_chapter(chapter_id, specs.clone()), count as i32);
            };

            // Leg A — one crossing for the hand-out and one for the completion report.
            drain();
            let batched = queue_next_jobs(limit);
            let snapshots = queue_mark_done_batch(outcomes(&batched));
            let batched_progress = queue_progress(chapter_id);
            queue_cancel_chapter(chapter_id);

            // Leg B — the same work applied one call at a time.
            drain();
            let singles: Vec<TranslationJobSpec> = (0..limit).filter_map(|_| queue_next_job()).collect();
            for entry in outcomes(&singles) {
                queue_mark_done(entry.chapter_id, entry.job_id, entry.success);
            }
            let singles_progress = queue_progress(chapter_id);
            queue_cancel_chapter(chapter_id);

            prop_assert_eq!(page_indices(&batched), page_indices(&singles));
            prop_assert_eq!(
                snapshots.iter().map(|s| s.chapter_id).collect::<Vec<_>>(),
                if limit == 0 { Vec::new() } else { vec![chapter_id] },
                "one snapshot per touched chapter"
            );
            prop_assert_eq!(
                (batched_progress.total, batched_progress.completed, batched_progress.failed,
                    batched_progress.pending, batched_progress.in_flight),
                (singles_progress.total, singles_progress.completed, singles_progress.failed,
                    singles_progress.pending, singles_progress.in_flight),
            );
            prop_assert_eq!(
                snapshots.first().map(|s| s.completed + s.failed),
                if limit == 0 { None } else { Some(batched_progress.completed + batched_progress.failed) },
                "the fused completion report already counts every submitted outcome"
            );
        }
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

// KMK -->
/// One packed backup from the batch codec: gzip bytes plus payload digest.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BackupPackResult {
    pub ok: bool,
    pub code: i32,
    pub gzip: Vec<u8>,
    pub digest_hex: String,
}

/// One unpacked backup from the batch codec: raw payload plus its digest.
#[derive(Debug, Clone, uniffi::Record)]
pub struct BackupUnpackResult {
    pub ok: bool,
    pub code: i32,
    pub raw: Vec<u8>,
    pub digest_hex: String,
}

/// Packs every payload (gzip + BLAKE3 digest) in a single bridge crossing.
#[uniffi::export]
pub fn ffi_backup_pack_batch(payloads: Vec<Vec<u8>>) -> Vec<BackupPackResult> {
    crate::backup::backup_pack_batch(&payloads)
        .into_iter()
        .map(|result| match result {
            Ok(pack) => BackupPackResult {
                ok: true,
                code: 0,
                gzip: pack.gzip,
                digest_hex: pack.digest_hex,
            },
            Err(e) => BackupPackResult {
                ok: false,
                code: e.code(),
                gzip: Vec::new(),
                digest_hex: String::new(),
            },
        })
        .collect()
}

// KMK --> sync sector batch exports
use crate::download_plan::{EnqueueInput, QueueCandidate, QueuedEntry};
use crate::sync_batch::{
    anilist_update_vars_batch, chapter_diff_batch, chapter_merge_batch, mal_update_form_batch,
    plan_enqueue_batch, plan_enqueue_library, ChapterPair, LibraryEnqueueInput,
    LibraryEnqueueManga,
};
use crate::sync_diff::{ChapterKey, MergeSide};
use crate::tracker_payload::{AnilistUpdateVars, FuzzyDate, MalUpdateFields};
use crate::tracker_batch::{
    anilist_status_from_api_batch, mal_status_from_api_batch, parse_tracker_status_batch,
};

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncQueueCandidate {
    pub chapter_id: i64,
    pub source_order: i64,
    pub downloaded: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncQueuedEntry {
    pub chapter_id: i64,
    pub source_id: i64,
    pub unmetered: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncEnqueueInput {
    pub candidates: Vec<SyncQueueCandidate>,
    pub queued: Vec<SyncQueuedEntry>,
    pub new_source_id: i64,
    pub new_source_unmetered: bool,
    pub warn_queued_threshold: i64,
    pub warn_per_source_threshold: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncEnqueuePlan {
    pub ids: Vec<i64>,
    pub queued_non_unmetered: i64,
    pub max_per_source: i64,
    pub warn_queued: bool,
    pub warn_per_source: bool,
}

/// Download plan for the whole library in one crossing: one input per manga.
#[uniffi::export]
pub fn sync_plan_enqueue_batch(inputs: Vec<SyncEnqueueInput>) -> Vec<SyncEnqueuePlan> {
    let inputs: Vec<EnqueueInput> = inputs
        .into_iter()
        .map(|input| EnqueueInput {
            candidates: input
                .candidates
                .into_iter()
                .map(|c| QueueCandidate::new(c.chapter_id, c.source_order, c.downloaded))
                .collect(),
            queued: input
                .queued
                .into_iter()
                .map(|e| QueuedEntry::new(e.chapter_id, e.source_id, e.unmetered))
                .collect(),
            new_source_id: input.new_source_id,
            new_source_unmetered: input.new_source_unmetered,
            warn_queued_threshold: input.warn_queued_threshold,
            warn_per_source_threshold: input.warn_per_source_threshold,
        })
        .collect();
    plan_enqueue_batch(&inputs)
        .into_iter()
        .map(|plan| SyncEnqueuePlan {
            ids: plan.ids,
            queued_non_unmetered: plan.queued_non_unmetered,
            max_per_source: plan.max_per_source,
            warn_queued: plan.warn_queued,
            warn_per_source: plan.warn_per_source,
        })
        .collect()
}

/// Unpacks every blob (gzip or raw protobuf) in a single bridge crossing,
/// returning each payload with its digest for integrity verification.
#[uniffi::export]
pub fn ffi_backup_unpack_batch(blobs: Vec<Vec<u8>>) -> Vec<BackupUnpackResult> {
    crate::backup::backup_unpack_batch(&blobs)
        .into_iter()
        .map(|result| match result {
            Ok(unpack) => BackupUnpackResult {
                ok: true,
                code: 0,
                raw: unpack.raw,
                digest_hex: unpack.digest_hex,
            },
            Err(e) => BackupUnpackResult {
                ok: false,
                code: e.code(),
                raw: Vec::new(),
                digest_hex: String::new(),
            },
        })
        .collect()
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncChapterKey {
    pub url: String,
    pub version: i64,
    pub source_order: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncChapterPair {
    pub local: Vec<SyncChapterKey>,
    pub remote: Vec<SyncChapterKey>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncMergedRef {
    pub url: String,
    /// True when the local entry won, false for remote.
    pub local_won: bool,
    pub source_order: Option<i64>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncChapterOutcome {
    pub differ: bool,
    pub added: Vec<SyncChapterKey>,
    pub removed: Vec<String>,
    pub updated: Vec<SyncChapterKey>,
    pub merged: Vec<SyncMergedRef>,
}

fn sync_key(key: ChapterKey) -> SyncChapterKey {
    SyncChapterKey {
        url: key.url,
        version: key.version,
        source_order: key.source_order,
    }
}

/// Chapter diff/merge for the whole library in one crossing: one pair per manga.
#[uniffi::export]
pub fn sync_chapter_diff_batch(pairs: Vec<SyncChapterPair>) -> Vec<SyncChapterOutcome> {
    let pairs: Vec<ChapterPair> = pairs
        .into_iter()
        .map(|pair| ChapterPair {
            local: pair
                .local
                .into_iter()
                .map(|k| ChapterKey::new(k.url, k.version, k.source_order))
                .collect(),
            remote: pair
                .remote
                .into_iter()
                .map(|k| ChapterKey::new(k.url, k.version, k.source_order))
                .collect(),
        })
        .collect();
    chapter_diff_batch(&pairs)
        .into_iter()
        .map(|outcome| SyncChapterOutcome {
            differ: outcome.differ,
            added: outcome.patch.added.into_iter().map(sync_key).collect(),
            removed: outcome.patch.removed,
            updated: outcome.patch.updated.into_iter().map(sync_key).collect(),
            merged: outcome
                .merged
                .into_iter()
                .map(|merged| SyncMergedRef {
                    url: merged.url,
                    local_won: merged.side == MergeSide::Local,
                    source_order: merged.source_order,
                })
                .collect(),
        })
        .collect()
}

/// BLAKE3 digest of every payload in a single bridge crossing.
#[uniffi::export]
pub fn ffi_backup_digest_batch(payloads: Vec<Vec<u8>>) -> Vec<String> {
    crate::backup::backup_digest_batch(&payloads)
}

/// One luma image for the batch perceptual hash.
#[derive(Debug, Clone, uniffi::Record)]
pub struct LumaImageInput {
    pub luma: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// dHash of every image in a single bridge crossing; null per bad image.
#[uniffi::export]
pub fn ffi_dhash_luma_batch(images: Vec<LumaImageInput>) -> Vec<Option<u64>> {
    let images: Vec<crate::phash::LumaImage> = images
        .into_iter()
        .map(|image| crate::phash::LumaImage {
            luma: image.luma,
            width: image.width,
            height: image.height,
        })
        .collect();
    crate::phash::dhash_luma_batch(&images)
}

/// Hash-then-group duplicate scan over a whole cover list in one crossing.
/// Group indices refer to positions in `images`.
#[uniffi::export]
pub fn ffi_duplicate_groups_from_luma_batch(
    images: Vec<LumaImageInput>,
    max_distance: u32,
) -> Vec<Vec<u32>> {
    let images: Vec<crate::phash::LumaImage> = images
        .into_iter()
        .map(|image| crate::phash::LumaImage {
            luma: image.luma,
            width: image.width,
            height: image.height,
        })
        .collect();
    crate::phash::duplicate_groups_from_luma_batch(&images, max_distance)
        .into_iter()
        .map(|group| group.into_iter().map(|i| i as u32).collect())
        .collect()
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncAnilistUpdate {
    pub list_id: i64,
    pub progress: i64,
    pub status: String,
    pub score: i64,
    pub private: bool,
}

/// AniList update variables JSON for every track in one crossing.
/// Empty string marks a per-track failure (caller falls back to Kotlin).
#[uniffi::export]
pub fn sync_anilist_update_vars_batch(tracks: Vec<SyncAnilistUpdate>) -> Vec<String> {
    let tracks: Vec<AnilistUpdateVars> = tracks
        .into_iter()
        .map(|track| AnilistUpdateVars {
            list_id: track.list_id,
            progress: track.progress,
            status: track.status,
            score: track.score,
            private: track.private,
            started_at: FuzzyDate::default(),
            completed_at: FuzzyDate::default(),
        })
        .collect();
    anilist_update_vars_batch(&tracks)
        .into_iter()
        .map(|vars| vars.unwrap_or_default())
        .collect()
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncMalUpdate {
    pub status: String,
    pub is_rereading: bool,
    pub score: f64,
    pub last_chapter_read: f64,
    pub start_date: Option<String>,
    pub finish_date: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncFormPair {
    pub name: String,
    pub value: String,
}

/// MyAnimeList form pairs for every track in one crossing.
#[uniffi::export]
pub fn sync_mal_update_form_batch(tracks: Vec<SyncMalUpdate>) -> Vec<Vec<SyncFormPair>> {
    let tracks: Vec<MalUpdateFields> = tracks
        .into_iter()
        .map(|track| MalUpdateFields {
            status: track.status,
            is_rereading: track.is_rereading,
            score: track.score,
            last_chapter_read: track.last_chapter_read,
            start_date: track.start_date,
            finish_date: track.finish_date,
        })
        .collect();
    mal_update_form_batch(&tracks)
        .into_iter()
        .map(|pairs| {
            pairs
                .into_iter()
                .map(|(name, value)| SyncFormPair { name, value })
                .collect()
        })
        .collect()
}
#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncLibraryManga {
    pub candidates: Vec<SyncQueueCandidate>,
    pub new_source_id: i64,
    pub new_source_unmetered: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct SyncLibraryEnqueueInput {
    pub queued: Vec<SyncQueuedEntry>,
    pub warn_queued_threshold: i64,
    pub warn_per_source_threshold: i64,
    pub manga: Vec<SyncLibraryManga>,
}

/// Whole-library download plan; the queue snapshot crosses the bridge once.
#[uniffi::export]
pub fn sync_plan_enqueue_library(input: SyncLibraryEnqueueInput) -> Vec<SyncEnqueuePlan> {
    let input = LibraryEnqueueInput {
        queued: input
            .queued
            .into_iter()
            .map(|e| QueuedEntry::new(e.chapter_id, e.source_id, e.unmetered))
            .collect(),
        warn_queued_threshold: input.warn_queued_threshold,
        warn_per_source_threshold: input.warn_per_source_threshold,
        manga: input
            .manga
            .into_iter()
            .map(|manga| LibraryEnqueueManga {
                candidates: manga
                    .candidates
                    .into_iter()
                    .map(|c| QueueCandidate::new(c.chapter_id, c.source_order, c.downloaded))
                    .collect(),
                new_source_id: manga.new_source_id,
                new_source_unmetered: manga.new_source_unmetered,
            })
            .collect(),
    };
    plan_enqueue_library(&input)
        .into_iter()
        .map(|plan| SyncEnqueuePlan {
            ids: plan.ids,
            queued_non_unmetered: plan.queued_non_unmetered,
            max_per_source: plan.max_per_source,
            warn_queued: plan.warn_queued,
            warn_per_source: plan.warn_per_source,
        })
        .collect()
}

/// Merge-only whole-library batch (no diff/patch output).
#[uniffi::export]
pub fn sync_chapter_merge_batch(pairs: Vec<SyncChapterPair>) -> Vec<Vec<SyncMergedRef>> {
    let pairs: Vec<ChapterPair> = pairs
        .into_iter()
        .map(|pair| ChapterPair {
            local: pair
                .local
                .into_iter()
                .map(|k| ChapterKey::new(k.url, k.version, k.source_order))
                .collect(),
            remote: pair
                .remote
                .into_iter()
                .map(|k| ChapterKey::new(k.url, k.version, k.source_order))
                .collect(),
        })
        .collect();
    chapter_merge_batch(&pairs)
        .into_iter()
        .map(|merged| {
            merged
                .into_iter()
                .map(|merged| SyncMergedRef {
                    url: merged.url,
                    local_won: merged.side == MergeSide::Local,
                    source_order: merged.source_order,
                })
                .collect()
        })
        .collect()
}
// KMK <--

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

// KMK --> archive + image cache batch exports
/// Result of listing non-directory entries for one CBZ archive inside a batch call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveEntriesOutcome {
    pub ok: bool,
    pub entries: Vec<String>,
}

/// Result of inspecting (entries + optional CRC check) one CBZ archive inside a batch call.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveInspectOutcome {
    pub valid: bool,
    pub entries: Vec<String>,
}

/// Single extracted non-directory page entry from a CBZ archive.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchivePageEntry {
    pub name: String,
    pub bytes: Vec<u8>,
}

/// One eviction query inside `eviction_counts_batch`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveEvictionRequest {
    pub sizes: Vec<u64>,
    pub budget: u64,
}

/// Metadata for a cached file used by `plan_cache_eviction`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveCacheEntryMeta {
    pub key: String,
    pub size_bytes: u64,
    pub last_modified_ms: i64,
}

/// Result of planning LRU eviction for a whole cache directory.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ArchiveCacheEvictionPlan {
    pub evict_keys: Vec<String>,
    pub evicted_bytes: u64,
    pub remaining_bytes: u64,
}

/// List non-directory entries for a batch of in-memory CBZ archives in one FFI call.
#[uniffi::export]
pub fn cbz_entries_batch(archives: Vec<Vec<u8>>) -> Vec<ArchiveEntriesOutcome> {
    crate::cbz::cbz_entries_batch(&archives)
        .into_iter()
        .map(|o| ArchiveEntriesOutcome {
            ok: o.ok,
            entries: o.entries,
        })
        .collect()
}

/// Validate a batch of in-memory CBZ archives (CRC + safety limits) in one FFI call.
#[uniffi::export]
pub fn cbz_valid_batch(archives: Vec<Vec<u8>>) -> Vec<bool> {
    crate::cbz::cbz_valid_batch(&archives)
}

/// Inspect a batch of in-memory CBZ archives (entries + optional CRC) in one FFI call.
#[uniffi::export]
pub fn cbz_inspect_batch(archives: Vec<Vec<u8>>, verify_crc: bool) -> Vec<ArchiveInspectOutcome> {
    crate::cbz::cbz_inspect_batch(&archives, verify_crc)
        .into_iter()
        .map(|o| ArchiveInspectOutcome {
            valid: o.valid,
            entries: o.entries,
        })
        .collect()
}

/// Open one CBZ archive once and extract all requested entry names in one FFI call.
#[uniffi::export]
pub fn cbz_extract_pages(bytes: Vec<u8>, names: Vec<String>) -> Option<Vec<Option<Vec<u8>>>> {
    crate::cbz::cbz_extract_pages(&bytes, &names)
}

/// Open one CBZ archive once and extract every non-directory entry in one FFI call.
#[uniffi::export]
pub fn cbz_extract_all(bytes: Vec<u8>) -> Option<Vec<ArchivePageEntry>> {
    crate::cbz::cbz_extract_all(&bytes).map(|pages| {
        pages
            .into_iter()
            .map(|p| ArchivePageEntry {
                name: p.name,
                bytes: p.bytes,
            })
            .collect()
    })
}

/// Compute DiskUtil-compatible lowercase MD5 hex cache keys for a whole list in one FFI call.
#[uniffi::export]
pub fn image_cache_keys_batch(keys: Vec<String>) -> Vec<String> {
    crate::image_cache::image_cache_keys_batch(&keys)
}

/// Compute oldest-first eviction counts for a batch of cache snapshots in one FFI call.
#[uniffi::export]
pub fn eviction_counts_batch(requests: Vec<ArchiveEvictionRequest>) -> Vec<u64> {
    let internal: Vec<crate::image_cache::EvictionBatchRequest> = requests
        .into_iter()
        .map(|r| crate::image_cache::EvictionBatchRequest {
            sizes: r.sizes,
            budget: r.budget,
        })
        .collect();
    crate::image_cache::eviction_counts_batch(&internal)
}

/// Sort a whole list of cache entries oldest-first and return the exact eviction plan.
#[uniffi::export]
pub fn plan_cache_eviction(
    entries: Vec<ArchiveCacheEntryMeta>,
    budget: u64,
) -> ArchiveCacheEvictionPlan {
    let internal: Vec<crate::image_cache::CacheEntryMeta> = entries
        .into_iter()
        .map(|e| crate::image_cache::CacheEntryMeta {
            key: e.key,
            size_bytes: e.size_bytes,
            last_modified_ms: e.last_modified_ms,
        })
        .collect();
    let plan = crate::image_cache::plan_cache_eviction(&internal, budget);
    ArchiveCacheEvictionPlan {
        evict_keys: plan.evict_keys,
        evicted_bytes: plan.evicted_bytes,
        remaining_bytes: plan.remaining_bytes,
    }
}

/// Stream `names[i]` of the zip mapped at `address` to the file `dests[i]` in one FFI call and
/// return how many leading pairs were written and CRC-checked (the caller copies the rest).
///
/// `address`/`len` must describe a readable mapping (for example `Os.mmap` of the archive, as
/// `ArchiveReader` already hands libarchive) that stays mapped until this call returns. Nothing
/// crosses the bridge but names and paths, so the archive bytes are never marshalled.
#[uniffi::export]
pub fn cbz_extract_mapped_to_files(
    address: u64,
    len: u64,
    names: Vec<String>,
    dests: Vec<String>,
) -> u32 {
    let Ok(len) = usize::try_from(len) else {
        return 0;
    };
    // `open` rejects anything above 64 MiB, so a larger region is never read.
    if address == 0 || len == 0 || len > 64 << 20 {
        return 0;
    }
    // SAFETY: the caller guarantees `address..address + len` is a live readable mapping for
    // the duration of this call; it is non-null and below `isize::MAX` per the checks above.
    let bytes = unsafe { std::slice::from_raw_parts(address as usize as *const u8, len) };
    u32::try_from(crate::cbz::cbz_extract_to_files(bytes, &names, &dests)).unwrap_or(0)
}

// KMK -->
/// Database sector: sanitize a whole chapter list's names in one crossing
/// (mirror of ChapterSanitizer).
#[uniffi::export]
pub fn db_sanitize_chapter_names_batch(names: Vec<String>, manga_title: String) -> Vec<String> {
    crate::db_batch::sanitize_chapter_names_batch(&names, &manga_title)
}

/// Database sector: sanitize search queries in one crossing
/// (mirror of QuerySanitizer).
#[uniffi::export]
pub fn db_sanitize_queries_batch(queries: Vec<String>, remove_prefix: String) -> Vec<String> {
    crate::db_batch::sanitize_queries_batch(&queries, &remove_prefix)
}

/// Database sector: escaped contains-match LIKE patterns (`ESCAPE '\'`).
#[uniffi::export]
pub fn db_like_contains_patterns_batch(queries: Vec<String>) -> Vec<String> {
    crate::db_batch::like_contains_patterns_batch(&queries)
}

/// Database sector: plan `IN (...)` chunks under SQLite's variable limit.
#[uniffi::export]
pub fn db_plan_in_chunks_batch(ids: Vec<i64>, chunk_size: u32) -> Vec<Vec<i64>> {
    crate::db_batch::plan_in_chunks(&ids, chunk_size)
}

/// Database sector: schema identifier validation result.
#[derive(uniffi::Record)]
pub struct DbIdentifierReport {
    pub valid: Vec<bool>,
    pub duplicate_indices: Vec<i64>,
}

/// Database sector: validate table/column identifiers in one crossing.
#[uniffi::export]
pub fn db_validate_identifiers_batch(names: Vec<String>) -> DbIdentifierReport {
    let (valid, duplicate_indices) = crate::db_batch::validate_identifiers_batch(&names);
    DbIdentifierReport { valid, duplicate_indices }
}
// KMK <--

#[cfg(test)]
mod archive_batch_tests {
    use super::*;
    use proptest::prelude::*;
    use std::io::{Cursor, Write};
    use zip::{write::SimpleFileOptions, CompressionMethod, ZipWriter};

    fn make_zip(entries: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut w = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body, deflate) in entries {
            let method = if *deflate {
                CompressionMethod::Deflated
            } else {
                CompressionMethod::Stored
            };
            w.start_file(
                *name,
                SimpleFileOptions::default().compression_method(method),
            )
            .unwrap();
            w.write_all(body).unwrap();
        }
        w.finish().unwrap().into_inner()
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(64))]

        #[test]
        fn ffi_image_cache_keys_batch_matches_single(
            keys in prop::collection::vec(any::<String>(), 0..64)
        ) {
            let batch = image_cache_keys_batch(keys.clone());
            let single: Vec<String> = keys
                .iter()
                .map(|k| crate::image_cache::image_cache_key(k))
                .collect();
            prop_assert_eq!(batch, single);
        }

        #[test]
        fn ffi_eviction_batch_and_plan_match_core(
            entries in prop::collection::vec(
                ("[a-z0-9]{1,10}", 0u64..100_000u64, -10_000i64..10_000i64),
                0..64,
            ),
            budget in 0u64..500_000u64,
        ) {
            let meta: Vec<ArchiveCacheEntryMeta> = entries
                .iter()
                .map(|(k, s, t)| ArchiveCacheEntryMeta {
                    key: k.clone(),
                    size_bytes: *s,
                    last_modified_ms: *t,
                })
                .collect();
            let sizes: Vec<u64> = entries.iter().map(|(_, s, _)| *s).collect();

            let counts = eviction_counts_batch(vec![ArchiveEvictionRequest {
                sizes: sizes.clone(),
                budget,
            }]);
            prop_assert_eq!(counts, vec![crate::image_cache::eviction_count(&sizes, budget)]);

            let plan = plan_cache_eviction(meta, budget);
            prop_assert!(plan.remaining_bytes <= budget);
        }

        #[test]
        fn ffi_cbz_batches_match_single(
            payloads in prop::collection::vec(
                (prop::collection::vec(any::<u8>(), 0..256), any::<bool>()),
                1..8,
            )
        ) {
            let names: Vec<String> = (0..payloads.len()).map(|i| format!("{i:02}.jpg")).collect();
            let refs: Vec<(&str, &[u8], bool)> = names
                .iter()
                .zip(payloads.iter())
                .map(|(n, (b, d))| (n.as_str(), b.as_slice(), *d))
                .collect();
            let zip_bytes = make_zip(&refs);
            let bad_bytes = b"not-a-zip".to_vec();

            let entries_out = cbz_entries_batch(vec![zip_bytes.clone(), bad_bytes.clone()]);
            prop_assert!(entries_out[0].ok);
            prop_assert_eq!(&entries_out[0].entries, &names);
            prop_assert!(!entries_out[1].ok);
            prop_assert!(entries_out[1].entries.is_empty());

            let valid_out = cbz_valid_batch(vec![zip_bytes.clone(), bad_bytes.clone()]);
            prop_assert_eq!(valid_out, vec![true, false]);

            let inspect_out = cbz_inspect_batch(vec![zip_bytes.clone(), bad_bytes], true);
            prop_assert!(inspect_out[0].valid);
            prop_assert_eq!(&inspect_out[0].entries, &names);
            prop_assert!(!inspect_out[1].valid);

            let extracted = cbz_extract_pages(zip_bytes.clone(), names.clone()).unwrap();
            let all = cbz_extract_all(zip_bytes.clone()).unwrap();
            prop_assert_eq!(all.len(), payloads.len());
            for (i, (body, _)) in payloads.iter().enumerate() {
                prop_assert_eq!(extracted[i].as_ref(), Some(body));
                prop_assert_eq!(&all[i].name, &names[i]);
                prop_assert_eq!(&all[i].bytes, body);
            }
        }
    }

    #[test]
    fn ffi_extract_mapped_matches_slice_version() {
        let bytes = make_zip(&[("a.jpg", b"one", false), ("b/c.jpg", &[7u8; 300], true)]);
        let dir = std::env::temp_dir().join(format!("komikku-ffi-cbz-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let names = vec![
            "a.jpg".to_owned(),
            "b/c.jpg".to_owned(),
            "missing".to_owned(),
        ];
        let dests: Vec<String> = (0..3)
            .map(|i| dir.join(i.to_string()).to_string_lossy().into_owned())
            .collect();
        let mapped = cbz_extract_mapped_to_files(
            bytes.as_ptr() as u64,
            bytes.len() as u64,
            names.clone(),
            dests.clone(),
        );
        assert_eq!(mapped, 2);
        assert_eq!(
            mapped as usize,
            crate::cbz::cbz_extract_to_files(&bytes, &names, &dests)
        );
        assert_eq!(std::fs::read(&dests[1]).unwrap(), vec![7u8; 300]);
        assert_eq!(
            cbz_extract_mapped_to_files(0, bytes.len() as u64, names.clone(), dests.clone()),
            0
        );
        assert_eq!(
            cbz_extract_mapped_to_files(bytes.as_ptr() as u64, 0, names, dests),
            0
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
// KMK <--

// KMK -->
/// Settings validation/normalization for a whole screen in one crossing.
#[uniffi::export]
pub fn ffi_settings_normalize_batch(
    inputs: Vec<crate::settings_rules::SettingInput>,
) -> Vec<crate::settings_rules::SettingOutput> {
    crate::settings_rules::settings_normalize_batch(&inputs)
}

/// Normalized chat-completions URL when endpoint settings are complete, else "".
#[uniffi::export]
pub fn ffi_endpoint_chat_url(base: String, model: String, key: String) -> String {
    crate::settings_rules::endpoint_chat_url(&base, &model, &key)
}

// KMK --> filter sector batch exports
/// Whole-library filter in one crossing; ids kept, order preserved.
#[uniffi::export]
pub fn library_filter_batch(
    items: Vec<crate::library_filter::LibraryFilterItem>,
    config: crate::library_filter::LibraryFilterConfig,
) -> Vec<i64> {
    crate::library_filter::library_filter_batch(items, config)
}

/// Whole-library text/namespace search in one crossing.
#[uniffi::export]
pub fn library_search_batch(
    items: Vec<crate::library_filter::LibraryFilterItem>,
    components: Vec<crate::library_filter::LibraryQueryComponent>,
    check_genre: bool,
    has_track_services: bool,
) -> Vec<i64> {
    crate::library_filter::library_search_batch(items, components, check_genre, has_track_services)
}

/// Whole-library sort in one crossing; ids in display order.
#[uniffi::export]
pub fn library_sort_batch(
    items: Vec<crate::library_filter::LibraryFilterItem>,
    sort_type: i64,
    ascending: bool,
    tag_list: Vec<String>,
) -> Vec<i64> {
    crate::library_filter::library_sort_batch(items, sort_type, ascending, tag_list)
}

/// Whole-library grouping in one crossing.
#[uniffi::export]
pub fn library_group_batch(
    items: Vec<crate::library_filter::LibraryFilterItem>,
    group_type: i32,
) -> Vec<crate::library_filter::LibraryGroupBucket> {
    crate::library_filter::library_group_batch(items, group_type)
}
// KMK --> dedup sector batch exports
use crate::dedup::{
    DedupChapterMatch, DedupChapterNumberGroup, DedupMangaEntry, DedupMangaGroup,
    DedupNewChapters,
};

/// Indices kept by `distinctBy { url }` for a whole source chapter list.
#[uniffi::export]
pub fn dedup_keep_indices_batch(urls: Vec<String>) -> Vec<i64> {
    crate::dedup::dedup_keep_indices(&urls)
}

/// New/removed chapter detection for a whole manga in one crossing.
#[uniffi::export]
pub fn dedup_detect_new_chapters_batch(
    source_urls: Vec<String>,
    db_urls: Vec<String>,
) -> DedupNewChapters {
    crate::dedup::detect_new_chapters(&source_urls, &db_urls)
}

/// Duplicate library manga groups (same lowercase title, different id).
#[uniffi::export]
pub fn dedup_duplicate_manga_groups_batch(
    entries: Vec<DedupMangaEntry>,
) -> Vec<DedupMangaGroup> {
    crate::dedup::duplicate_manga_groups(&entries)
}

/// Colliding recognized chapter numbers inside one manga.
#[uniffi::export]
pub fn dedup_duplicate_chapter_numbers_batch(
    numbers: Vec<f64>,
) -> Vec<DedupChapterNumberGroup> {
    crate::dedup::duplicate_chapter_number_groups(&numbers)
}

// Referenced so the record types stay part of the exported surface docs.
#[allow(dead_code)]
fn dedup_record_anchor(_: DedupChapterMatch) {}
// KMK --> download sector batch exports
use crate::download_batch::{
    plan_mass_download, MassCandidate, MassDownloadInput, MassQueuedEntry,
};

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadMassCandidate {
    pub chapter_id: i64,
    pub manga_id: i64,
    pub source_id: i64,
    pub source_order: i64,
    pub priority: i64,
    pub downloaded: bool,
    pub unmetered: bool,
    pub est_bytes: i64,
    pub est_pages: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadMassQueued {
    pub chapter_id: i64,
    pub source_id: i64,
    pub unmetered: bool,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadMassInput {
    pub candidates: Vec<DownloadMassCandidate>,
    pub queued: Vec<DownloadMassQueued>,
    pub warn_queued_threshold: i64,
    pub warn_per_source_threshold: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadCount {
    pub id: i64,
    pub count: i64,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct DownloadMassPlan {
    pub ids: Vec<i64>,
    pub per_manga: Vec<DownloadCount>,
    pub per_source: Vec<DownloadCount>,
    pub total_est_bytes: i64,
    pub total_est_pages: i64,
    pub unknown_estimates: i64,
    pub dedup_dropped: i64,
    pub downloaded_dropped: i64,
    pub queued_dropped: i64,
    pub queued_non_unmetered: i64,
    pub max_per_source: i64,
    pub warn_queued: bool,
    pub warn_per_source: bool,
}

/// Mass-download plan for every manga at once: queue order by priority,
/// global dedup, size/page estimates and warning metrics in one crossing.
#[uniffi::export]
pub fn download_plan_mass_batch(input: DownloadMassInput) -> DownloadMassPlan {
    let plan = plan_mass_download(&MassDownloadInput {
        candidates: input
            .candidates
            .into_iter()
            .map(|c| MassCandidate {
                chapter_id: c.chapter_id,
                manga_id: c.manga_id,
                source_id: c.source_id,
                source_order: c.source_order,
                priority: c.priority,
                downloaded: c.downloaded,
                unmetered: c.unmetered,
                est_bytes: c.est_bytes,
                est_pages: c.est_pages,
            })
            .collect(),
        queued: input
            .queued
            .into_iter()
            .map(|e| MassQueuedEntry {
                chapter_id: e.chapter_id,
                source_id: e.source_id,
                unmetered: e.unmetered,
            })
            .collect(),
        warn_queued_threshold: input.warn_queued_threshold,
        warn_per_source_threshold: input.warn_per_source_threshold,
    });
    let counts = |pairs: Vec<(i64, i64)>| {
        pairs
            .into_iter()
            .map(|(id, count)| DownloadCount { id, count })
            .collect()
    };
    DownloadMassPlan {
        ids: plan.ids,
        per_manga: counts(plan.per_manga),
        per_source: counts(plan.per_source),
        total_est_bytes: plan.total_est_bytes,
        total_est_pages: plan.total_est_pages,
        unknown_estimates: plan.unknown_estimates,
        dedup_dropped: plan.dedup_dropped,
        downloaded_dropped: plan.downloaded_dropped,
        queued_dropped: plan.queued_dropped,
        queued_non_unmetered: plan.queued_non_unmetered,
        max_per_source: plan.max_per_source,
        warn_queued: plan.warn_queued,
        warn_per_source: plan.warn_per_source,
    }
}
// KMK --> export/import sector exports
/// Import-preview summary of one backup payload (export_proto).
#[derive(Debug, Clone, uniffi::Record)]
pub struct BackupSummaryRecord {
    pub manga_count: u32,
    pub category_count: u32,
    pub source_count: u32,
    pub preference_count: u32,
    pub extension_store_count: u32,
    pub saved_search_count: u32,
    pub feed_count: u32,
    pub chapter_count: u32,
    pub unknown_field_count: u32,
    pub manga_titles: Vec<String>,
    pub error: String,
}

/// Summarizes every backup payload in one bridge crossing.
#[uniffi::export]
pub fn ffi_backup_summarize_batch(payloads: Vec<Vec<u8>>) -> Vec<BackupSummaryRecord> {
    crate::export_proto::summarize_backup_batch(&payloads)
        .into_iter()
        .map(|s| BackupSummaryRecord {
            manga_count: s.manga_count,
            category_count: s.category_count,
            source_count: s.source_count,
            preference_count: s.preference_count,
            extension_store_count: s.extension_store_count,
            saved_search_count: s.saved_search_count,
            feed_count: s.feed_count,
            chapter_count: s.chapter_count,
            unknown_field_count: s.unknown_field_count,
            manga_titles: s.manga_titles,
            error: s.error,
        })
        .collect()
}
// KMK --> tracker sector batch exports
#[derive(Debug, Clone, uniffi::Record)]
pub struct TrackerStatusItem {
    pub tracker_id: i64,
    pub status: i64,
}

/// Unified TrackStatus ints for every track in one crossing; -1 = Kotlin null.
#[uniffi::export]
pub fn tracker_parse_status_batch(items: Vec<TrackerStatusItem>) -> Vec<i64> {
    let pairs: Vec<(i64, i64)> = items.into_iter().map(|i| (i.tracker_id, i.status)).collect();
    parse_tracker_status_batch(&pairs)
}

/// AniList API status strings -> stored statuses; -1 = unknown.
#[uniffi::export]
pub fn tracker_anilist_status_from_api_batch(statuses: Vec<String>) -> Vec<i64> {
    anilist_status_from_api_batch(&statuses)
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct MalStatusItem {
    pub status: Option<String>,
    pub is_rereading: bool,
}

/// MAL list-item statuses -> stored statuses in one crossing.
#[uniffi::export]
pub fn tracker_mal_status_from_api_batch(items: Vec<MalStatusItem>) -> Vec<i64> {
    let pairs: Vec<(Option<String>, bool)> =
        items.into_iter().map(|i| (i.status, i.is_rereading)).collect();
    mal_status_from_api_batch(&pairs)
}

/// One page decode-plan request inside `image_decode_plans_batch`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageDecodePlanRequest {
    pub src_width: u32,
    pub src_height: u32,
    pub target_width: u32,
    pub target_height: u32,
    pub max_dimension: u32,
    pub split_wide: bool,
    pub side_padding: u32,
}

/// Planned decode for one page; rects are x/y/width/height, second rect
/// zero-sized when the page is not split.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImageDecodePlan {
    pub sample_size: u32,
    pub decoded_width: u32,
    pub decoded_height: u32,
    pub is_wide: bool,
    pub first_rect: Vec<u32>,
    pub second_rect: Vec<u32>,
    pub est_bytes: u64,
    pub valid: bool,
}

/// Plan decode sample-size/split for a whole page list in one FFI call.
#[uniffi::export]
pub fn image_decode_plans_batch(requests: Vec<ImageDecodePlanRequest>) -> Vec<ImageDecodePlan> {
    let internal: Vec<crate::image_plan::DecodePlanRequest> = requests
        .into_iter()
        .map(|r| crate::image_plan::DecodePlanRequest {
            src_width: r.src_width,
            src_height: r.src_height,
            target_width: r.target_width,
            target_height: r.target_height,
            max_dimension: r.max_dimension,
            split_wide: r.split_wide,
            side_padding: r.side_padding,
        })
        .collect();
    crate::image_plan::plan_decode_batch(&internal)
        .into_iter()
        .map(|p| ImageDecodePlan {
            sample_size: p.sample_size,
            decoded_width: p.decoded_width,
            decoded_height: p.decoded_height,
            is_wide: p.is_wide,
            first_rect: p.first_rect.to_vec(),
            second_rect: p.second_rect.to_vec(),
            est_bytes: p.est_bytes,
            valid: p.valid,
        })
        .collect()
}

/// One prefetch candidate; state 0 ready, 1 queued, 2 missing, 3 error.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ImagePrefetchCandidate {
    pub index: u32,
    pub distance: i32,
    pub state: u32,
    pub est_bytes: u64,
}

/// Order prefetch candidates for several chapters/windows in one FFI call.
/// `limits` pairs each candidate list with (max_count, budget_bytes).
#[uniffi::export]
pub fn image_prefetch_priority_batch(
    batches: Vec<Vec<ImagePrefetchCandidate>>,
    max_counts: Vec<u32>,
    budgets: Vec<u64>,
) -> Vec<Vec<u32>> {
    let internal: Vec<(Vec<crate::image_plan::PrefetchCandidate>, u32, u64)> = batches
        .into_iter()
        .enumerate()
        .map(|(i, pool)| {
            (
                pool.into_iter()
                    .map(|c| crate::image_plan::PrefetchCandidate {
                        index: c.index,
                        distance: c.distance,
                        state: c.state,
                        est_bytes: c.est_bytes,
                    })
                    .collect(),
                max_counts.get(i).copied().unwrap_or(0),
                budgets.get(i).copied().unwrap_or(0),
            )
        })
        .collect();
    crate::image_plan::plan_prefetch_priority_batch(&internal)
}
// KMK <--

// KMK -->
#[derive(uniffi::Record)]
pub struct UniFfiChapterNameRow {
    pub manga_title: String,
    pub chapter_name: String,
    pub known_number: f64,
}

#[uniffi::export]
pub fn source_parse_chapter_numbers_batch(rows: Vec<UniFfiChapterNameRow>) -> Vec<f64> {
    let rows: Vec<crate::source_batch::ChapterNameRow> = rows
        .into_iter()
        .map(|r| crate::source_batch::ChapterNameRow {
            manga_title: r.manga_title,
            chapter_name: r.chapter_name,
            known_number: r.known_number,
        })
        .collect();
    crate::source_batch::parse_chapter_numbers_batch(&rows)
}

#[uniffi::export]
pub fn source_natural_sort_keys_batch(names: Vec<String>) -> Vec<String> {
    crate::source_batch::natural_sort_keys_batch(&names)
}

#[uniffi::export]
pub fn source_validate_urls_batch(urls: Vec<String>) -> Vec<String> {
    crate::source_batch::validate_urls_batch(&urls)
}

#[uniffi::export]
pub fn source_format_sizes_batch(bytes: Vec<i64>) -> Vec<String> {
    crate::source_batch::format_sizes_batch(&bytes)
}
// KMK <--


// KMK Wave 4: ComicInfo.xml & EPUB native exports -->
#[uniffi::export]
pub fn comicinfo_parse_xml(xml: String) -> crate::comicinfo::ComicInfoData {
    crate::comicinfo::parse_comicinfo_xml(&xml)
}

#[uniffi::export]
pub fn comicinfo_parse_batch(xmls: Vec<String>) -> Vec<crate::comicinfo::ComicInfoData> {
    crate::comicinfo::parse_comicinfo_batch(&xmls)
}

#[uniffi::export]
pub fn comicinfo_parse_patches_batch(
    xmls: Vec<String>,
) -> Vec<crate::comicinfo::ComicInfoMangaPatch> {
    crate::comicinfo::parse_comicinfo_patches_batch(&xmls)
}

#[uniffi::export]
pub fn comicinfo_serialize_xml(info: crate::comicinfo::ComicInfoData) -> String {
    crate::comicinfo::serialize_comicinfo_xml(&info)
}

#[uniffi::export]
pub fn epub_parse_bytes(epub_bytes: Vec<u8>) -> Option<crate::epub::EpubMetadata> {
    crate::epub::parse_epub_bytes(&epub_bytes).ok()
}
// KMK Wave 4 <--

// KMK full100-wasm -->
/// Run one JSON request against a WASM source module (`komikku-wasm-source/1`).
/// Returns JSON; `{"error":...}` on any failure so callers fall back to the
/// APK extension of the same source.
#[cfg(feature = "wasm-host")]
#[uniffi::export]
pub fn ffi_wasm_source_call(module_bytes: Vec<u8>, request_json: String) -> String {
    crate::wasm_source::wasm_source_call(&module_bytes, &request_json)
}

/// Manifest JSON of a WASM source module, or `{"error":...}`.
#[cfg(feature = "wasm-host")]
#[uniffi::export]
pub fn ffi_wasm_source_manifest(module_bytes: Vec<u8>) -> String {
    crate::wasm_source::wasm_source_manifest(&module_bytes)
}
// KMK full100-wasm <--
// KMK --> webview sector: Rust HTTP client + cookie jar + JS engine
#[derive(Debug, Clone, uniffi::Record)]
pub struct WebFetchRecord {
    pub status: i32,
    pub final_url: String,
    pub body: Vec<u8>,
    pub set_cookies: Vec<String>,
    pub cookies_json: String,
    /// 0 none, 1 Cloudflare browser, 2 interactive login, 3 bot wall.
    pub challenge: i32,
    pub error: String,
}

/// Fetch a source page in Rust (ureq/rustls + cookie jar). Challenge != 0
/// means Kotlin should fall back to WebView (interactive login / real
/// browser challenge only).
#[uniffi::export]
pub fn web_fetch(url: String, user_agent: String, cookies_json: String) -> WebFetchRecord {
    let result = crate::web_client::web_fetch(
        &url,
        &user_agent,
        &std::collections::BTreeMap::new(),
        &cookies_json,
    );
    WebFetchRecord {
        status: result.status as i32,
        final_url: result.final_url,
        body: result.body,
        set_cookies: result.set_cookies,
        cookies_json: result.cookies_json,
        challenge: result.challenge.code(),
        error: result.error,
    }
}

/// Evaluate a light JS decoder/token script in the embedded Boa engine.
/// Empty string on error; callers fall back to their Kotlin path.
#[uniffi::export]
pub fn web_eval_js(script: String) -> String {
    crate::web_client::eval_js(&script).unwrap_or_default()
}

/// Classify a response without fetching: 0 none, 1 Cloudflare browser,
/// 2 interactive login, 3 bot wall.
#[uniffi::export]
pub fn web_classify_challenge(status: i32, cf_mitigated: String, body: Vec<u8>) -> i32 {
    let mut headers = std::collections::BTreeMap::new();
    if !cf_mitigated.is_empty() {
        headers.insert("cf-mitigated".to_string(), cf_mitigated);
    }
    crate::web_client::classify_challenge(status.max(0) as u16, &headers, &body).code()
}
// KMK --> webview-2 sector: POST, Rust-path login, two-way cookie sync
/// General request (POST form/JSON search + login submits). `headers_json`
/// is a JSON object of extra headers; empty string means none.
#[uniffi::export]
pub fn web_request(
    method: String,
    url: String,
    user_agent: String,
    headers_json: String,
    body: Vec<u8>,
    content_type: String,
    cookies_json: String,
) -> WebFetchRecord {
    let headers: std::collections::BTreeMap<String, String> =
        serde_json::from_str(&headers_json).unwrap_or_default();
    let result = crate::web_client::web_request(
        &crate::web_client::WebRequest { method, url, body, content_type },
        &user_agent,
        &headers,
        &cookies_json,
    );
    WebFetchRecord {
        status: result.status as i32,
        final_url: result.final_url,
        body: result.body,
        set_cookies: result.set_cookies,
        cookies_json: result.cookies_json,
        challenge: result.challenge.code(),
        error: result.error,
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct WebLoginRecord {
    pub success: bool,
    pub status: i32,
    pub final_url: String,
    pub set_cookies: Vec<String>,
    pub cookies_json: String,
    /// 0 none, 1 Cloudflare browser, 2 interactive login, 3 bot wall.
    pub challenge: i32,
    pub error: String,
}

/// Interactive login on the Rust path: GET the login page, submit its
/// password form (hidden/CSRF fields preserved). Credentials are used for
/// this call only and never stored. success=false + challenge!=0 means
/// Kotlin should open WebView (Turnstile/WebAuthn/OAuth consent).
#[uniffi::export]
pub fn web_login(
    url: String,
    user_agent: String,
    username: String,
    password: String,
    cookies_json: String,
) -> WebLoginRecord {
    let result = crate::web_client::login::web_login(&url, &user_agent, &username, &password, &cookies_json);
    WebLoginRecord {
        success: result.success,
        status: result.fetch.status as i32,
        final_url: result.fetch.final_url,
        set_cookies: result.fetch.set_cookies,
        cookies_json: result.fetch.cookies_json,
        challenge: result.fetch.challenge.code(),
        error: result.fetch.error,
    }
}

/// Android -> Rust cookie sync: merge a WebView/OkHttp Cookie header for
/// `url` into the persisted jar JSON, returning the new jar JSON.
#[uniffi::export]
pub fn web_cookie_jar_import(cookies_json: String, url: String, cookie_header: String) -> String {
    let mut jar = crate::web_client::CookieJar::from_json(&cookies_json);
    jar.import_cookie_header(&url, &cookie_header);
    jar.to_json()
}

/// Rust -> Android cookie sync: Set-Cookie lines for `url` from the jar.
#[uniffi::export]
pub fn web_cookie_jar_export(cookies_json: String, url: String) -> Vec<String> {
    let mut jar = crate::web_client::CookieJar::from_json(&cookies_json);
    jar.export_set_cookies(&url)
}

/// Merge two persisted jar JSON documents (second wins per cookie).
#[uniffi::export]
pub fn web_cookie_jar_merge(base_json: String, other_json: String) -> String {
    let mut jar = crate::web_client::CookieJar::from_json(&base_json);
    jar.merge_json(&other_json);
    jar.to_json()
}
// KMK <-- webview-2 sector
// KMK <-- webview sector

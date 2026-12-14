// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

pub mod download_plan;
pub mod hash;
pub mod image_ops;
#[cfg(test)]
mod invariants;
pub mod jni_bridge;
pub mod layout;
#[cfg(test)]
mod prop;
pub mod queue;
pub mod resample;
pub mod sync_diff;
pub mod tracker_payload;

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use download_plan::{
    move_to_front, plan_enqueue, EnqueueInput, EnqueuePlan, QueueCandidate, QueuedEntry,
};
pub use hash::{hash_page_bytes, translation_cache_key};
pub use image_ops::{
    decode_and_resize, detect_bubble_candidates, probe_dimensions, NormalizedRect,
};
pub use layout::{compute_bubble_layouts, LaidOutBubble, LayoutInputBubble};
pub use queue::{ChapterProgress, TranslationJob, TranslationQueue};
pub use resample::{resample_luma, resample_rgb};
pub use sync_diff::{
    apply_patch, chapters_differ, diff_chapters, merge_chapters, resolve_merge, ChapterKey,
    ChapterPatch, MergeSide, MergedChapterRef,
};
pub use tracker_payload::{
    anilist_display_score, anilist_index_to_score, anilist_payload, anilist_score_list,
    anilist_score_to_api, anilist_status_to_api, mal_status_from_api, mal_status_to_api,
    mal_update_form_pairs, AnilistAddVars, AnilistUpdateVars, FuzzyDate, MalUpdateFields,
};

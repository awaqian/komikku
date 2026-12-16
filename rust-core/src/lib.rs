// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

pub mod backup;
pub mod hash;
pub mod image_ops;
#[cfg(test)]
mod invariants;
pub mod layout;
pub mod phash;
#[cfg(test)]
mod prop;
pub mod queue;
pub mod resample;
pub mod search;
pub mod uniffi_api;
// KMK -->
pub mod ocr_post;
pub mod overlay;
pub mod palette;
pub mod prefetch;
pub mod batch;
pub mod export_proto;
#[cfg(test)]
mod reader_checks;
// KMK <--

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use hash::{hash_page_bytes, translation_cache_key};
pub use image_ops::{
    decode_and_resize, detect_bubble_candidates, probe_dimensions, NormalizedRect,
};
pub use layout::{compute_bubble_layouts, LaidOutBubble, LayoutInputBubble};
pub use phash::{
    ahash_luma, dhash_luma, dhash_rgb, duplicate_groups, groups_to_json, hamming,
    is_near_duplicate, luma_from_rgb, nearest_matches, DEFAULT_MAX_DISTANCE,
};
pub use queue::{ChapterProgress, TranslationJob, TranslationQueue};
pub use resample::{resample_luma, resample_rgb};

// Generates the `uniffi_*` FFI scaffolding consumed by `uniffi-bindgen`.
uniffi::setup_scaffolding!();
// KMK -->
pub mod cbz;
pub mod image_cache;
// KMK -->
pub mod download_plan;
pub mod sync_batch;
pub mod sync_diff;
pub mod tracker_batch;
pub mod tracker_payload;
// KMK <--
// KMK -->
pub mod domain_batch;
pub mod library_filter;
// KMK -->
pub mod migration;
pub mod image_plan;
pub mod web_client;
// KMK <--
// KMK -->
pub mod settings_rules;
// KMK <--
// KMK -->
pub mod dedup;
// KMK <--
pub mod download_batch;
// KMK -->
pub mod db_batch;
pub mod source_batch;
// KMK <--

// KMK full100-wasm -->
#[cfg(feature = "wasm-host")]
pub mod wasm_source;
// KMK full100-wasm <--
// KMK Wave 4 -->
pub mod comicinfo;
pub mod epub;
// KMK Wave 4 <--
pub mod onnx_ocr;

pub mod network_shield;
pub mod oled_shader;
pub mod pack_storage;
pub mod panel_cinema;
pub mod phash_mesh;
pub mod startup_turbo;
pub mod ambient_synth;
pub mod etag_cache;
pub mod jni_fastpath;
pub mod p2p_crdt;
pub mod apex_features;

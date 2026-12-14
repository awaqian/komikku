// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

pub mod hash;
pub mod image_ops;
pub mod layout;
pub mod queue;
#[cfg(test)]
mod invariants;
#[cfg(test)]
mod prop;
pub mod resample;
pub mod search;
pub mod uniffi_api;

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use hash::{hash_page_bytes, translation_cache_key};
pub use image_ops::{
    decode_and_resize, detect_bubble_candidates, probe_dimensions, NormalizedRect,
};
pub use layout::{compute_bubble_layouts, LaidOutBubble, LayoutInputBubble};
pub use queue::{ChapterProgress, TranslationJob, TranslationQueue};
pub use resample::{resample_luma, resample_rgb};

// Generates the `uniffi_*` FFI scaffolding consumed by `uniffi-bindgen`.
uniffi::setup_scaffolding!();
// KMK -->
pub mod cbz;
pub mod image_cache;
// KMK <--

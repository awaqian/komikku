// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

pub mod backup;
pub mod hash;
pub mod image_ops;
pub mod jni_backup;
pub mod jni_bridge;
pub mod layout;
pub mod phash;
pub mod queue;
#[cfg(test)]
mod invariants;
#[cfg(test)]
mod prop;
pub mod resample;
#[cfg(feature = "uniffi")]
pub mod uniffi_api;

pub const CORE_VERSION: &str = env!("CARGO_PKG_VERSION");

pub use backup::{
    backup_digest, backup_digest_hex, classify_backup, compress_backup, decompress_backup,
    is_sealed, verify_backup_digest, BackupError, BackupFormat, SealParams,
};
#[cfg(feature = "backup-codec")]
pub use backup::{open_backup, open_sealed, seal_backup, sealed_params};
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

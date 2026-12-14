//! UniFFI surface for the backup codec and perceptual hashing.
//!
//! This is the forward-looking bridge: UniFFI generates the Kotlin bindings and
//! the JNA plumbing, so a new Kotlin caller needs no hand-written `external fun`
//! and no manual `ByteArray` marshalling. It is **not** the path the shipping app
//! uses yet — `KomikkuRustNative` + `RustCoreBridge` are JNI, and the APK loads
//! `libkomikku_rust_core.so` directly — so this module stays behind the `uniffi`
//! feature and nothing on the default build path depends on it.
//!
//! Generate bindings with:
//!
//! ```text
//! cargo run --features uniffi --bin uniffi-bindgen -- \
//!     generate --library target/<triple>/release/libkomikku_rust_core.so \
//!     --language kotlin --out-dir ../app/src/main/java
//! ```
//!
//! Fallible calls return a [`BackupResult`] record instead of `Result<_, E>`: the
//! error codes are already stable integers on the JNI side, and a plain record
//! keeps the generated Kotlin identical in shape to what the existing bridge
//! exposes (bytes + code), with no extra exception type to translate.

use crate::backup::{
    backup_digest_hex, classify_backup, compress_backup, decompress_backup, verify_backup_digest,
    BackupError, SealParams,
};
use crate::phash::{dhash_luma, dhash_rgb, duplicate_groups, hamming, luma_from_rgb};

uniffi::setup_scaffolding!();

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
mod tests {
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

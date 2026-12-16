//! JNI surface for the backup codec and perceptual hashing.
//!
//! Kept in its own module (and therefore its own exported symbols) so the existing
//! `jni_bridge.rs` symbols stay byte-identical — the shipping APK loads
//! `libkomikku_rust_core.so` by name and resolves symbols lazily, so adding a
//! second `Java_..._nativeBackup*` family is additive and safe.
//!
//! Every entry point returns the JNI default value on failure (`null` / `-1`), so
//! the Kotlin facade can fall back to the pure-Kotlin path without exception
//! plumbing. `nativeBackupOpenCode` exists because "wrong password" and "corrupt
//! file" must reach the user as different messages, and a nullable byte array
//! cannot carry that distinction.

use crate::backup::{
    classify_backup, compress_backup, decompress_backup, verify_backup_digest, BackupError,
    SealParams,
};
use crate::phash::{dhash_rgb, duplicate_groups, groups_to_json, hamming, luma_from_rgb};
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jint, jlong, JNI_FALSE, JNI_TRUE};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn clear_pending_exception(env: &mut JNIEnv) {
    if env.exception_check().unwrap_or(false) {
        let _ = env.exception_clear();
    }
}

fn jstr_to_string(env: &mut JNIEnv, s: JString) -> String {
    if s.is_null() {
        return String::new();
    }
    match env.get_string(&s) {
        Ok(js) => js.into(),
        Err(_) => {
            clear_pending_exception(env);
            String::new()
        }
    }
}

fn jbytes_to_vec(env: &mut JNIEnv, bytes: &JByteArray) -> Option<Vec<u8>> {
    if bytes.is_null() {
        return None;
    }
    match env.convert_byte_array(bytes) {
        Ok(data) => Some(data),
        Err(_) => {
            clear_pending_exception(env);
            None
        }
    }
}

fn string_to_jstring<'local>(env: &mut JNIEnv<'local>, s: &str) -> JString<'local> {
    match env.new_string(s) {
        Ok(js) => js,
        Err(_) => {
            clear_pending_exception(env);
            JString::default()
        }
    }
}

fn bytes_to_jbyte_array<'local>(env: &mut JNIEnv<'local>, data: &[u8]) -> JByteArray<'local> {
    match env.byte_array_from_slice(data) {
        Ok(arr) => arr,
        Err(_) => {
            clear_pending_exception(env);
            JByteArray::default()
        }
    }
}

fn seal_params(m_cost_kib: jint, t_cost: jint, p_cost: jint) -> SealParams {
    SealParams {
        m_cost_kib: m_cost_kib.max(0) as u32,
        t_cost: t_cost.max(0) as u32,
        p_cost: p_cost.max(0) as u32,
    }
}

/// Format code: 0 empty, 1 protobuf, 2 gzip, 3 sealed, 4 json, 5 unknown.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupClassify<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    blob: JByteArray<'local>,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &blob) else {
            return 5;
        };
        classify_backup(&data).code()
    }))
    .unwrap_or(5)
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupCompress<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    raw: JByteArray<'local>,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &raw) else {
            return JByteArray::default();
        };
        match compress_backup(&data) {
            Ok(out) => bytes_to_jbyte_array(&mut env, &out),
            Err(_) => JByteArray::default(),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupDecompress<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    blob: JByteArray<'local>,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &blob) else {
            return JByteArray::default();
        };
        match decompress_backup(&data) {
            Ok(out) => bytes_to_jbyte_array(&mut env, &out),
            Err(_) => JByteArray::default(),
        }
    }))
    .unwrap_or_default()
}

/// 0 on success, otherwise the `BackupError::code()` of the failure reason.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupDecompressCode<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    blob: JByteArray<'local>,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &blob) else {
            return BackupError::Empty.code();
        };
        match decompress_backup(&data) {
            Ok(_) => 0,
            Err(e) => e.code(),
        }
    }))
    .unwrap_or(BackupError::Corrupt.code())
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupDigestHex<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    raw: JByteArray<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &raw) else {
            return string_to_jstring(&mut env, "");
        };
        let hex = crate::backup::backup_digest_hex(&data);
        string_to_jstring(&mut env, &hex)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupVerifyDigest<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    raw: JByteArray<'local>,
    expected_hex: JString<'local>,
) -> jboolean {
    catch_unwind(AssertUnwindSafe(|| {
        let expected = jstr_to_string(&mut env, expected_hex);
        let Some(data) = jbytes_to_vec(&mut env, &raw) else {
            return JNI_FALSE;
        };
        if verify_backup_digest(&data, &expected) {
            JNI_TRUE
        } else {
            JNI_FALSE
        }
    }))
    .unwrap_or(JNI_FALSE)
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupSeal<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    password: JString<'local>,
    raw: JByteArray<'local>,
    m_cost_kib: jint,
    t_cost: jint,
    p_cost: jint,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(not(feature = "backup-codec"))]
        {
            let _ = (&mut env, password, &raw, m_cost_kib, t_cost, p_cost);
            JByteArray::default()
        }
        #[cfg(feature = "backup-codec")]
        {
            let pw = jstr_to_string(&mut env, password);
            let Some(data) = jbytes_to_vec(&mut env, &raw) else {
                return JByteArray::default();
            };
            let params = seal_params(m_cost_kib, t_cost, p_cost);
            match crate::backup::seal_backup(&pw, &data, params) {
                Ok(out) => bytes_to_jbyte_array(&mut env, &out),
                Err(_) => JByteArray::default(),
            }
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupOpen<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    password: JString<'local>,
    blob: JByteArray<'local>,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(not(feature = "backup-codec"))]
        {
            let _ = (&mut env, password, &blob);
            JByteArray::default()
        }
        #[cfg(feature = "backup-codec")]
        {
            let pw = jstr_to_string(&mut env, password);
            let Some(data) = jbytes_to_vec(&mut env, &blob) else {
                return JByteArray::default();
            };
            match crate::backup::open_backup(&pw, &data) {
                Ok(out) => bytes_to_jbyte_array(&mut env, &out),
                Err(_) => JByteArray::default(),
            }
        }
    }))
    .unwrap_or_default()
}

/// 0 on success, otherwise the failure code. Costs a second KDF run on a bad
/// password, which is only ever paid on the error path.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeBackupOpenCode<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    password: JString<'local>,
    blob: JByteArray<'local>,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| {
        #[cfg(not(feature = "backup-codec"))]
        {
            let _ = (&mut env, password, &blob);
            0
        }
        #[cfg(feature = "backup-codec")]
        {
            let pw = jstr_to_string(&mut env, password);
            let Some(data) = jbytes_to_vec(&mut env, &blob) else {
                return BackupError::Empty.code();
            };
            match crate::backup::open_backup(&pw, &data) {
                Ok(_) => 0,
                Err(e) => e.code(),
            }
        }
    }))
    .unwrap_or(BackupError::Corrupt.code())
}

/// Perceptual hash of a single-channel image, or `-1` when the buffer size does
/// not match `width * height`.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativePerceptualHashLuma<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    luma: JByteArray<'local>,
    width: jint,
    height: jint,
) -> jlong {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &luma) else {
            return -1;
        };
        match crate::phash::dhash_luma(&data, width.max(0) as u32, height.max(0) as u32) {
            Some(h) => h as jlong,
            None => -1,
        }
    }))
    .unwrap_or(-1)
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativePerceptualHashRgb<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    rgb: JByteArray<'local>,
    width: jint,
    height: jint,
) -> jlong {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &rgb) else {
            return -1;
        };
        match dhash_rgb(&data, width.max(0) as u32, height.max(0) as u32) {
            Some(h) => h as jlong,
            None => -1,
        }
    }))
    .unwrap_or(-1)
}

/// Luma helper so Kotlin can hash a `Bitmap` without a second JNI crossing per
/// pixel; returns null when the buffer size is wrong.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativePerceptualLuma<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    rgb: JByteArray<'local>,
    width: jint,
    height: jint,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &rgb) else {
            return JByteArray::default();
        };
        match luma_from_rgb(&data, width.max(0) as u32, height.max(0) as u32) {
            Some(luma) => bytes_to_jbyte_array(&mut env, &luma),
            None => JByteArray::default(),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativePerceptualHashDistance<
    'local,
>(
    _env: JNIEnv<'local>,
    _class: JClass<'local>,
    a: jlong,
    b: jlong,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| hamming(a as u64, b as u64) as jint)).unwrap_or(64)
}

/// `hashes` is a JSON array of 64-bit hashes (as signed longs, same bit pattern).
/// Returns a JSON array of index arrays; `[]` on malformed input.
#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativePerceptualDuplicateGroups<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    hashes_json: JString<'local>,
    max_distance: jint,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = jstr_to_string(&mut env, hashes_json);
        let parsed: Vec<i64> = match serde_json::from_str(&raw) {
            Ok(v) => v,
            Err(_) => return string_to_jstring(&mut env, "[]"),
        };
        let hashes: Vec<u64> = parsed.into_iter().map(|h| h as u64).collect();
        let groups = duplicate_groups(&hashes, max_distance.clamp(0, 64) as u32);
        let json = groups_to_json(&groups);
        string_to_jstring(&mut env, &json)
    }))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamp_helpers_are_total() {
        assert_eq!(seal_params(-1, -1, -1), SealParams { m_cost_kib: 0, t_cost: 0, p_cost: 0 });
        assert_eq!(
            seal_params(19_456, 2, 1),
            SealParams { m_cost_kib: 19_456, t_cost: 2, p_cost: 1 }
        );
    }
}

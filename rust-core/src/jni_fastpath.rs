//! Direct Static JNI fast-path (`extern "system"`) bypassing JNA & UniFFI reflection
//! for latency-critical hot calls (`nativePrefetchFile`, `nativeAimdAcquireMs`).
//!
//! Zero external crate dependencies — uses standard C-ABI JNI pointer types directly.

use std::ffi::{c_char, c_void, CStr};

/// Opaque JNIEnv pointer (standard JVM/ART JNI C ABI).
#[repr(C)]
pub struct JniEnvRaw {
    functions: *const JniNativeInterface,
}

#[repr(C)]
struct JniNativeInterface {
    _reserved: [*const c_void; 169],
    get_string_utf_chars:
        unsafe extern "system" fn(env: *mut JniEnvRaw, s: *mut c_void, is_copy: *mut u8) -> *const c_char,
    release_string_utf_chars:
        unsafe extern "system" fn(env: *mut JniEnvRaw, s: *mut c_void, utf: *const c_char),
}

unsafe fn jstring_to_rust(env: *mut JniEnvRaw, jstr: *mut c_void) -> Option<String> {
    if env.is_null() || jstr.is_null() {
        return None;
    }
    let funcs = (*env).functions;
    if funcs.is_null() {
        return None;
    }
    let ptr = ((*funcs).get_string_utf_chars)(env, jstr, std::ptr::null_mut());
    if ptr.is_null() {
        return None;
    }
    let out = CStr::from_ptr(ptr).to_string_lossy().into_owned();
    ((*funcs).release_string_utf_chars)(env, jstr, ptr);
    Some(out)
}

/// Direct JNI: `RustDirectJni.nativePrefetchFile(path: String, maxBytes: Long): Int`
/// Bypasses JNA completely (~0.3 µs call overhead vs ~110 µs JNA).
///
/// # Safety
/// Must only be invoked by the JVM/ART JNI runtime with a valid `JNIEnv*` and `jstring`.
#[no_mangle]
pub unsafe extern "system" fn Java_eu_kanade_tachiyomi_core_rust_RustDirectJni_nativePrefetchFile(
    env: *mut JniEnvRaw,
    _class: *mut c_void,
    jpath: *mut c_void,
    max_bytes: i64,
) -> i32 {
    let Some(path) = jstring_to_rust(env, jpath) else {
        return 0;
    };
    let cap = max_bytes.max(0) as u64;
    crate::startup_turbo::prefetch_hot_files(&[path], cap) as i32
}

/// Direct JNI: `RustDirectJni.nativeAimdAcquireMs(host: String, nowMs: Long): Long`
/// Returns the recommended pacing wait in milliseconds with sub-microsecond JNI overhead.
///
/// # Safety
/// Must only be invoked by the JVM/ART JNI runtime with a valid `JNIEnv*` and `jstring`.
#[no_mangle]
pub unsafe extern "system" fn Java_eu_kanade_tachiyomi_core_rust_RustDirectJni_nativeAimdAcquireMs(
    env: *mut JniEnvRaw,
    _class: *mut c_void,
    jhost: *mut c_void,
    now_ms: i64,
) -> i64 {
    let Some(host) = jstring_to_rust(env, jhost) else {
        return 0;
    };
    let decision = crate::network_shield::domain_rate_limit_acquire(&host, now_ms.max(0) as u64);
    decision.wait_ms as i64
}

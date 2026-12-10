use crate::hash::{hash_page_bytes, translation_cache_key};
use crate::image_ops::{decode_and_resize, detect_bubble_candidates};
use crate::layout::{compute_bubble_layouts, LayoutInputBubble};
use crate::queue::{TranslationJob, TranslationQueue};
use crate::CORE_VERSION;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jint, jlong};
use jni::JNIEnv;
use std::panic::{catch_unwind, AssertUnwindSafe};

fn jstr_to_string(env: &mut JNIEnv, s: JString) -> String {
    env.get_string(&s)
        .map(|js| js.into())
        .unwrap_or_default()
}

fn string_to_jstring<'local>(env: &JNIEnv<'local>, s: &str) -> JString<'local> {
    env.new_string(s)
        .unwrap_or_else(|_| JString::default())
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeVersion<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| string_to_jstring(&env, CORE_VERSION)))
        .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeHashBytes<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(data) = env.convert_byte_array(&bytes) else {
            return string_to_jstring(&env, "");
        };
        let hash = hash_page_bytes(&data);
        string_to_jstring(&env, &hash)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeTranslationCacheKey<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    page_hash: JString<'local>,
    target_lang: JString<'local>,
    model_id: JString<'local>,
    prompt_version: jint,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let ph = jstr_to_string(&mut env, page_hash);
        let lang = jstr_to_string(&mut env, target_lang);
        let model = jstr_to_string(&mut env, model_id);
        let key = translation_cache_key(&ph, &lang, &model, prompt_version.max(0) as u32);
        string_to_jstring(&env, &key)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeDecodeResize<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    max_width: jint,
    max_height: jint,
    jpeg_quality: jint,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(data) = env.convert_byte_array(&bytes) else {
            return JByteArray::default();
        };
        match decode_and_resize(
            &data,
            max_width.max(1) as u32,
            max_height.max(1) as u32,
            jpeg_quality.clamp(40, 98) as u8,
        ) {
            Ok(out) => env.byte_array_from_slice(&out).unwrap_or_default(),
            Err(_) => JByteArray::default(),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeDetectBubbleCandidates<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    max_regions: jint,
    rtl_reading_order: jboolean,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Ok(data) = env.convert_byte_array(&bytes) else {
            return string_to_jstring(&env, "[]");
        };
        let rects = detect_bubble_candidates(
            &data,
            max_regions.clamp(0, 64) as usize,
            rtl_reading_order != 0,
        )
        .unwrap_or_default();
        let json = serde_json::to_string(&rects).unwrap_or_else(|_| "[]".to_string());
        string_to_jstring(&env, &json)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeComputeBubbleLayouts<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    input_json: JString<'local>,
    viewport_width_dp: jint,
    viewport_height_dp: jint,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = jstr_to_string(&mut env, input_json);
        let parsed: Vec<LayoutInputBubble> = serde_json::from_str(&raw).unwrap_or_default();
        let laid = compute_bubble_layouts(
            &parsed,
            viewport_width_dp.max(240) as f32,
            viewport_height_dp.max(320) as f32,
        );
        let json = serde_json::to_string(&laid).unwrap_or_else(|_| "[]".to_string());
        string_to_jstring(&env, &json)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueEnqueueChapter<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    chapter_id: jlong,
    jobs_json: JString<'local>,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = jstr_to_string(&mut env, jobs_json);
        let jobs: Vec<TranslationJob> = serde_json::from_str(&raw).unwrap_or_default();
        TranslationQueue::global().enqueue_chapter(chapter_id, jobs) as jint
    }))
    .unwrap_or(0)
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueReprioritize(
    _env: JNIEnv,
    _class: JClass,
    chapter_id: jlong,
    current_page: jint,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        TranslationQueue::global().reprioritize(chapter_id, current_page.max(0) as usize);
    }));
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueNextJob<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        match TranslationQueue::global().next_job() {
            Some(job) => {
                let json = serde_json::to_string(&job).unwrap_or_default();
                string_to_jstring(&env, &json)
            }
            None => string_to_jstring(&env, ""),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueMarkDone<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    chapter_id: jlong,
    job_id: JString<'local>,
    success: jboolean,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let id = jstr_to_string(&mut env, job_id);
        TranslationQueue::global().mark_done(chapter_id, &id, success != 0);
    }));
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueCancelChapter(
    _env: JNIEnv,
    _class: JClass,
    chapter_id: jlong,
) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        TranslationQueue::global().cancel_chapter(chapter_id);
    }));
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueProgress<'local>(
    env: JNIEnv<'local>,
    _class: JClass<'local>,
    chapter_id: jlong,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let progress = TranslationQueue::global().progress(chapter_id);
        let json = serde_json::to_string(&progress).unwrap_or_else(|_| "{}".to_string());
        string_to_jstring(&env, &json)
    }))
    .unwrap_or_default()
}

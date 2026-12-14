use crate::hash::{hash_page_bytes, translation_cache_key};
use crate::image_ops::{decode_and_resize, detect_bubble_candidates};
use crate::layout::{compute_bubble_layouts, LayoutInputBubble};
use crate::queue::{TranslationJob, TranslationQueue};
use crate::CORE_VERSION;
use jni::objects::{JByteArray, JClass, JString};
use jni::sys::{jboolean, jint, jlong};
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

pub(crate) fn clamp_decode_params(
    max_width: jint,
    max_height: jint,
    jpeg_quality: jint,
) -> (u32, u32, u8) {
    (
        max_width.clamp(1, 16_384) as u32,
        max_height.clamp(1, 16_384) as u32,
        jpeg_quality.clamp(40, 98) as u8,
    )
}

pub(crate) fn clamp_max_regions(max_regions: jint) -> usize {
    max_regions.clamp(0, 64) as usize
}

pub(crate) fn clamp_viewport_dp(viewport_width_dp: jint, viewport_height_dp: jint) -> (f32, f32) {
    (
        viewport_width_dp.clamp(240, 4096) as f32,
        viewport_height_dp.clamp(320, 4096) as f32,
    )
}

pub(crate) fn parse_layout_inputs_json(raw: &str) -> Vec<LayoutInputBubble> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str(raw).unwrap_or_default()
}

pub(crate) fn parse_jobs_json(raw: &str) -> Vec<TranslationJob> {
    if raw.trim().is_empty() {
        return Vec::new();
    }
    serde_json::from_str(raw).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeVersion<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        string_to_jstring(&mut env, CORE_VERSION)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeHashBytes<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &bytes) else {
            return string_to_jstring(&mut env, "");
        };
        let hash = hash_page_bytes(&data);
        string_to_jstring(&mut env, &hash)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeTranslationCacheKey<
    'local,
>(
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
        string_to_jstring(&mut env, &key)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeDecodeResize<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    max_width: jint,
    max_height: jint,
    jpeg_quality: jint,
) -> JByteArray<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &bytes) else {
            return JByteArray::default();
        };
        let (mw, mh, q) = clamp_decode_params(max_width, max_height, jpeg_quality);
        match decode_and_resize(&data, mw, mh, q) {
            Ok(out) => match env.byte_array_from_slice(&out) {
                Ok(arr) => arr,
                Err(_) => {
                    clear_pending_exception(&mut env);
                    JByteArray::default()
                }
            },
            Err(_) => JByteArray::default(),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeDetectBubbleCandidates<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    bytes: JByteArray<'local>,
    max_regions: jint,
    rtl_reading_order: jboolean,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(data) = jbytes_to_vec(&mut env, &bytes) else {
            return string_to_jstring(&mut env, "[]");
        };
        let rects = detect_bubble_candidates(
            &data,
            clamp_max_regions(max_regions),
            rtl_reading_order != 0,
        )
        .unwrap_or_default();
        let json = serde_json::to_string(&rects).unwrap_or_else(|_| "[]".to_string());
        string_to_jstring(&mut env, &json)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeComputeBubbleLayouts<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    input_json: JString<'local>,
    viewport_width_dp: jint,
    viewport_height_dp: jint,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = jstr_to_string(&mut env, input_json);
        let parsed = parse_layout_inputs_json(&raw);
        let (vw, vh) = clamp_viewport_dp(viewport_width_dp, viewport_height_dp);
        let laid = compute_bubble_layouts(&parsed, vw, vh);
        let json = serde_json::to_string(&laid).unwrap_or_else(|_| "[]".to_string());
        string_to_jstring(&mut env, &json)
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueEnqueueChapter<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    chapter_id: jlong,
    jobs_json: JString<'local>,
) -> jint {
    catch_unwind(AssertUnwindSafe(|| {
        let raw = jstr_to_string(&mut env, jobs_json);
        let jobs = parse_jobs_json(&raw);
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
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueNextJob<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        match TranslationQueue::global().next_job() {
            Some(job) => {
                let json = serde_json::to_string(&job).unwrap_or_default();
                string_to_jstring(&mut env, &json)
            }
            None => string_to_jstring(&mut env, ""),
        }
    }))
    .unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueMarkDone<
    'local,
>(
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
pub extern "system" fn Java_eu_kanade_tachiyomi_core_rust_KomikkuRustNative_nativeQueueProgress<
    'local,
>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    chapter_id: jlong,
) -> JString<'local> {
    catch_unwind(AssertUnwindSafe(|| {
        let progress = TranslationQueue::global().progress(chapter_id);
        let json = serde_json::to_string(&progress).unwrap_or_else(|_| "{}".to_string());
        string_to_jstring(&mut env, &json)
    }))
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn json_parsers_return_empty_on_invalid_or_blank_inputs() {
        assert!(parse_layout_inputs_json("").is_empty());
        assert!(parse_layout_inputs_json("  {bad json ").is_empty());
        assert!(parse_jobs_json("").is_empty());
        assert!(parse_jobs_json("not-json").is_empty());

        let valid_layout =
            r#"[{"id":"b1","rect":{"left":0.1,"top":0.1,"right":0.4,"bottom":0.2},"text":"Halo"}]"#;
        let parsed = parse_layout_inputs_json(valid_layout);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].font_scale, 1.0);
    }

    #[test]
    fn json_roundtrip_for_jobs_and_layouts_is_lossless() {
        let jobs_json =
            r#"[{"job_id":"j1","chapter_id":42,"page_index":3,"cache_key":"ck","priority":500}]"#;
        let jobs = parse_jobs_json(jobs_json);
        assert_eq!(jobs.len(), 1);
        assert_eq!(jobs[0].chapter_id, 42);
        assert_eq!(jobs[0].page_index, 3);

        let q = TranslationQueue::new();
        assert_eq!(q.enqueue_chapter(42, jobs), 1);
        let popped = q.next_job().expect("job");
        let serialized = serde_json::to_string(&popped).expect("serialize job");
        assert!(serialized.contains("\"job_id\":\"j1\""));
        q.mark_done(42, &popped.job_id, true);
        assert_eq!(q.progress(42).completed, 1);
    }

    #[test]
    fn layout_pipeline_json_handles_malformed_numbers_without_panicking() {
        let raw = r#"[{"id":"weird","rect":{"left":-2.0,"top":1.5,"right":0.5,"bottom":0.2},"text":"Tes","font_scale":0.0}]"#;
        let parsed = parse_layout_inputs_json(raw);
        let (vw, vh) = clamp_viewport_dp(0, 0);
        let laid = compute_bubble_layouts(&parsed, vw, vh);
        assert_eq!(laid.len(), 1);
        assert!(laid[0].font_size_sp >= 7.0);
        let out_json = serde_json::to_string(&laid).expect("serialize laid");
        assert!(out_json.contains("weird"));
    }
}

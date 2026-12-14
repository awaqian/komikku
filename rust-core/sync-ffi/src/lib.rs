uniffi::setup_scaffolding!();
/// EnqueueInput JSON. Invalid input returns null for Kotlin fallback.
#[uniffi::export]
pub fn download_ids(input: String) -> Option<Vec<i64>> {
    let batch = serde_json::from_str(&input).ok()?;
    Some(komikku_rust_core::plan_enqueue(&batch).ids)
}

// KMK -->
/// Two ChapterKey arrays to a URL-keyed patch. Invalid JSON yields null.
#[uniffi::export]
pub fn chapter_patch(base: String, target: String) -> Option<String> {
    komikku_rust_core::sync_diff::diff_chapters_json(&base, &target).ok()
}
// KMK <--

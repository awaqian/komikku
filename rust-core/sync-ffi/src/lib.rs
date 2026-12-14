uniffi::setup_scaffolding!();
/// EnqueueInput JSON. Invalid input returns null for Kotlin fallback.
#[uniffi::export]
pub fn download_ids(input: String) -> Option<Vec<i64>> {
    let batch = serde_json::from_str(&input).ok()?;
    Some(komikku_rust_core::plan_enqueue(&batch).ids)
}

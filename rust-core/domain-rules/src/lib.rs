uniffi::setup_scaffolding!();

#[cfg(test)]
mod tests;

/// Day offset from latest chapter. Negative intervals are fixed by the reader.
#[uniffi::export]
pub fn next_update_day(elapsed: i32, interval: i32) -> Option<i64> {
    if interval == 0 || !(-28..=28).contains(&interval) {
        return None;
    }
    let mut step = i64::from(interval.abs());
    let days = i64::from(elapsed);
    while interval > 0 && step < 28 && days >= 10 * step {
        step = (step * 2).min(28);
    }
    Some((days.div_euclid(step) + 1) * step)
}
/// Called after a retryable failure. None ends the three-call budget.
#[uniffi::export]
pub fn retry_delay_ms(
    attempt: i32,
    jitter_ms: i32,
    retry_after_seconds: Option<i64>,
) -> Option<i64> {
    if !(0..2).contains(&attempt) {
        return None;
    }
    Some(match retry_after_seconds {
        Some(seconds) => seconds.saturating_mul(1000).clamp(500, 10000),
        None => (600i64 << attempt) + i64::from(jitter_ms.clamp(0, 249)),
    })
}
/// Versioned filename, capped below the previous 57-byte limit. Hash the full UTF-8 key.
#[uniffi::export]
pub fn translation_cache_name(key: String) -> String {
    let prefix: String = key
        .chars()
        .take(20)
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch
            } else {
                '_'
            }
        })
        .collect();
    let digest = blake3::hash(key.as_bytes()).to_hex();
    format!("v2_{prefix}_{}", &digest[..32])
}

/// Return the first strict JSON array verbatim. Defer to the original parser on
/// malformed or unusually large responses. Bound aggregate candidate bytes.
#[uniffi::export]
pub fn translation_array(raw: String) -> Option<String> {
    let mut budget = 1_048_576usize;
    if raw.len() > budget {
        return None;
    }
    for (start, _) in raw.match_indices('[') {
        let candidate = &raw[start..];
        budget = budget.checked_sub(candidate.len())?;
        let mut stream =
            serde_json::Deserializer::from_str(candidate).into_iter::<serde_json::Value>();
        if let Some(Ok(serde_json::Value::Array(items))) = stream.next() {
            if items.iter().all(serde_json::Value::is_object) {
                return Some(candidate[..stream.byte_offset()].to_owned());
            }
        }
    }
    None
}

/// Preserve caller order for either chapter read filter.
#[uniffi::export]
pub fn chapter_indices(read_flags: Vec<bool>, show_read: bool) -> Vec<i64> {
    read_flags
        .into_iter()
        .enumerate()
        .filter_map(|(i, read)| (read == show_read).then_some(i as i64))
        .collect()
}

/// Category.UNCATEGORIZED_ID is the only system category.
#[uniffi::export]
pub fn reorderable_categories(mut ids: Vec<i64>) -> Vec<i64> {
    ids.retain(|id| *id != 0);
    ids
}

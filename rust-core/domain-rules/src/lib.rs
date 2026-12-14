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

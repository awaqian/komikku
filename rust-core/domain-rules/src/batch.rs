//! Batch surface: one UniFFI call for a whole list instead of one call per item.
//!
//! The per-item entry points in `lib.rs` stay the reference implementation; every
//! batch function here is defined as "map the reference over the input", so the
//! property tests can assert batch == per-item by construction and on random input.

use std::ops::Range;

/// One chapter row as the read filter needs it: the flag plus the caller's index.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ReadFlag {
    pub index: i64,
    pub read: bool,
}

/// Window used by `next_update_days_batch` to decide whether a manga is due.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DayWindow {
    pub lower: i64,
    pub upper: i64,
}

/// One manga row for the scheduling batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScheduleInput {
    /// Cached `next_update` of the manga, epoch millis.
    pub next_update: i64,
    /// `last_update` of the manga, epoch millis (0 = never updated).
    pub last_update: i64,
    /// Stored fetch interval; negative = manual period.
    pub fetch_interval: i32,
    /// Days between the latest chapter date and today.
    pub time_since_latest: i32,
    /// Fetch interval computed from the chapter history (already clamped 1..=MAX).
    pub computed_interval: i32,
}

/// Scheduling result for one manga. `None` day = interval 0, like `next_update_day`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct ScheduleOut {
    /// Day offset to add to the latest chapter day, `None` when the interval is 0.
    pub day: Option<i64>,
    /// Interval actually used (manual negative interval or the computed one).
    pub interval: i32,
    /// `next_update` already inside the window: keep the cached value.
    pub in_window: bool,
}

/// Reference per-item implementation of the interval growth (`FetchInterval`).
///
/// Doubles `delta` while the missed cycles exceed `increase_when_over`, capped at 28.
fn increase_interval(delta: i32, time_since_latest: i32, increase_when_over: i32) -> i32 {
    let mut delta = delta;
    loop {
        if delta >= 28 {
            return 28;
        }
        if delta <= 0 {
            return delta;
        }
        let cycle = time_since_latest.div_euclid(delta) + 1;
        if cycle > increase_when_over {
            delta *= 2;
        } else {
            return delta;
        }
    }
}

/// One manga's schedule, mirroring `FetchInterval.calculateNextUpdate`.
///
/// `window` is the release window in epoch millis; a cached `next_update` inside it
/// is kept as-is. Otherwise the latest chapter day is advanced by `(cycle + 1) * |interval|`
/// where `cycle` divides the days since the latest chapter by the grown interval.
pub fn next_update_day(input: ScheduleInput, window: DayWindow) -> ScheduleOut {
    let in_window = input.next_update >= window.lower && input.next_update <= window.upper;
    let interval = if input.fetch_interval < 0 {
        input.fetch_interval
    } else {
        input.computed_interval
    };
    let abs = interval.abs();
    let grown = if interval < 0 {
        abs
    } else {
        increase_interval(abs, input.time_since_latest, 10)
    };
    let cycle = input.time_since_latest.div_euclid(grown.max(1));
    ScheduleOut {
        day: super::next_update_day(cycle, abs),
        interval,
        in_window,
    }
}

/// Epoch-millis day window from a `ZonedDateTime`-style lower bound and grace period.
pub fn day_window(anchor_ms: i64, grace_days: i64) -> DayWindow {
    let day = 86_400_000i64;
    let lower = anchor_ms.div_euclid(day) * day - grace_days * day;
    DayWindow {
        lower,
        upper: lower + (2 * grace_days + 1) * day - 1,
    }
}

/// Indexes of the entries matching `show_read`, in caller order.
pub fn chapter_indices_batch(flags: &[ReadFlag], show_read: bool) -> Vec<i64> {
    let raw: Vec<bool> = flags.iter().map(|f| f.read).collect();
    let positions = super::chapter_indices(raw, show_read);
    // Map back through the caller's own index so a filtered list keeps its ids.
    positions
        .into_iter()
        .map(|pos| flags[pos as usize].index)
        .collect()
}

/// Categories that may be reordered, system category 0 removed, order and duplicates kept.
pub fn reorderable_categories_batch(ids: &[i64]) -> Vec<i64> {
    super::reorderable_categories(ids.to_vec())
}

/// Retry delays for several attempts at once. `None` = the attempt budget is over.
pub fn retry_delays_batch(
    attempts: &[i32],
    jitter_ms: &[i32],
    retry_after_seconds: &[Option<i64>],
) -> Vec<Option<i64>> {
    (0..attempts.len())
        .map(|i| {
            super::retry_delay_ms(
                attempts[i],
                jitter_ms.get(i).copied().unwrap_or(0),
                retry_after_seconds.get(i).copied().flatten(),
            )
        })
        .collect()
}

/// Cache file names for several keys at once, same mapping as `translation_cache_name`.
pub fn translation_cache_names_batch(keys: &[String]) -> Vec<String> {
    keys.iter().map(|k| super::translation_cache_name(k.clone())).collect()
}

/// First strict JSON array of every response, `None` where the reference parser gives up.
pub fn translation_arrays_batch(raw: &[String]) -> Vec<Option<String>> {
    raw.iter().map(|r| super::translation_array(r.clone())).collect()
}

/// Inclusive ranges helper kept public for the Kotlin side's window arithmetic tests.
pub fn window_range(window: DayWindow) -> Range<i64> {
    window.lower..(window.upper + 1)
}

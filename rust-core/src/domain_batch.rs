// Copyright 2026 Komikku Revamp Contributors
// Licensed under the Apache License, Version 2.0

//! Batch counterparts of the six domain rules measured in
//! `RUST50-REPORT-domain.md`.
//!
//! The wave-A ports moved those rules to Rust one item at a time, so every
//! element paid a full UniFFI crossing (~110 µs on the host) and none of them
//! could beat the Kotlin original. Here the *whole* list of a document crosses
//! once: the records below carry the full input of a library refresh (schedule
//! rows, retry rows, cache keys, API replies, read flags, category ids) and the
//! functions return the full output, so the bridge cost is amortized over every
//! element instead of charged to each one.
//!
//! ## Parity rules
//!
//! Every function mirrors the live Kotlin implementation **exactly**, because a
//! wired caller must not change behaviour:
//!
//! | Rust | Kotlin |
//! |------|--------|
//! | [`batch_schedule`] | `FetchInterval.calculateNextUpdate` + `increaseInterval` |
//! | [`batch_retry_delays`] | `RetryBackoff.delayMs` + the `retryAfterMs ?: backoff` choice |
//! | [`batch_cache_names`] | `TranslationCacheKeys.sanitize` |
//! | [`batch_response_slices`] | `TranslationResponseParser.extractJsonArraySlice` |
//! | [`batch_read_indices`] | `applyFilter(unreadFilter) { !chapter.read }` |
//! | [`batch_category_ids`] | `fastFilterNot { it == UNCATEGORIZED_ID }` |
//!
//! Two documented divergences (both outside the production input domain):
//!
//! * `fetch_interval == 0` (and `i32::MIN`): Kotlin throws inside `floorDiv`
//!   while [`batch_schedule`] returns `day: None`. `FetchInterval` clamps the
//!   interval to `1..=28` or keeps a negative manual value, so 0 never reaches
//!   the bridge.
//! * JSON dialect: the Kotlin predicate parses with kotlinx.serialization
//!   (`isLenient = false`), [`batch_response_slices`] parses with
//!   `serde_json::from_str`. Both accept exactly one strict JSON value; no
//!   production reply has exercised a dialect where they differ.

/// Day offset returned when the interval carries no usable divisor.
pub const READ_MODE_ALL: i32 = 0;
/// Keep chapters the reader has not finished yet (`TriState.ENABLED_IS`).
pub const READ_MODE_KEEP_UNREAD: i32 = 1;
/// Keep chapters already read (`TriState.ENABLED_NOT`).
pub const READ_MODE_KEEP_READ: i32 = 2;

/// `FetchInterval.MAX_INTERVAL`.
const MAX_INTERVAL: i32 = 28;
/// `increaseInterval(.., increaseWhenOver = 10)`.
const INCREASE_WHEN_OVER: i32 = 10;
/// `RetryBackoff.BASE_MS`.
const RETRY_BASE_MS: i64 = 600;
/// `RetryBackoff.MAX_DELAY_MS`.
const RETRY_MAX_DELAY_MS: i64 = 8_000;
/// `RetryBackoff.MAX_SHIFT`.
const RETRY_MAX_SHIFT: u32 = 4;
/// `RetryBackoff.MAX_ATTEMPTS`, i.e. the attempt index that must not sleep.
const RETRY_MAX_ATTEMPTS: i32 = 3;
/// `TranslationCacheKeys.MAX_READABLE_PREFIX`.
const CACHE_READABLE_PREFIX: usize = 48;

// ---------------------------------------------------------------------------
// Records (Kotlin: data classes in `eu.kanade.tachiyomi.core.rust.uniffi`)
// ---------------------------------------------------------------------------

/// One manga row of a library refresh. Kotlin: `DomainScheduleInput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DomainScheduleInput {
    /// `Manga.nextUpdate` as epoch milliseconds.
    pub next_update: i64,
    /// `ChronoUnit.DAYS.between(latestDate, now)`, computed by Kotlin (needs a zone).
    pub time_since_latest: i32,
    /// `FetchInterval.calculateInterval(chapters, zone)`.
    pub computed_interval: i32,
    /// `Manga.fetchInterval`; a negative value is a manual override.
    pub fetch_interval: i32,
}

/// Scheduling result for one manga. Kotlin: `DomainScheduleOutput`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DomainScheduleOutput {
    /// `Manga.nextUpdate` already sits in the window: keep it untouched.
    pub in_window: bool,
    /// Days to add to `latestDate` (start of day) via `plusDays`, so DST stays correct.
    pub day: Option<i64>,
    /// Interval the caller must store on the manga.
    pub interval: i32,
}

/// One attempt of a chat-completion request. Kotlin: `DomainRetryAttempt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DomainRetryAttempt {
    /// 0-based attempt index.
    pub attempt: i32,
    /// `Random.nextLong(0L, 250L)` sampled by Kotlin so the jitter stream is unchanged.
    pub jitter_ms: i32,
    /// Clamped `Retry-After` header, if the reply carried one.
    pub retry_after_ms: Option<i64>,
}

/// Delay to sleep before the next attempt. Kotlin: `DomainRetryDelay`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DomainRetryDelay {
    /// `None` on the last allowed attempt: the caller must surface the failure instead of sleeping.
    pub delay_ms: Option<i64>,
}

/// One chapter row of a read filter. Kotlin: `DomainChapterReadFlag`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct DomainChapterReadFlag {
    /// Index inside the caller's own list, echoed back so the filtered subset stays addressable.
    pub index: i64,
    pub read: bool,
}

/// Whole-document payload of a refresh. Kotlin: `DomainBatchRequest`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DomainBatchRequest {
    pub schedule: Vec<DomainScheduleInput>,
    pub window_lower: i64,
    pub window_upper: i64,
    pub retries: Vec<DomainRetryAttempt>,
    pub cache_keys: Vec<String>,
    pub raw_responses: Vec<String>,
    pub read_flags: Vec<DomainChapterReadFlag>,
    pub read_mode: i32,
    pub category_ids: Vec<i64>,
}

/// Whole-document answer of a refresh. Kotlin: `DomainBatchResponse`.
#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DomainBatchResponse {
    pub schedule: Vec<DomainScheduleOutput>,
    pub retries: Vec<DomainRetryDelay>,
    pub cache_names: Vec<String>,
    pub response_slices: Vec<String>,
    pub read_indices: Vec<i64>,
    pub category_ids: Vec<i64>,
}

// ---------------------------------------------------------------------------
// Schedule (FetchInterval)
// ---------------------------------------------------------------------------

/// `FetchInterval.increaseInterval`: double the step while the current one would
/// have missed more than [`INCREASE_WHEN_OVER`] checks.
fn increase_interval(delta: i32, time_since_latest: i32, increase_when_over: i32) -> i32 {
    if delta >= MAX_INTERVAL {
        return MAX_INTERVAL;
    }
    if delta <= 0 {
        // Unreachable from `schedule_row` (which answers `day: None` first); kept so a
        // future caller cannot panic on `div_euclid(0)` where Kotlin threw.
        return MAX_INTERVAL;
    }
    let mut delta = delta;
    loop {
        let cycle = time_since_latest.div_euclid(delta) + 1;
        if cycle > increase_when_over {
            delta = delta.saturating_mul(2);
            if delta >= MAX_INTERVAL {
                return MAX_INTERVAL;
            }
        } else {
            return delta;
        }
    }
}

/// One `FetchInterval.calculateNextUpdate` step.
///
/// The grown interval decides the cycle, the *original* `interval.absoluteValue`
/// is the multiplier (10 days with interval 1 → day 6), exactly like the Kotlin
/// version — the wave-A port in `rust-core/domain-rules` returned day 12.
pub fn schedule_row(
    input: DomainScheduleInput,
    window_lower: i64,
    window_upper: i64,
) -> DomainScheduleOutput {
    let interval = if input.fetch_interval < 0 {
        input.fetch_interval
    } else {
        input.computed_interval
    };
    let in_window =
        input.next_update >= window_lower && input.next_update <= window_upper.saturating_add(1);
    if in_window {
        return DomainScheduleOutput {
            in_window: true,
            day: None,
            interval,
        };
    }
    let absolute = i64::from(interval.wrapping_abs());
    let divisor = if interval < 0 {
        absolute
    } else if interval == 0 {
        0
    } else {
        i64::from(increase_interval(
            interval,
            input.time_since_latest,
            INCREASE_WHEN_OVER,
        ))
    };
    let day = if divisor <= 0 {
        None
    } else {
        let cycle = i64::from(input.time_since_latest).div_euclid(divisor);
        Some((cycle + 1) * absolute)
    };
    DomainScheduleOutput {
        in_window: false,
        day,
        interval,
    }
}

/// Batched [`schedule_row`] over the whole library.
pub fn batch_schedule(
    inputs: Vec<DomainScheduleInput>,
    window_lower: i64,
    window_upper: i64,
) -> Vec<DomainScheduleOutput> {
    inputs
        .into_iter()
        .map(|input| schedule_row(input, window_lower, window_upper))
        .collect()
}

// ---------------------------------------------------------------------------
// Retry backoff (RetryBackoff)
// ---------------------------------------------------------------------------

/// One retry slot: last-attempt rows answer `None` so the loop stops.
pub fn retry_row(attempt: DomainRetryAttempt) -> DomainRetryDelay {
    if attempt.attempt >= RETRY_MAX_ATTEMPTS - 1 {
        return DomainRetryDelay { delay_ms: None };
    }
    let shift = attempt.attempt.clamp(0, RETRY_MAX_SHIFT as i32) as u32;
    let base = RETRY_BASE_MS * (1i64 << shift);
    let jitter = i64::from(attempt.jitter_ms.clamp(0, 249));
    let computed = (base + jitter).min(RETRY_MAX_DELAY_MS);
    DomainRetryDelay {
        delay_ms: Some(attempt.retry_after_ms.unwrap_or(computed)),
    }
}

/// Batched [`retry_row`] over every attempt of one request.
pub fn batch_retry_delays(attempts: Vec<DomainRetryAttempt>) -> Vec<DomainRetryDelay> {
    attempts.into_iter().map(retry_row).collect()
}

// ---------------------------------------------------------------------------
// Cache names (TranslationCacheKeys)
// ---------------------------------------------------------------------------

/// Standard reflected CRC-32 (IEEE 802.3), the polynomial `java.util.zip.CRC32` uses.
fn crc32_ieee(bytes: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// `TranslationCacheKeys.sanitize`: readable prefix + CRC32 of the whole key.
pub fn cache_name(cache_key: &str) -> String {
    let mut out = String::with_capacity(CACHE_READABLE_PREFIX + 9);
    // Kotlin counts `StringBuilder.length`, i.e. chars, not UTF-8 bytes.
    for ch in cache_key.chars().take(CACHE_READABLE_PREFIX) {
        let safe = ch.is_ascii_alphanumeric() || ch == '_' || ch == '-';
        out.push(if safe { ch } else { '_' });
    }
    out.push('_');
    out.push_str(&format!("{:08x}", crc32_ieee(cache_key.as_bytes())));
    out
}

/// Batched [`cache_name`] over every key of a page batch.
pub fn batch_cache_names(keys: Vec<String>) -> Vec<String> {
    keys.iter().map(|key| cache_name(key)).collect()
}

// ---------------------------------------------------------------------------
// Response slicing (TranslationResponseParser)
// ---------------------------------------------------------------------------

/// `matchingBracketIndex` on the char vector of a stripped reply.
fn matching_bracket_index(chars: &[char], start: usize) -> Option<usize> {
    if start >= chars.len() || chars[start] != '[' {
        return None;
    }
    let mut depth = 0i32;
    let mut in_string = false;
    let mut escaped = false;
    for (offset, ch) in chars[start..].iter().enumerate() {
        if in_string {
            if escaped {
                escaped = false;
            } else if *ch == '\\' {
                escaped = true;
            } else if *ch == '"' {
                in_string = false;
            }
        } else {
            match ch {
                '"' => in_string = true,
                '[' | '{' => depth += 1,
                ']' | '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return if *ch == ']' {
                            Some(start + offset)
                        } else {
                            None
                        };
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// `TranslationResponseParser.stripCodeFence`.
fn strip_code_fence(raw: &str) -> &str {
    let trimmed = raw.trim();
    let trimmed = trimmed.strip_prefix("```json").unwrap_or(trimmed);
    let trimmed = trimmed.strip_prefix("```").unwrap_or(trimmed);
    let trimmed = trimmed.strip_suffix("```").unwrap_or(trimmed);
    trimmed.trim()
}

/// Strict `array of objects` test, mirroring the translator's `isJsonArray` lambda.
fn is_json_object_array(candidate: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(candidate) else {
        return false;
    };
    match value {
        serde_json::Value::Array(items) => items.iter().all(serde_json::Value::is_object),
        _ => false,
    }
}

/// `TranslationResponseParser.extractJsonArraySlice` with the translator's predicate.
pub fn response_slice(raw: &str) -> String {
    let stripped = strip_code_fence(raw);
    let chars: Vec<char> = stripped.chars().collect();
    let mut search_from = 0usize;
    while let Some(start) = chars[search_from..].iter().position(|ch| *ch == '[') {
        let start = search_from + start;
        if let Some(end) = matching_bracket_index(&chars, start) {
            if end > start {
                let candidate: String = chars[start..=end].iter().collect();
                if is_json_object_array(&candidate) {
                    return candidate;
                }
            }
        }
        search_from = start + 1;
    }
    let start = chars.iter().position(|ch| *ch == '[');
    let end = chars.iter().rposition(|ch| *ch == ']');
    match (start, end) {
        (Some(start), Some(end)) if end > start => chars[start..=end].iter().collect(),
        _ => stripped.to_string(),
    }
}

/// Batched [`response_slice`] over every reply of a chapter.
pub fn batch_response_slices(raws: Vec<String>) -> Vec<String> {
    raws.iter().map(|raw| response_slice(raw)).collect()
}

// ---------------------------------------------------------------------------
// Chapter read filter + category ids
// ---------------------------------------------------------------------------

/// Indices the unread filter keeps, mirroring `applyFilter(unreadFilter) { !chapter.read }`.
pub fn read_indices(flags: &[DomainChapterReadFlag], read_mode: i32) -> Vec<i64> {
    flags
        .iter()
        .filter(|flag| match read_mode {
            READ_MODE_KEEP_UNREAD => !flag.read,
            READ_MODE_KEEP_READ => flag.read,
            _ => true,
        })
        .map(|flag| flag.index)
        .collect()
}

/// Batched [`read_indices`] over one chapter list.
pub fn batch_read_indices(flags: Vec<DomainChapterReadFlag>, read_mode: i32) -> Vec<i64> {
    read_indices(&flags, read_mode)
}

/// `fastFilterNot { it == UNCATEGORIZED_ID }`, order preserving.
pub fn category_ids(ids: &[i64]) -> Vec<i64> {
    ids.iter().copied().filter(|id| *id != 0).collect()
}

/// Batched [`category_ids`] over one category list.
pub fn batch_category_ids(ids: Vec<i64>) -> Vec<i64> {
    category_ids(&ids)
}

// ---------------------------------------------------------------------------
// Whole-document call
// ---------------------------------------------------------------------------

/// One crossing for the whole refresh payload.
pub fn batch_plan(request: DomainBatchRequest) -> DomainBatchResponse {
    DomainBatchResponse {
        schedule: batch_schedule(request.schedule, request.window_lower, request.window_upper),
        retries: batch_retry_delays(request.retries),
        cache_names: batch_cache_names(request.cache_keys),
        response_slices: batch_response_slices(request.raw_responses),
        read_indices: read_indices(&request.read_flags, request.read_mode),
        category_ids: category_ids(&request.category_ids),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn schedule_input(
        next_update: i64,
        time_since_latest: i32,
        computed_interval: i32,
        fetch_interval: i32,
    ) -> DomainScheduleInput {
        DomainScheduleInput {
            next_update,
            time_since_latest,
            computed_interval,
            fetch_interval,
        }
    }

    #[test]
    fn rfc_fixture_of_crc32_matches_java_util_zip() {
        assert_eq!(crc32_ieee(b""), 0);
        assert_eq!(crc32_ieee(b"123456789"), 0xCBF4_3926);
        assert_eq!(
            crc32_ieee(b"The quick brown fox jumps over the lazy dog"),
            0x414F_A339
        );
    }

    #[test]
    fn schedule_grows_the_step_but_multiplies_with_the_original_interval() {
        // `previousDay(10, 1)` in the wave-A bench: grown step 2, multiplier 1 → day 6.
        let row = schedule_row(schedule_input(0, 10, 1, 1), 1_000, 5_000);
        assert!(!row.in_window);
        assert_eq!(row.day, Some(6));
        assert_eq!(row.interval, 1);
        // 16 days at interval 2: grown 2 → cycle 8 → (8 + 1) * 2.
        assert_eq!(
            schedule_row(schedule_input(0, 16, 2, 2), 1_000, 5_000).day,
            Some(18)
        );
        // A manual (negative) interval skips the growth entirely.
        let manual = schedule_row(schedule_input(0, 9, 7, -7), 1_000, 5_000);
        assert_eq!(manual.interval, -7);
        assert_eq!(manual.day, Some(14));
    }

    #[test]
    fn schedule_keeps_next_update_inside_the_window() {
        let window = (1_000_i64, 5_000_i64);
        let kept = schedule_row(schedule_input(5_001, 10, 1, 1), window.0, window.1);
        assert!(kept.in_window);
        assert_eq!(kept.day, None);
        assert_eq!(kept.interval, 1);
        // One millisecond past `window.second + 1` recomputes.
        let recomputed = schedule_row(schedule_input(5_002, 10, 1, 1), window.0, window.1);
        assert!(!recomputed.in_window);
        assert_eq!(recomputed.day, Some(6));
        // An unusable interval cannot happen in production, documented as `None`.
        let degenerate = schedule_row(schedule_input(0, 10, 0, 0), 1_000, 5_000);
        assert_eq!(degenerate.day, None);
    }

    #[test]
    fn retry_rows_stop_on_the_last_attempt_and_prefer_retry_after() {
        let rows = batch_retry_delays(vec![
            DomainRetryAttempt {
                attempt: 0,
                jitter_ms: 0,
                retry_after_ms: None,
            },
            DomainRetryAttempt {
                attempt: 1,
                jitter_ms: 249,
                retry_after_ms: Some(900),
            },
            DomainRetryAttempt {
                attempt: 2,
                jitter_ms: 0,
                retry_after_ms: None,
            },
            DomainRetryAttempt {
                attempt: 9,
                jitter_ms: 0,
                retry_after_ms: Some(500),
            },
        ]);
        assert_eq!(rows[0].delay_ms, Some(600));
        assert_eq!(rows[1].delay_ms, Some(900));
        assert_eq!(rows[2].delay_ms, None);
        assert_eq!(rows[3].delay_ms, None);
        // The jitter is clamped like the requirement asked for 0..249.
        let clamped = retry_row(DomainRetryAttempt {
            attempt: 0,
            jitter_ms: 500,
            retry_after_ms: None,
        });
        assert_eq!(clamped.delay_ms, Some(600 + 249));
    }

    #[test]
    fn cache_names_are_bounded_and_filesystem_safe() {
        let name = cache_name(&"page/".repeat(20));
        assert_eq!(name.len(), CACHE_READABLE_PREFIX + 9);
        assert!(name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '-'));
        // Same prefix, different tail: the CRC keeps the mapping injective.
        assert_ne!(cache_name(" !"), cache_name("!("));
        assert_eq!(
            cache_name(" !"),
            format!("___{:08x}", crc32_ieee(" !".as_bytes()))
        );
        // Multi-byte input is counted in chars, exactly like Kotlin's StringBuilder.
        let wide = cache_name(&"é".repeat(60));
        assert_eq!(wide.chars().count(), CACHE_READABLE_PREFIX + 9);
    }

    #[test]
    fn response_slices_skip_prose_brackets_and_string_payloads() {
        let payload = r#"[{"id":"1","text":"hello ]"}]"#;
        assert_eq!(response_slice(payload), payload);
        assert_eq!(
            response_slice(&format!("Sure [see below]: {payload}")),
            payload
        );
        assert_eq!(response_slice(&format!("```json\n{payload}\n```")), payload);
        // Nothing parses: the widest bracket range is returned, like before.
        assert_eq!(response_slice("a [1] b"), "[1]");
        assert_eq!(response_slice("no brackets"), "no brackets");
    }

    #[test]
    fn read_modes_and_category_filter_preserve_order() {
        let flags = vec![
            DomainChapterReadFlag {
                index: 0,
                read: true,
            },
            DomainChapterReadFlag {
                index: 7,
                read: false,
            },
            DomainChapterReadFlag {
                index: 9,
                read: true,
            },
        ];
        assert_eq!(
            batch_read_indices(flags.clone(), READ_MODE_ALL),
            vec![0, 7, 9]
        );
        assert_eq!(
            batch_read_indices(flags.clone(), READ_MODE_KEEP_UNREAD),
            vec![7]
        );
        assert_eq!(batch_read_indices(flags, READ_MODE_KEEP_READ), vec![0, 9]);
        assert_eq!(batch_category_ids(vec![3, 0, 0, 5]), vec![3, 5]);
    }

    #[test]
    fn plan_answers_every_concern_in_one_record() {
        let response = batch_plan(DomainBatchRequest {
            schedule: vec![schedule_input(0, 10, 1, 1)],
            window_lower: 1_000,
            window_upper: 5_000,
            retries: vec![DomainRetryAttempt {
                attempt: 0,
                jitter_ms: 1,
                retry_after_ms: None,
            }],
            cache_keys: vec!["key".to_string()],
            raw_responses: vec![r#"[{"id":"1"}]"#.to_string()],
            read_flags: vec![DomainChapterReadFlag {
                index: 4,
                read: false,
            }],
            read_mode: READ_MODE_KEEP_UNREAD,
            category_ids: vec![2, 0],
        });
        assert_eq!(response.schedule[0].day, Some(6));
        assert_eq!(response.retries[0].delay_ms, Some(601));
        assert_eq!(response.cache_names.len(), 1);
        assert_eq!(response.response_slices[0], r#"[{"id":"1"}]"#);
        assert_eq!(response.read_indices, vec![4]);
        assert_eq!(response.category_ids, vec![2]);
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(256))]

        /// The batch answer must equal the per-item answer, element by element.
        #[test]
        fn schedule_batch_matches_per_item(
            rows in prop::collection::vec(
                (any::<i64>(), 0i32..5_000, 1i32..=28, prop_oneof![0i32..=28, -28i32..=-1]),
                0..64,
            ),
            window_lower in any::<i64>(),
        ) {
            let inputs: Vec<DomainScheduleInput> = rows
                .into_iter()
                .map(|(next_update, since, computed, manual)| {
                    schedule_input(next_update, since, computed, manual)
                })
                .collect();
            let upper = window_lower.saturating_add(86_400_000);
            let batched = batch_schedule(inputs.clone(), window_lower, upper);
            let per_item: Vec<DomainScheduleOutput> = inputs
                .into_iter()
                .map(|input| schedule_row(input, window_lower, upper))
                .collect();
            prop_assert_eq!(batched, per_item);
        }

        #[test]
        fn retry_batch_matches_per_item(
            rows in prop::collection::vec((0i32..8, any::<i32>(), prop::option::of(500i64..10_000)), 0..32),
        ) {
            let attempts: Vec<DomainRetryAttempt> = rows
                .into_iter()
                .map(|(attempt, jitter_ms, retry_after_ms)| DomainRetryAttempt {
                    attempt,
                    jitter_ms,
                    retry_after_ms,
                })
                .collect();
            let batched = batch_retry_delays(attempts.clone());
            let per_item: Vec<DomainRetryDelay> =
                attempts.into_iter().map(retry_row).collect();
            prop_assert_eq!(batched, per_item);
        }

        #[test]
        fn cache_batch_matches_per_item(keys in prop::collection::vec("\\PC*", 0..64)) {
            let batched = batch_cache_names(keys.clone());
            let per_item: Vec<String> = keys.iter().map(|key| cache_name(key)).collect();
            prop_assert_eq!(batched, per_item);
        }

        #[test]
        fn slice_batch_matches_per_item(raws in prop::collection::vec(".{0,120}", 0..32)) {
            let batched = batch_response_slices(raws.clone());
            let per_item: Vec<String> = raws.iter().map(|raw| response_slice(raw)).collect();
            prop_assert_eq!(batched, per_item);
        }

        #[test]
        fn plan_matches_the_individual_batches(
            schedule in prop::collection::vec(
                (any::<i64>(), 0i32..5_000, 1i32..=28, prop_oneof![0i32..=28, -28i32..=-1]),
                0..32,
            ),
            retries in prop::collection::vec(
                (0i32..8, any::<i32>(), prop::option::of(500i64..10_000)),
                0..16,
            ),
            keys in prop::collection::vec("\\PC*", 0..16),
            raws in prop::collection::vec(".{0,120}", 0..8),
            flags in prop::collection::vec((any::<i64>(), any::<bool>()), 0..64),
            mode in 0i32..3,
            ids in prop::collection::vec(-8i64..8, 0..32),
        ) {
            let request = DomainBatchRequest {
                schedule: schedule
                    .into_iter()
                    .map(|(next_update, since, computed, manual)| {
                        schedule_input(next_update, since, computed, manual)
                    })
                    .collect(),
                window_lower: 1_000,
                window_upper: 5_000,
                retries: retries
                    .into_iter()
                    .map(|(attempt, jitter_ms, retry_after_ms)| DomainRetryAttempt {
                        attempt,
                        jitter_ms,
                        retry_after_ms,
                    })
                    .collect(),
                cache_keys: keys,
                raw_responses: raws,
                read_flags: flags
                    .into_iter()
                    .map(|(index, read)| DomainChapterReadFlag { index, read })
                    .collect(),
                read_mode: mode,
                category_ids: ids,
            };
            let plan = batch_plan(request.clone());
            prop_assert_eq!(
                plan.schedule,
                batch_schedule(request.schedule, request.window_lower, request.window_upper)
            );
            prop_assert_eq!(plan.retries, batch_retry_delays(request.retries));
            prop_assert_eq!(plan.cache_names, batch_cache_names(request.cache_keys));
            prop_assert_eq!(
                plan.response_slices,
                batch_response_slices(request.raw_responses)
            );
            prop_assert_eq!(
                plan.read_indices,
                batch_read_indices(request.read_flags, request.read_mode)
            );
            prop_assert_eq!(plan.category_ids, batch_category_ids(request.category_ids));
        }

        #[test]
        fn read_and_category_batches_match_per_item(
            flags in prop::collection::vec((any::<i64>(), any::<bool>()), 0..256),
            mode in 0i32..3,
            ids in prop::collection::vec(-8i64..8, 0..128),
        ) {
            let flags: Vec<DomainChapterReadFlag> = flags
                .into_iter()
                .map(|(index, read)| DomainChapterReadFlag { index, read })
                .collect();
            prop_assert_eq!(
                batch_read_indices(flags.clone(), mode),
                read_indices(&flags, mode)
            );
            prop_assert_eq!(batch_category_ids(ids.clone()), category_ids(&ids));
        }
    }
}

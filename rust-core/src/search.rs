use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct SearchCandidate {
    pub id: String,
    pub title: String,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct RankedCandidate {
    pub id: String,
    pub title: String,
    pub score: f64,
    pub input_index: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct RecommendationCount {
    pub url: String,
    pub count: u64,
    pub first_index: u64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct ReadDay {
    pub epoch_day: i64,
    pub chapter_count: i64,
    pub duration_seconds: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct ReadingStats {
    pub total_chapters: i64,
    pub total_duration_seconds: i64,
    pub active_days: i64,
    pub current_streak_days: i64,
    pub longest_streak_days: i64,
    pub average_chapters_per_active_day: f64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct LibraryChapterCount {
    pub total: i64,
    pub read: i64,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct LibraryChapterStats {
    pub total: i64,
    pub read: i64,
    pub unread: i64,
}

/// Canonical query normalization: replace typographic punctuation, then trim edge
/// separators. Applying it more than once produces the same string.
#[uniffi::export]
pub fn normalize_search_text(input: String) -> String {
    // Fast path: pure ASCII needs zero typography replacement passes.
    if input.is_ascii() {
        let trimmed = input.trim_matches(is_edge_trim_char);
        return if trimmed.len() == input.len() {
            input
        } else {
            trimmed.to_owned()
        };
    }
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '’' | '‘' => out.push('\''),
            '“' | '”' => out.push('"'),
            '–' | '—' => out.push('-'),
            '…' => out.push_str("..."),
            _ => out.push(ch),
        }
    }
    let trimmed = out.trim_matches(is_edge_trim_char);
    if trimmed.len() == out.len() {
        out
    } else {
        trimmed.to_owned()
    }
}

fn is_edge_trim_char(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '-' | '_' | ',' | ':')
}

/// Batch form of [`normalize_search_text`]: the whole candidate list crosses the
/// bridge once and every entry is normalized in the same call.
#[uniffi::export]
pub fn normalize_search_texts(inputs: Vec<String>) -> Vec<String> {
    inputs.into_iter().map(normalize_search_text).collect()
}

/// One query of a smart search together with every candidate title that query
/// returned, so a whole multi-query search fits in a single batch call.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize, uniffi::Record)]
pub struct SmartSearchQuery {
    pub query: String,
    pub titles: Vec<String>,
}

/// Scratch buffers shared by every query and candidate of one batch, so the
/// batch does not allocate two vectors per compared pair.
#[derive(Default)]
struct ScoreScratch {
    query: Vec<u16>,
    title: Vec<u16>,
    previous: Vec<usize>,
    current: Vec<usize>,
}

/// Batch title scoring for smart search: one call scores every candidate title of
/// one query and returns the scores in input order.
///
/// Parity contract with `BaseSmartSearchEngine` (Kotlin `NormalizedLevenshtein`
/// over `CharSequence`): the edit distance walks UTF-16 code units and is case
/// sensitive, and the score is `1 - distance / max(length_a, length_b)`. The
/// caller keeps its own threshold filter and first-max tie-breaking, because the
/// scores are returned unsorted and aligned with `titles`.
#[uniffi::export]
pub fn score_title_similarities(query: String, titles: Vec<String>) -> Vec<f64> {
    let mut scratch = ScoreScratch::default();
    let mut scores = Vec::new();
    score_titles_into(&mut scratch, &query, &titles, &mut scores);
    scores
}

/// Batch form of [`score_title_similarities`] for a whole smart search: every
/// query and all of its candidate titles cross the bridge once, and the score
/// lists come back aligned with `queries`.
///
/// A `Vec<SmartSearchQuery>` (instead of two parallel `Vec`s) keeps the pairing
/// structural: a caller cannot hand over a query without its titles.
#[uniffi::export]
pub fn score_title_similarities_multi(queries: Vec<SmartSearchQuery>) -> Vec<Vec<f64>> {
    let mut scratch = ScoreScratch::default();
    queries
        .into_iter()
        .map(|SmartSearchQuery { query, titles }| {
            let mut scores = Vec::new();
            score_titles_into(&mut scratch, &query, &titles, &mut scores);
            scores
        })
        .collect()
}

fn score_titles_into(
    scratch: &mut ScoreScratch,
    query: &str,
    titles: &[String],
    scores: &mut Vec<f64>,
) {
    scratch.query.clear();
    scratch.query.extend(query.encode_utf16());
    scores.clear();
    scores.reserve(titles.len());
    for title in titles {
        scratch.title.clear();
        scratch.title.extend(title.encode_utf16());
        scores.push(normalized_levenshtein_utf16(
            &scratch.query,
            &scratch.title,
            &mut scratch.previous,
            &mut scratch.current,
        ));
    }
}

/// Myers' bit-parallel Levenshtein distance for patterns of length 1..=64.
/// Runs in O(text.len()) bit operations with zero heap allocations.
fn myers_levenshtein_u32(pattern: &[u32], text: &[u32]) -> usize {
    let m = pattern.len();
    debug_assert!((1..=64).contains(&m));

    // Fast ASCII lookup table + tiny fallback table for non-ASCII symbols.
    let mut ascii_peq = [0u64; 128];
    let mut extra_keys = [0u32; 64];
    let mut extra_masks = [0u64; 64];
    let mut extra_len = 0usize;

    for (i, &sym) in pattern.iter().enumerate() {
        let bit = 1u64 << i;
        if sym < 128 {
            ascii_peq[sym as usize] |= bit;
        } else {
            let mut found = false;
            for k in 0..extra_len {
                if extra_keys[k] == sym {
                    extra_masks[k] |= bit;
                    found = true;
                    break;
                }
            }
            if !found {
                extra_keys[extra_len] = sym;
                extra_masks[extra_len] = bit;
                extra_len += 1;
            }
        }
    }

    let mut pv = !0u64;
    let mut mv = 0u64;
    let mut score = m;
    let high_bit = 1u64 << (m - 1);

    for &sym in text {
        let eq = if sym < 128 {
            ascii_peq[sym as usize]
        } else {
            let mut mask = 0u64;
            for k in 0..extra_len {
                if extra_keys[k] == sym {
                    mask = extra_masks[k];
                    break;
                }
            }
            mask
        };
        let xv = eq | mv;
        let xh = (((eq & pv).wrapping_add(pv)) ^ pv) | eq;
        let mut ph = mv | !(xh | pv);
        let mut mh = pv & xh;

        if (ph & high_bit) != 0 {
            score += 1;
        } else if (mh & high_bit) != 0 {
            score -= 1;
        }

        ph = (ph << 1) | 1;
        mh <<= 1;
        pv = mh | !(xv | ph);
        mv = ph & xv;
    }

    score
}

fn myers_levenshtein_u16(pattern: &[u16], text: &[u16]) -> usize {
    let m = pattern.len();
    debug_assert!((1..=64).contains(&m));

    let mut ascii_peq = [0u64; 128];
    let mut extra_keys = [0u16; 64];
    let mut extra_masks = [0u64; 64];
    let mut extra_len = 0usize;

    for (i, &sym) in pattern.iter().enumerate() {
        let bit = 1u64 << i;
        if sym < 128 {
            ascii_peq[sym as usize] |= bit;
        } else {
            let mut found = false;
            for k in 0..extra_len {
                if extra_keys[k] == sym {
                    extra_masks[k] |= bit;
                    found = true;
                    break;
                }
            }
            if !found {
                extra_keys[extra_len] = sym;
                extra_masks[extra_len] = bit;
                extra_len += 1;
            }
        }
    }

    let mut pv = !0u64;
    let mut mv = 0u64;
    let mut score = m;
    let high_bit = 1u64 << (m - 1);

    for &sym in text {
        let eq = if sym < 128 {
            ascii_peq[sym as usize]
        } else {
            let mut mask = 0u64;
            for k in 0..extra_len {
                if extra_keys[k] == sym {
                    mask = extra_masks[k];
                    break;
                }
            }
            mask
        };
        let xv = eq | mv;
        let xh = (((eq & pv).wrapping_add(pv)) ^ pv) | eq;
        let mut ph = mv | !(xh | pv);
        let mut mh = pv & xh;

        if (ph & high_bit) != 0 {
            score += 1;
        } else if (mh & high_bit) != 0 {
            score -= 1;
        }

        ph = (ph << 1) | 1;
        mh <<= 1;
        pv = mh | !(xv | ph);
        mv = ph & xv;
    }

    score
}

fn normalize_lower_chars_into(input: &str, out: &mut Vec<u32>) {
    out.clear();
    if input.is_ascii() {
        let trimmed = input.trim_matches(is_edge_trim_char);
        out.extend(trimmed.bytes().map(|b| b.to_ascii_lowercase() as u32));
        return;
    }
    let norm = normalize_search_text(input.to_owned()).to_lowercase();
    out.extend(norm.chars().map(|c| c as u32));
}

/// Rank candidates by normalized Levenshtein similarity, preserving input order for ties.
///
/// Uses O(1) length-difference upper-bound pruning, Myers' bit-parallel O(N)
/// Levenshtein for patterns <= 64 chars, and reusable scratch buffers.
#[uniffi::export]
pub fn rank_search_candidates(
    query: String,
    candidates: Vec<SearchCandidate>,
    minimum_score: f64,
) -> Vec<RankedCandidate> {
    let minimum_score = if minimum_score.is_finite() {
        minimum_score.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut query_chars = Vec::with_capacity(query.len());
    normalize_lower_chars_into(&query, &mut query_chars);

    let mut cand_chars = Vec::with_capacity(64);
    let mut previous = Vec::new();
    let mut current = Vec::new();

    let mut ranked: Vec<RankedCandidate> = Vec::new();
    for (index, candidate) in candidates.into_iter().enumerate() {
        normalize_lower_chars_into(&candidate.title, &mut cand_chars);
        let longest = query_chars.len().max(cand_chars.len());
        let score = if longest == 0 {
            1.0
        } else {
            // O(1) upper bound: edit distance >= |len_a - len_b|.
            let len_diff = query_chars.len().abs_diff(cand_chars.len());
            let max_possible = 1.0 - len_diff as f64 / longest as f64;
            if max_possible < minimum_score {
                continue;
            }
            let dist = if query_chars.is_empty() {
                cand_chars.len()
            } else if cand_chars.is_empty() {
                query_chars.len()
            } else if query_chars.len() <= 64 {
                myers_levenshtein_u32(&query_chars, &cand_chars)
            } else if cand_chars.len() <= 64 {
                myers_levenshtein_u32(&cand_chars, &query_chars)
            } else {
                dp_levenshtein_u32(&query_chars, &cand_chars, &mut previous, &mut current)
            };
            1.0 - dist as f64 / longest as f64
        };

        if score >= minimum_score {
            ranked.push(RankedCandidate {
                id: candidate.id,
                title: candidate.title,
                score,
                input_index: index as u64,
            });
        }
    }

    ranked.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.input_index.cmp(&right.input_index))
    });
    ranked
}

fn dp_levenshtein_u32(
    left: &[u32],
    right: &[u32],
    previous: &mut Vec<usize>,
    current: &mut Vec<usize>,
) -> usize {
    previous.clear();
    previous.extend(0..=right.len());
    current.clear();
    current.resize(right.len() + 1, 0);
    for (left_index, &left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, &right_char) in right.iter().enumerate() {
            let substitution_cost = usize::from(left_char != right_char);
            current[right_index + 1] = (previous[right_index + 1] + 1)
                .min(current[right_index] + 1)
                .min(previous[right_index] + substitution_cost);
        }
        std::mem::swap(previous, current);
    }
    previous[right.len()]
}

/// Same normalized distance as [`normalized_levenshtein`], over UTF-16 code
/// units (the unit Kotlin's `CharSequence` indexing sees). Uses Myers'
/// bit-parallel O(N) algorithm for patterns <= 64 units and reusable DP rows
/// for longer strings.
fn normalized_levenshtein_utf16(
    left: &[u16],
    right: &[u16],
    previous: &mut Vec<usize>,
    current: &mut Vec<usize>,
) -> f64 {
    let longest = left.len().max(right.len());
    if longest == 0 {
        return 1.0;
    }
    if left.is_empty() || right.is_empty() {
        return 0.0;
    }
    if left.len() <= 64 {
        let dist = myers_levenshtein_u16(left, right);
        return 1.0 - dist as f64 / longest as f64;
    }
    if right.len() <= 64 {
        let dist = myers_levenshtein_u16(right, left);
        return 1.0 - dist as f64 / longest as f64;
    }

    previous.clear();
    previous.extend(0..=right.len());
    current.clear();
    current.resize(right.len() + 1, 0);
    for (left_index, left_unit) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_unit) in right.iter().enumerate() {
            let substitution_cost = usize::from(left_unit != right_unit);
            current[right_index + 1] = (previous[right_index + 1] + 1)
                .min(current[right_index] + 1)
                .min(previous[right_index] + substitution_cost);
        }
        std::mem::swap(previous, current);
    }
    1.0 - previous[right.len()] as f64 / longest as f64
}

/// Count recommendation occurrences per URL and keep stable first-seen ordering on
/// ties. `first_index` is the position of the first occurrence in the input list, so
/// a caller resolves the `SManga` instance by index instead of rescanning the list.
#[uniffi::export]
pub fn rank_recommendation_urls(urls: Vec<String>) -> Vec<RecommendationCount> {
    count_recommendation_urls(urls)
}

/// Batch form of [`rank_recommendation_urls`]: every recommendation source of one
/// search crosses the bridge in a single call and keeps its own ranking.
#[uniffi::export]
pub fn rank_recommendation_urls_multi(
    url_lists: Vec<Vec<String>>,
) -> Vec<Vec<RecommendationCount>> {
    url_lists
        .into_iter()
        .map(count_recommendation_urls)
        .collect()
}

fn count_recommendation_urls(urls: Vec<String>) -> Vec<RecommendationCount> {
    let mut by_url: HashMap<String, (u64, u64)> = HashMap::with_capacity(urls.len());
    for (index, url) in urls.into_iter().enumerate() {
        let entry = by_url.entry(url).or_insert((0, index as u64));
        entry.0 = entry.0.saturating_add(1);
    }
    let mut ranked: Vec<RecommendationCount> = by_url
        .into_iter()
        .map(|(url, (count, first_index))| RecommendationCount {
            url,
            count,
            first_index,
        })
        .collect();
    // Total order: `count` desc then `first_index` asc, and `first_index` is unique,
    // so the hash map's iteration order never leaks into the result.
    ranked.sort_by(|left, right| {
        right
            .count
            .cmp(&left.count)
            .then_with(|| left.first_index.cmp(&right.first_index))
    });
    ranked
}

/// Aggregate per-title chapter counts without database or UI dependencies.
#[uniffi::export]
pub fn aggregate_library_chapters(rows: Vec<LibraryChapterCount>) -> LibraryChapterStats {
    let (total, read) = rows.into_iter().fold((0i64, 0i64), |(total, read), row| {
        (
            total.saturating_add(row.total),
            read.saturating_add(row.read),
        )
    });
    LibraryChapterStats {
        total,
        read,
        unread: total.saturating_sub(read),
    }
}

/// Aggregate history rows by UTC epoch day and compute active-day/streak statistics.
#[uniffi::export]
pub fn aggregate_reading_stats(days: Vec<ReadDay>, today_epoch_day: i64) -> ReadingStats {
    let mut grouped: BTreeMap<i64, (i64, i64)> = BTreeMap::new();
    for day in days {
        let totals = grouped.entry(day.epoch_day).or_default();
        totals.0 = totals.0.saturating_add(day.chapter_count);
        totals.1 = totals.1.saturating_add(day.duration_seconds);
    }

    let active: Vec<i64> = grouped
        .iter()
        .filter_map(|(epoch_day, (chapters, seconds))| {
            (*chapters > 0 || *seconds > 0).then_some(*epoch_day)
        })
        .collect();
    let total_chapters = grouped
        .values()
        .fold(0i64, |total, (chapters, _)| total.saturating_add(*chapters));
    let total_duration_seconds = grouped
        .values()
        .fold(0i64, |total, (_, seconds)| total.saturating_add(*seconds));

    let mut longest_streak_days = 0i64;
    let mut current_streak_days = 0i64;
    let mut previous: Option<i64> = None;
    let mut streak = 0i64;
    for epoch_day in &active {
        streak = if previous.is_some_and(|day| day.checked_add(1) == Some(*epoch_day)) {
            streak.saturating_add(1)
        } else {
            1
        };
        longest_streak_days = longest_streak_days.max(streak);
        if *epoch_day == today_epoch_day || *epoch_day == today_epoch_day.saturating_sub(1) {
            current_streak_days = streak;
        }
        previous = Some(*epoch_day);
    }

    let active_days = active.len() as i64;
    let average_chapters_per_active_day = if active_days == 0 {
        0.0
    } else {
        total_chapters as f64 / active_days as f64
    };
    ReadingStats {
        total_chapters,
        total_duration_seconds,
        active_days,
        current_streak_days,
        longest_streak_days,
        average_chapters_per_active_day,
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::{
        aggregate_library_chapters, aggregate_reading_stats, normalize_search_text,
        normalize_search_texts, rank_recommendation_urls, rank_recommendation_urls_multi,
        rank_search_candidates, score_title_similarities, score_title_similarities_multi,
        LibraryChapterCount, ReadDay, RecommendationCount, SearchCandidate, SmartSearchQuery,
    };

    /// Reference implementation of Kotlin's `NormalizedLevenshtein` semantics, kept
    /// in the test module only so the batch scorer is checked against something that
    /// does not share its code path.
    fn reference_similarity(query: &str, title: &str) -> f64 {
        let left: Vec<u16> = query.encode_utf16().collect();
        let right: Vec<u16> = title.encode_utf16().collect();
        let longest = left.len().max(right.len());
        if longest == 0 {
            return 1.0;
        }
        let mut previous: Vec<usize> = (0..=right.len()).collect();
        let mut current = vec![0usize; right.len() + 1];
        for (i, a) in left.iter().enumerate() {
            current[0] = i + 1;
            for (j, b) in right.iter().enumerate() {
                let cost = usize::from(a != b);
                current[j + 1] = (previous[j + 1] + 1)
                    .min(current[j] + 1)
                    .min(previous[j] + cost);
            }
            std::mem::swap(&mut previous, &mut current);
        }
        1.0 - previous[right.len()] as f64 / longest as f64
    }

    proptest! {
        #[test]
        fn batch_normalization_matches_per_item(inputs in prop::collection::vec(any::<String>(), 0..64)) {
            let batch = normalize_search_texts(inputs.clone());
            let per_item = inputs
                .iter()
                .map(|input| normalize_search_text(input.clone()))
                .collect::<Vec<_>>();
            prop_assert_eq!(&batch, &per_item);
        }

        #[test]
        fn batch_scores_match_per_item_and_reference(
            query in "[a-zA-Z0-9 \u{2013}\u{2026}]{0,24}",
            titles in prop::collection::vec("[a-zA-Z0-9 \u{2013}\u{2026}\u{4e00}\u{3042}]{0,32}", 0..64),
        ) {
            let batch = score_title_similarities(query.clone(), titles.clone());
            prop_assert_eq!(batch.len(), titles.len());
            for (score, title) in batch.iter().zip(titles.iter()) {
                // Batch keeps input order and equals an independent implementation of
                // the Kotlin `NormalizedLevenshtein` contract over UTF-16 code units.
                prop_assert!((score - reference_similarity(&query, title)).abs() < 1e-12);
                prop_assert!((0.0..=1.0).contains(score));
            }
            // Re-asking for a single title returns the same value as the batch entry.
            for (index, title) in titles.iter().enumerate() {
                let single = score_title_similarities(query.clone(), vec![title.clone()]);
                prop_assert_eq!(single[0], batch[index]);
            }
        }

        #[test]
        fn batch_multi_scores_match_single_query_calls(
            queries in prop::collection::vec("[a-zA-Z0-9 \\u{2013}\\u{2026}\\u{4e00}\\u{3042}]{0,24}", 0..6),
            title_lists in prop::collection::vec(
                prop::collection::vec("[a-zA-Z0-9 \\u{2013}\\u{2026}\\u{4e00}\\u{3042}]{0,32}", 0..48),
                0..6,
            ),
        ) {
            // The whole multi-query search in one call must equal one call per query,
            // so the shared scratch buffers cannot leak a previous query's result into
            // the next one.
            let batch_input = queries
                .iter()
                .zip(title_lists.iter())
                .map(|(query, titles)| SmartSearchQuery {
                    query: query.clone(),
                    titles: titles.clone(),
                })
                .collect::<Vec<_>>();
            let batch = score_title_similarities_multi(batch_input.clone());
            prop_assert_eq!(batch.len(), batch_input.len());
            for (scores, SmartSearchQuery { query, titles }) in batch.iter().zip(batch_input.iter()) {
                prop_assert_eq!(scores, &score_title_similarities(query.clone(), titles.clone()));
                prop_assert_eq!(scores.len(), titles.len());
            }
        }

        #[test]
        fn scoring_is_case_sensitive_and_normalization_free(
            a in "[a-zA-Z]{1,8}",
            b in "[a-zA-Z]{1,8}",
        ) {
            let upper = score_title_similarities(a.clone(), vec![b.to_uppercase()])[0];
            let lower = score_title_similarities(a.clone(), vec![b.to_lowercase()])[0];
            if b.to_uppercase() != b.to_lowercase() {
                // `NormalizedLevenshtein` in `BaseSmartSearchEngine` does not fold case:
                // the caller decides on lowering, so the kernel must not do it.
                prop_assert!((upper - reference_similarity(&a, &b.to_uppercase())).abs() < 1e-12);
                prop_assert!((lower - reference_similarity(&a, &b.to_lowercase())).abs() < 1e-12);
            }
        }

        #[test]
        fn batch_multi_ranking_matches_per_list(
            lists in prop::collection::vec(prop::collection::vec("[a-z]{1,8}", 0..48), 0..8),
        ) {
            let batch = rank_recommendation_urls_multi(lists.clone());
            let per_list = lists
                .iter()
                .map(|urls| rank_recommendation_urls(urls.clone()))
                .collect::<Vec<Vec<RecommendationCount>>>();
            prop_assert_eq!(&batch, &per_list);
        }

        #[test]
        fn normalization_is_idempotent(input in any::<String>()) {
            let once = normalize_search_text(input);
            prop_assert_eq!(normalize_search_text(once.clone()), once);
        }

        #[test]
        fn ranking_is_deterministic_and_stable(titles in prop::collection::vec("[a-zA-Z0-9 ]{0,24}", 0..64)) {
            let candidates = titles.iter().enumerate().map(|(index, title)| SearchCandidate {
                id: index.to_string(),
                title: title.clone(),
            }).collect::<Vec<_>>();
            let ranked = rank_search_candidates("comic".into(), candidates.clone(), 0.0);
            prop_assert_eq!(&ranked, &rank_search_candidates("comic".into(), candidates, 0.0));
            let ordered = ranked.windows(2).all(|pair| {
                pair[0].score > pair[1].score ||
                    (pair[0].score == pair[1].score && pair[0].input_index < pair[1].input_index)
            });
            prop_assert!(ordered);
        }

        #[test]
        fn reading_aggregation_is_consistent(
            rows in prop::collection::vec((-30i64..=30, 0i64..=100, 0i64..=1000), 0..128),
            today in -30i64..=30,
        ) {
            let days = rows.iter().map(|(epoch_day, chapter_count, duration_seconds)| ReadDay {
                epoch_day: *epoch_day,
                chapter_count: *chapter_count,
                duration_seconds: *duration_seconds,
            }).collect::<Vec<_>>();
            let expected_total = rows.iter().map(|(_, count, _)| count).sum::<i64>();
            let stats = aggregate_reading_stats(days, today);
            prop_assert_eq!(stats.total_chapters, expected_total);
            let active = |day| rows.iter().any(|&(d, c, s)| d == day && (c > 0 || s > 0));
            let end = if active(today) { today } else { today - 1 };
            let expected_streak = (-30..=end).rev().take_while(|&day| active(day)).count();
            prop_assert_eq!(stats.current_streak_days, expected_streak as i64);
            prop_assert_eq!(stats.total_duration_seconds, rows.iter().map(|r| r.2).sum::<i64>());
            prop_assert!(stats.current_streak_days <= stats.longest_streak_days);
            prop_assert!(stats.longest_streak_days <= stats.active_days);
            if stats.active_days == 0 {
                prop_assert_eq!(stats.average_chapters_per_active_day, 0.0);
            } else {
                prop_assert!((stats.average_chapters_per_active_day - expected_total as f64 / stats.active_days as f64).abs() < 1e-10);
            }
        }

        #[test]
        fn recommendation_counts_preserve_total_occurrences(urls in prop::collection::vec("[a-z]{1,8}", 0..128)) {
            let ranked = rank_recommendation_urls(urls.clone());
            prop_assert_eq!(ranked.iter().map(|row| row.count).sum::<u64>(), urls.len() as u64);
            prop_assert!(ranked.windows(2).all(|pair| {
                pair[0].count > pair[1].count ||
                    (pair[0].count == pair[1].count && pair[0].first_index < pair[1].first_index)
            }), "recommendations must be stable");
        }

        #[test]
        fn chapter_aggregation_sums_each_side(
            rows in prop::collection::vec((0i64..=100, 0i64..=100), 0..128),
        ) {
            let total: i64 = rows.iter().map(|(total, _)| total).sum();
            let read: i64 = rows.iter().map(|(_, read)| read).sum();
            let stats = aggregate_library_chapters(rows.into_iter().map(|(total, read)| LibraryChapterCount { total, read }).collect());
            prop_assert_eq!(stats.unread + stats.read, stats.total);
            prop_assert_eq!(stats.total, total);
            prop_assert_eq!(stats.read, read);
            prop_assert_eq!(stats.unread, total - read);
        }
    }

    #[test]
    fn normalization_maps_punctuation_and_trims_canonical_separators() {
        assert_eq!(normalize_search_text("  – Manga…  ".into()), "Manga...");
        assert_eq!(normalize_search_text("‘Title’".into()), "'Title'");
    }

    #[test]
    fn ranking_keeps_input_order_for_equal_scores() {
        let candidates = vec![
            SearchCandidate {
                id: "first".into(),
                title: "same".into(),
            },
            SearchCandidate {
                id: "second".into(),
                title: "same".into(),
            },
        ];
        let ranked = rank_search_candidates("same".into(), candidates, 0.0);
        assert_eq!(
            ranked
                .iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>(),
            ["first", "second"]
        );
    }

    #[test]
    fn recommendation_ranking_counts_duplicates_and_stably_breaks_ties() {
        let ranked = rank_recommendation_urls(["a", "b", "a", "c", "b"].map(str::to_string).into());
        assert_eq!(
            ranked
                .iter()
                .map(|row| row.url.as_str())
                .collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(
            ranked.iter().map(|row| row.count).collect::<Vec<_>>(),
            [2, 2, 1]
        );
    }

    #[test]
    fn library_chapter_stats_sum_counts() {
        let stats = aggregate_library_chapters(vec![
            LibraryChapterCount { total: 10, read: 3 },
            LibraryChapterCount { total: 4, read: 2 },
        ]);
        assert_eq!(stats.total, 14);
        assert_eq!(stats.read, 5);
        assert_eq!(stats.unread, 9);
    }

    #[test]
    fn current_streak_ignores_future_days() {
        let days = [9, 10, 11].map(|epoch_day| ReadDay {
            epoch_day,
            chapter_count: 1,
            duration_seconds: 0,
        });
        let stats = aggregate_reading_stats(days.into(), 10);
        assert_eq!(stats.current_streak_days, 2);
        assert_eq!(stats.longest_streak_days, 3);
        assert_eq!(stats.total_chapters, 3);
    }

    #[test]
    fn reading_aggregation_sums_duplicate_dates_and_computes_streaks() {
        let stats = aggregate_reading_stats(
            vec![
                ReadDay {
                    epoch_day: 10,
                    chapter_count: 1,
                    duration_seconds: 30,
                },
                ReadDay {
                    epoch_day: 10,
                    chapter_count: 2,
                    duration_seconds: 60,
                },
                ReadDay {
                    epoch_day: 11,
                    chapter_count: 1,
                    duration_seconds: 45,
                },
                ReadDay {
                    epoch_day: 13,
                    chapter_count: 1,
                    duration_seconds: 15,
                },
            ],
            13,
        );
        assert_eq!(stats.total_chapters, 5);
        assert_eq!(stats.active_days, 3);
        assert_eq!(stats.current_streak_days, 1);
        assert_eq!(stats.longest_streak_days, 2);
        assert_eq!(stats.total_duration_seconds, 150);
        assert!((stats.average_chapters_per_active_day - 5.0 / 3.0).abs() < 1e-10);
    }
}

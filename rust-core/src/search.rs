use std::collections::BTreeMap;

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
    let replaced = input
        .replace(['’', '‘'], "'")
        .replace(['“', '”'], "\"")
        .replace(['–', '—'], "-")
        .replace('…', "...");
    replaced.trim_matches(is_edge_trim_char).to_owned()
}

fn is_edge_trim_char(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '-' | '_' | ',' | ':')
}

/// Rank candidates by normalized Levenshtein similarity, preserving input order for ties.
#[uniffi::export]
pub fn rank_search_candidates(
    query: String,
    candidates: Vec<SearchCandidate>,
    minimum_score: f64,
) -> Vec<RankedCandidate> {
    let normalized_query = normalize_search_text(query).to_lowercase();
    let minimum_score = if minimum_score.is_finite() {
        minimum_score.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let mut ranked: Vec<RankedCandidate> = candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            let score = normalized_levenshtein(
                &normalized_query,
                &normalize_search_text(candidate.title.clone()).to_lowercase(),
            );
            (score >= minimum_score).then_some(RankedCandidate {
                id: candidate.id,
                title: candidate.title,
                score,
                input_index: index as u64,
            })
        })
        .collect();
    ranked.sort_by(|left, right| {
        right
            .score
            .total_cmp(&left.score)
            .then_with(|| left.input_index.cmp(&right.input_index))
    });
    ranked
}

fn normalized_levenshtein(left: &str, right: &str) -> f64 {
    let left: Vec<char> = left.chars().collect();
    let right: Vec<char> = right.chars().collect();
    let longest = left.len().max(right.len());
    if longest == 0 {
        return 1.0;
    }

    let mut previous: Vec<usize> = (0..=right.len()).collect();
    let mut current = vec![0; right.len() + 1];
    for (left_index, left_char) in left.iter().enumerate() {
        current[0] = left_index + 1;
        for (right_index, right_char) in right.iter().enumerate() {
            let substitution_cost = usize::from(left_char != right_char);
            current[right_index + 1] = (previous[right_index + 1] + 1)
                .min(current[right_index] + 1)
                .min(previous[right_index] + substitution_cost);
        }
        std::mem::swap(&mut previous, &mut current);
    }
    1.0 - previous[right.len()] as f64 / longest as f64
}

/// Count recommendation occurrences per URL and keep stable first-seen ordering on ties.
#[uniffi::export]
pub fn rank_recommendation_urls(urls: Vec<String>) -> Vec<RecommendationCount> {
    let mut by_url: BTreeMap<String, (u64, u64)> = BTreeMap::new();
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
        rank_recommendation_urls, rank_search_candidates, LibraryChapterCount, ReadDay,
        SearchCandidate,
    };

    proptest! {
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

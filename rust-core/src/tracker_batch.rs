//! KMK --> tracker sector (rustwave2): batch status mapping for all trackers.
//!
//! Mirrors `TrackStatus.parseTrackerStatus` (tracker id + stored status ->
//! unified TrackStatus int, -1 for Kotlin null), AniList `ALUserManga.toTrackStatus`
//! (API string -> stored status, -1 for unknown where Kotlin throws), and
//! MyAnimeList `parseMangaItem` status (API string + is_rereading -> stored status).
//! HTTP/OAuth/DTO decoding stays Kotlin; this is the pure mapping core, batched so a
//! whole library of tracks crosses UniFFI once.

/// Unified TrackStatus ints (TrackStatus.kt): READING 1, REPEATING 2,
/// PLAN_TO_READ 3, PAUSED 4, COMPLETED 5, DROPPED 6, OTHER 7.
pub const NULL_STATUS: i64 = -1;

fn unified(tracker_id: i64, status: i64) -> i64 {
    match tracker_id {
        // MdList (60): FollowStatus.fromLong, unknown -> UNFOLLOWED -> null.
        60 => match status {
            1 => 1,
            2 => 5,
            3 => 4,
            4 => 3,
            5 => 6,
            6 => 2,
            _ => NULL_STATUS,
        },
        // MyAnimeList (1): 1/2/3/4/6/7.
        1 => match status {
            1 => 1,
            2 => 5,
            3 => 4,
            4 => 6,
            6 => 3,
            7 => 2,
            _ => NULL_STATUS,
        },
        // AniList (2) and Shikimori (4): 1..6 same layout.
        2 | 4 => match status {
            1 => 1,
            2 => 5,
            3 => 4,
            4 => 6,
            5 => 3,
            6 => 2,
            _ => NULL_STATUS,
        },
        // Kitsu (3): no rereading.
        3 => match status {
            1 => 1,
            2 => 5,
            3 => 4,
            4 => 6,
            5 => 3,
            _ => NULL_STATUS,
        },
        // Bangumi (5): PLAN 1, COMPLETED 2, READING 3, ON_HOLD 4, DROPPED 5;
        // unknown falls back to READING in Kotlin.
        5 => match status {
            1 => 3,
            2 => 5,
            3 => 1,
            4 => 4,
            5 => 6,
            _ => 1,
        },
        // Komga (6): UNREAD 1 -> null, READING 2, COMPLETED 3.
        6 => match status {
            2 => 1,
            3 => 5,
            _ => NULL_STATUS,
        },
        // MangaUpdates (7): READING_LIST 0, WISH 1, COMPLETE 2, UNFINISHED 3, ON_HOLD 4.
        7 => match status {
            0 => 1,
            1 => 3,
            2 => 5,
            3 => 6,
            4 => 4,
            _ => NULL_STATUS,
        },
        _ => NULL_STATUS,
    }
}

/// Batch `parseTrackerStatus`: pairs of (tracker_id, stored_status).
pub fn parse_tracker_status_batch(items: &[(i64, i64)]) -> Vec<i64> {
    items.iter().map(|&(t, s)| unified(t, s)).collect()
}

/// AniList API status string -> stored status; -1 where Kotlin throws
/// NotImplementedError (caller falls back / surfaces the same error).
pub fn anilist_status_from_api(status: &str) -> i64 {
    match status {
        "CURRENT" => 1,
        "COMPLETED" => 2,
        "PAUSED" => 3,
        "DROPPED" => 4,
        "PLANNING" => 5,
        "REPEATING" => 6,
        _ => NULL_STATUS,
    }
}

pub fn anilist_status_from_api_batch(statuses: &[String]) -> Vec<i64> {
    statuses.iter().map(|s| anilist_status_from_api(s)).collect()
}

/// MAL `parseMangaItem` status: rereading wins, else `getStatus` mapping with
/// READING fallback for unknown/null.
pub fn mal_status_from_api_item(status: Option<&str>, is_rereading: bool) -> i64 {
    if is_rereading {
        return 7;
    }
    match status {
        Some("reading") => 1,
        Some("completed") => 2,
        Some("on_hold") => 3,
        Some("dropped") => 4,
        Some("plan_to_read") => 6,
        _ => 1,
    }
}

pub fn mal_status_from_api_batch(items: &[(Option<String>, bool)]) -> Vec<i64> {
    items
        .iter()
        .map(|(s, r)| mal_status_from_api_item(s.as_deref(), *r))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn known_mappings() {
        assert_eq!(unified(60, 0), -1);
        assert_eq!(unified(60, 99), -1);
        assert_eq!(unified(1, 6), 3);
        assert_eq!(unified(1, 5), -1);
        assert_eq!(unified(2, 6), 2);
        assert_eq!(unified(3, 6), -1);
        assert_eq!(unified(5, 1), 3);
        assert_eq!(unified(5, 42), 1);
        assert_eq!(unified(6, 1), -1);
        assert_eq!(unified(7, 0), 1);
        assert_eq!(unified(8, 1), -1);
        assert_eq!(anilist_status_from_api("REPEATING"), 6);
        assert_eq!(anilist_status_from_api("WAT"), -1);
        assert_eq!(mal_status_from_api_item(Some("completed"), true), 7);
        assert_eq!(mal_status_from_api_item(None, false), 1);
    }

    proptest! {
        #[test]
        fn batch_equals_per_item(items in proptest::collection::vec((0i64..70, -5i64..15), 0..64)) {
            let batch = parse_tracker_status_batch(&items);
            let per: Vec<i64> = items.iter().map(|&(t, s)| unified(t, s)).collect();
            prop_assert_eq!(batch, per);
        }

        #[test]
        fn anilist_batch_equals_per_item(
            items in proptest::collection::vec(
                prop_oneof![
                    Just("CURRENT".to_string()), Just("COMPLETED".to_string()),
                    Just("PAUSED".to_string()), Just("DROPPED".to_string()),
                    Just("PLANNING".to_string()), Just("REPEATING".to_string()),
                    "[A-Z]{0,8}",
                ], 0..64)
        ) {
            let batch = anilist_status_from_api_batch(&items);
            let per: Vec<i64> = items.iter().map(|s| anilist_status_from_api(s)).collect();
            prop_assert_eq!(batch, per);
        }

        #[test]
        fn mal_batch_equals_per_item(
            items in proptest::collection::vec(
                (proptest::option::of("[a-z_]{0,12}"), any::<bool>()), 0..64)
        ) {
            let batch = mal_status_from_api_batch(&items);
            let per: Vec<i64> = items.iter()
                .map(|(s, r)| mal_status_from_api_item(s.as_deref(), *r)).collect();
            prop_assert_eq!(batch, per);
        }
    }
}
// KMK <--

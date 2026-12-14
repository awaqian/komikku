//! Pure mapping core for the trackers.
//!
//! Two things in `data/track/` are pure and worth moving: the status/score mapping
//! tables, and the construction of the request payloads. Everything else (OkHttp,
//! OAuth, `ZoneId.systemDefault()`, `SimpleDateFormat`) stays in Kotlin.
//!
//! The boundary is intentionally conservative:
//!
//! * Rust does **not** own the GraphQL query text. The query literals stay in
//!   `AnilistApi` next to the call that sends them; Rust only assembles
//!   `{"query":…,"variables":…}` and guarantees the escaping round-trips, which is the
//!   part that is easy to get wrong by hand and easy to test.
//! * Timezone-dependent conversions (`createDate`, `convertToIsoDate`) stay on the JVM
//!   side: they are not pure, so the caller hands over an already decomposed
//!   `(year, month, day)` or an ISO string.
//! * Form bodies are returned as an ordered `[[key, value], …]` list so the caller can
//!   feed `FormBody.Builder().add(k, v)` in the same order the old code did.
//!
//! Status ids are the ones the trackers already use: AniList 1..6 and MyAnimeList
//! 1/2/3/4/6/7 (`MyAnimeList.PLAN_TO_READ = 6`, `REREADING = 7` — note the gap).

use serde::{Deserialize, Serialize};
use serde_json::Value;

// ---------------------------------------------------------------- AniList status

pub const ANILIST_READING: i64 = 1;
pub const ANILIST_COMPLETED: i64 = 2;
pub const ANILIST_ON_HOLD: i64 = 3;
pub const ANILIST_DROPPED: i64 = 4;
pub const ANILIST_PLAN_TO_READ: i64 = 5;
pub const ANILIST_REREADING: i64 = 6;

pub const MAL_READING: i64 = 1;
pub const MAL_COMPLETED: i64 = 2;
pub const MAL_ON_HOLD: i64 = 3;
pub const MAL_DROPPED: i64 = 4;
pub const MAL_PLAN_TO_READ: i64 = 6;
pub const MAL_REREADING: i64 = 7;

/// `Track.toApiStatus()` for AniList.
pub fn anilist_status_to_api(status: i64) -> Result<&'static str, String> {
    match status {
        ANILIST_READING => Ok("CURRENT"),
        ANILIST_COMPLETED => Ok("COMPLETED"),
        ANILIST_ON_HOLD => Ok("PAUSED"),
        ANILIST_DROPPED => Ok("DROPPED"),
        ANILIST_PLAN_TO_READ => Ok("PLANNING"),
        ANILIST_REREADING => Ok("REPEATING"),
        other => Err(format!("unknown AniList status: {other}")),
    }
}

/// `Track.toMyAnimeListStatus()`; `None` where the old code returned `null` and the
/// caller fell back to `"reading"`.
pub fn mal_status_to_api(status: i64) -> Option<&'static str> {
    match status {
        MAL_READING => Some("reading"),
        MAL_COMPLETED => Some("completed"),
        MAL_ON_HOLD => Some("on_hold"),
        MAL_DROPPED => Some("dropped"),
        MAL_PLAN_TO_READ => Some("plan_to_read"),
        MAL_REREADING => Some("reading"),
        _ => None,
    }
}

/// `MyAnimeListUtils.getStatus(status)`; unknown input falls back to `READING`.
pub fn mal_status_from_api(status: Option<&str>) -> i64 {
    match status {
        Some("reading") => MAL_READING,
        Some("completed") => MAL_COMPLETED,
        Some("on_hold") => MAL_ON_HOLD,
        Some("dropped") => MAL_DROPPED,
        Some("plan_to_read") => MAL_PLAN_TO_READ,
        _ => MAL_READING,
    }
}

// ----------------------------------------------------------------- AniList scores

/// Format an `f64` the way `Double.toString()` does for the values these APIs see:
/// always with a fractional part (`7` → `"7.0"`).
fn fmt_double_like_java(value: f64) -> String {
    let mut text = format!("{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        text.push_str(".0");
    }
    text
}

/// Format an `f32` the way `Float.toString()` does (`10` → `"10.0"`).
fn fmt_float_like_java(value: f32) -> String {
    let mut text = format!("{value}");
    if !text.contains('.') && !text.contains('e') && !text.contains('E') {
        text.push_str(".0");
    }
    text
}

/// `DomainTrack.toApiScore()`.
pub fn anilist_score_to_api(score: f64, score_type: &str) -> Result<String, String> {
    match score_type {
        "POINT_10" => Ok(((score as i64) / 10).to_string()),
        "POINT_100" => Ok((score as i64).to_string()),
        "POINT_5" => Ok(if score == 0.0 {
            "0"
        } else if score < 30.0 {
            "1"
        } else if score < 50.0 {
            "2"
        } else if score < 70.0 {
            "3"
        } else if score < 90.0 {
            "4"
        } else {
            "5"
        }
        .to_owned()),
        "POINT_3" => Ok(if score == 0.0 {
            "0"
        } else if score <= 35.0 {
            ":("
        } else if score <= 60.0 {
            ":|"
        } else {
            ":)"
        }
        .to_owned()),
        "POINT_10_DECIMAL" => Ok(fmt_double_like_java(score / 10.0)),
        other => Err(format!("unknown score type: {other}")),
    }
}

/// `Anilist.indexToScore(index)`.
pub fn anilist_index_to_score(index: i64, score_type: &str) -> Result<f64, String> {
    match score_type {
        "POINT_10" => Ok(index as f64 * 10.0),
        "POINT_100" => Ok(index as f64),
        "POINT_5" => Ok(if index == 0 {
            0.0
        } else {
            index as f64 * 20.0 - 10.0
        }),
        "POINT_3" => Ok(if index == 0 {
            0.0
        } else {
            index as f64 * 25.0 + 10.0
        }),
        "POINT_10_DECIMAL" => Ok(index as f64),
        other => Err(format!("unknown score type: {other}")),
    }
}

/// `Anilist.displayScore(track)`.
pub fn anilist_display_score(score: f64, score_type: &str) -> Result<String, String> {
    match score_type {
        "POINT_5" => Ok(if score == 0.0 {
            "0 ★".to_owned()
        } else {
            format!("{} ★", ((score + 10.0) / 20.0) as i64)
        }),
        "POINT_3" => Ok(if score == 0.0 {
            "0"
        } else if score <= 35.0 {
            "😦"
        } else if score <= 60.0 {
            "😐"
        } else {
            "😊"
        }
        .to_owned()),
        other => anilist_score_to_api(score, other),
    }
}

/// `Anilist.getScoreList()`.
pub fn anilist_score_list(score_type: &str) -> Result<Vec<String>, String> {
    match score_type {
        "POINT_10" => Ok((0..=10).map(|i| i.to_string()).collect()),
        "POINT_100" => Ok((0..=100).map(|i| i.to_string()).collect()),
        "POINT_5" => Ok((0..=5).map(|i| format!("{i} ★")).collect()),
        "POINT_3" => Ok(vec![
            "-".to_owned(),
            "😦".to_owned(),
            "😐".to_owned(),
            "😊".to_owned(),
        ]),
        "POINT_10_DECIMAL" => Ok((0..=100)
            .map(|i| fmt_float_like_java(i as f32 / 10.0))
            .collect()),
        other => Err(format!("unknown score type: {other}")),
    }
}

// ------------------------------------------------------------- AniList variables

/// `FuzzyDateInput`; every field may be `null`, which is what `createDate(0L)` produced.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FuzzyDate {
    pub year: Option<i32>,
    pub month: Option<i32>,
    pub day: Option<i32>,
}

impl FuzzyDate {
    pub fn new(year: i32, month: i32, day: i32) -> Self {
        Self {
            year: Some(year),
            month: Some(month),
            day: Some(day),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnilistAddVars {
    pub manga_id: i64,
    pub progress: i64,
    pub status: String,
    #[serde(rename = "private")]
    pub private: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnilistUpdateVars {
    pub list_id: i64,
    pub progress: i64,
    pub status: String,
    pub score: i64,
    #[serde(rename = "private")]
    pub private: bool,
    pub started_at: FuzzyDate,
    pub completed_at: FuzzyDate,
}

/// Wrap a query and its variables into the GraphQL request body.
///
/// `variables_json` is validated and then spliced through verbatim: re-serialising it
/// would reformat numbers and risk changing what the server sees.
pub fn anilist_payload(query: &str, variables_json: &str) -> Result<String, String> {
    let trimmed = variables_json.trim();
    serde_json::from_str::<Value>(trimmed)
        .map_err(|e| format!("bad anilist variables json: {e}"))?;
    let query = serde_json::to_string(query).map_err(|e| format!("query encode failed: {e}"))?;
    Ok(format!("{{\"query\":{query},\"variables\":{trimmed}}}"))
}

/// `AnilistApi.addLibManga` variables.
pub fn anilist_add_vars_json(track: &AnilistAddVars) -> Result<String, String> {
    serde_json::to_string(track).map_err(|e| format!("add vars encode failed: {e}"))
}

/// `AnilistApi.updateLibManga` variables.
pub fn anilist_update_vars_json(track: &AnilistUpdateVars) -> Result<String, String> {
    serde_json::to_string(track).map_err(|e| format!("update vars encode failed: {e}"))
}

// ------------------------------------------------------- MyAnimeList form fields

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MalUpdateFields {
    /// `Track.toMyAnimeListStatus() ?: "reading"` — the caller applies the fallback.
    pub status: String,
    pub is_rereading: bool,
    /// `Track.score`, formatted the way `Double.toString()` formatted it.
    pub score: f64,
    /// `Track.last_chapter_read`, truncated by `toInt()`.
    pub last_chapter_read: f64,
    /// `convertToIsoDate(...)`; the empty-string sentinel for "unset" is the caller's.
    #[serde(default)]
    pub start_date: Option<String>,
    #[serde(default)]
    pub finish_date: Option<String>,
}

/// `MyAnimeListApi.updateItem` form body, in the exact order the old code added it.
pub fn mal_update_form_pairs(fields: &MalUpdateFields) -> Vec<(String, String)> {
    let mut pairs: Vec<(String, String)> = Vec::with_capacity(6);
    pairs.push(("status".to_owned(), fields.status.clone()));
    pairs.push(("is_rereading".to_owned(), fields.is_rereading.to_string()));
    pairs.push(("score".to_owned(), fmt_double_like_java(fields.score)));
    pairs.push((
        "num_chapters_read".to_owned(),
        (fields.last_chapter_read as i64).to_string(),
    ));
    if let Some(start) = &fields.start_date {
        pairs.push(("start_date".to_owned(), start.clone()));
    }
    if let Some(finish) = &fields.finish_date {
        pairs.push(("finish_date".to_owned(), finish.clone()));
    }
    pairs
}

// ------------------------------------------------------------------ JSON boundary

pub fn anilist_payload_json(query: &str, variables_json: &str) -> Result<String, String> {
    anilist_payload(query, variables_json)
}

pub fn anilist_score_to_api_json(score: f64, score_type: &str) -> Result<String, String> {
    anilist_score_to_api(score, score_type)
}

pub fn anilist_display_score_json(score: f64, score_type: &str) -> Result<String, String> {
    anilist_display_score(score, score_type)
}

pub fn anilist_index_to_score_json(index: i64, score_type: &str) -> Result<String, String> {
    anilist_index_to_score(index, score_type).map(fmt_double_like_java)
}

pub fn anilist_score_list_json(score_type: &str) -> Result<String, String> {
    let list = anilist_score_list(score_type)?;
    serde_json::to_string(&list).map_err(|e| format!("score list encode failed: {e}"))
}

pub fn mal_update_form_pairs_json(fields_json: &str) -> Result<String, String> {
    let fields: MalUpdateFields =
        serde_json::from_str(fields_json).map_err(|e| format!("bad MAL fields json: {e}"))?;
    serde_json::to_string(&mal_update_form_pairs(&fields))
        .map_err(|e| format!("form pairs encode failed: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prop::{check, Rng};

    const SCORE_TYPES: [&str; 5] = [
        "POINT_100",
        "POINT_10",
        "POINT_10_DECIMAL",
        "POINT_5",
        "POINT_3",
    ];

    fn gen_score(rng: &mut Rng) -> f64 {
        // Whole points, halves and a few out-of-range values: the mapping tables branch
        // on exact comparisons, so the edges matter more than the middle.
        let whole = rng.i64_in(0, 100) as f64;
        match rng.below(4) {
            0 => whole,
            1 => whole + 0.5,
            2 => whole / 2.0,
            _ => rng.i64_in(-10, 130) as f64,
        }
    }

    #[test]
    fn anilist_payload_round_trips_the_query_verbatim() {
        check(
            "anilist_payload_round_trips_the_query_verbatim",
            0x7A11_0001,
            |r| {
                let len = r.below(120);
                let query: String = (0..len)
                    .map(|_| r.pick(&['{', '}', '$', '"', '\\', '\n', 'a', ' ', ':', '1']))
                    .collect();
                let vars = format!(
                    "{{\"mangaId\":{},\"private\":{}}}",
                    r.i64_in(0, 1_000_000),
                    r.bool()
                );
                (query, vars)
            },
            |(query, vars)| {
                let payload = anilist_payload(query, vars)?;
                let parsed: Value =
                    serde_json::from_str(&payload).map_err(|e| format!("invalid payload: {e}"))?;
                let got = parsed
                    .get("query")
                    .and_then(Value::as_str)
                    .ok_or_else(|| "payload has no query".to_owned())?;
                if got != query.as_str() {
                    return Err(format!("query changed: {got:?} != {query:?}"));
                }
                let expected: Value =
                    serde_json::from_str(vars).map_err(|e| format!("bad vars: {e}"))?;
                if parsed.get("variables") != Some(&expected) {
                    return Err(format!("variables changed: {payload}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn anilist_status_mapping_is_total_on_known_ids_and_rejects_the_rest() {
        let known = [
            (ANILIST_READING, "CURRENT"),
            (ANILIST_COMPLETED, "COMPLETED"),
            (ANILIST_ON_HOLD, "PAUSED"),
            (ANILIST_DROPPED, "DROPPED"),
            (ANILIST_PLAN_TO_READ, "PLANNING"),
            (ANILIST_REREADING, "REPEATING"),
        ];
        for (id, api) in known {
            assert_eq!(anilist_status_to_api(id).unwrap(), api);
        }
        for id in [0i64, 7, -1, i64::MAX] {
            assert!(
                anilist_status_to_api(id).is_err(),
                "{id} should be rejected"
            );
        }
    }

    #[test]
    fn mal_status_mapping_round_trips() {
        check(
            "mal_status_mapping_round_trips",
            0x7A11_0002,
            |r| {
                *r.pick(&[
                    MAL_READING,
                    MAL_COMPLETED,
                    MAL_ON_HOLD,
                    MAL_DROPPED,
                    MAL_PLAN_TO_READ,
                    MAL_REREADING,
                ])
            },
            |status| {
                let api =
                    mal_status_to_api(*status).ok_or_else(|| format!("no mapping for {status}"))?;
                // REREADING and READING both map to "reading", so the round trip is only
                // expected to be exact for the other statuses.
                if *status != MAL_REREADING && mal_status_from_api(Some(api)) != *status {
                    return Err(format!(
                        "{status} -> {api} -> {}",
                        mal_status_from_api(Some(api))
                    ));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn mal_unknown_status_falls_back_to_reading() {
        assert_eq!(mal_status_to_api(5), None);
        assert_eq!(mal_status_from_api(None), MAL_READING);
        assert_eq!(mal_status_from_api(Some("nonsense")), MAL_READING);
        assert_eq!(mal_status_from_api(Some("reading")), MAL_READING);
    }

    #[test]
    fn anilist_score_to_api_is_total_and_stable() {
        check(
            "anilist_score_to_api_is_total_and_stable",
            0x7A11_0003,
            |r| (gen_score(r), r.pick(&SCORE_TYPES)),
            |(score, score_type)| {
                let first = anilist_score_to_api(*score, score_type)?;
                let second = anilist_score_to_api(*score, score_type)?;
                if first != second {
                    return Err(format!("not deterministic: {first} != {second}"));
                }
                if first.is_empty() {
                    return Err(format!("empty score for {score} ({score_type})"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn anilist_point_10_score_is_integer_division_of_the_truncated_score() {
        check(
            "anilist_point_10_score_is_integer_division_of_the_truncated_score",
            0x7A11_0004,
            |r| r.i64_in(0, 100),
            |score| {
                let score = *score;
                let expected = (score / 10).to_string();
                let got = anilist_score_to_api(score as f64, "POINT_10")?;
                if got != expected {
                    return Err(format!("{score} -> {got}, expected {expected}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn anilist_score_buckets_are_monotone() {
        check(
            "anilist_score_buckets_are_monotone",
            0x7A11_0005,
            |r| {
                let a = r.i64_in(0, 100) as f64;
                let b = a + r.i64_in(0, 50) as f64;
                (a, b)
            },
            |(low, high)| {
                for score_type in ["POINT_5", "POINT_3"] {
                    let low_bucket = anilist_score_to_api(*low, score_type)?;
                    let high_bucket = anilist_score_to_api(*high, score_type)?;
                    // Bucket labels are ordered; comparing them as strings would be
                    // meaningless, so compare their index in the label list instead.
                    let labels: Vec<String> = if score_type == "POINT_5" {
                        (0..=5).map(|i| i.to_string()).collect()
                    } else {
                        vec![
                            "0".to_owned(),
                            ":(".to_owned(),
                            ":|".to_owned(),
                            ":)".to_owned(),
                        ]
                    };
                    let index_of = |label: &str| {
                        labels
                            .iter()
                            .position(|l| l == label)
                            .ok_or_else(|| format!("unknown bucket {label}"))
                    };
                    if index_of(&low_bucket)? > index_of(&high_bucket)? {
                        return Err(format!(
                            "{score_type}: score {low} -> {low_bucket} ranks above {high} -> {high_bucket}"
                        ));
                    }
                }
                Ok(())
            },
        );
    }

    #[test]
    fn anilist_index_to_score_matches_the_display_bucket() {
        check(
            "anilist_index_to_score_matches_the_display_bucket",
            0x7A11_0006,
            |r| (r.below(101) as i64, r.pick(&SCORE_TYPES)),
            |(index, score_type)| {
                let score = anilist_index_to_score(*index, score_type)?;
                // displayScore(indexToScore(i)) must be a legal label, and indexToScore
                // must not lose the zero sentinel.
                let display = anilist_display_score(score, score_type)?;
                if display.is_empty() {
                    return Err(format!("empty display for index {index} ({score_type})"));
                }
                if *index == 0 && score != 0.0 {
                    return Err(format!("index 0 mapped to {score} ({score_type})"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn anilist_score_list_lengths_match_the_upstream_widgets() {
        assert_eq!(anilist_score_list("POINT_10").unwrap().len(), 11);
        assert_eq!(anilist_score_list("POINT_100").unwrap().len(), 101);
        assert_eq!(anilist_score_list("POINT_5").unwrap().len(), 6);
        assert_eq!(anilist_score_list("POINT_3").unwrap().len(), 4);
        assert_eq!(anilist_score_list("POINT_10_DECIMAL").unwrap().len(), 101);
        assert_eq!(anilist_score_list("POINT_10").unwrap()[0], "0");
        assert_eq!(anilist_score_list("POINT_5").unwrap()[5], "5 ★");
        assert_eq!(anilist_score_list("POINT_10_DECIMAL").unwrap()[10], "1.0");
        assert_eq!(anilist_score_list("POINT_10_DECIMAL").unwrap()[100], "10.0");
        assert!(anilist_score_list("POINT_7").is_err());
    }

    #[test]
    fn anilist_variables_serialise_with_the_graphql_field_names() {
        let add = AnilistAddVars {
            manga_id: 123,
            progress: 7,
            status: "CURRENT".to_owned(),
            private: true,
        };
        let json = anilist_add_vars_json(&add).unwrap();
        assert!(json.contains("\"mangaId\":123"), "{json}");
        assert!(json.contains("\"private\":true"), "{json}");

        let update = AnilistUpdateVars {
            list_id: 9,
            progress: 3,
            status: "COMPLETED".to_owned(),
            score: 80,
            private: false,
            started_at: FuzzyDate::new(2024, 1, 2),
            completed_at: FuzzyDate::default(),
        };
        let json = anilist_update_vars_json(&update).unwrap();
        assert!(json.contains("\"listId\":9"), "{json}");
        // `scoreRaw` is the *query field*; the variable itself is `score`
        // (`AnilistApi.updateLibManga`: `put("score", track.score.toInt())`).
        assert!(json.contains("\"score\":80"), "{json}");
        assert!(
            !json.contains("scoreRaw"),
            "scoreRaw belongs to the query, not the variables: {json}"
        );
        assert!(
            json.contains("\"completedAt\":{\"year\":null,\"month\":null,\"day\":null}"),
            "unset dates must serialise as nulls: {json}"
        );
    }

    #[test]
    fn mal_form_pairs_round_trip_through_json() {
        check(
            "mal_form_pairs_round_trip_through_json",
            0x7A11_0007,
            |r| MalUpdateFields {
                status: r
                    .pick(&["reading", "completed", "on_hold", "dropped", "plan_to_read"])
                    .to_string(),
                is_rereading: r.bool(),
                score: gen_score(r),
                last_chapter_read: r.i64_in(0, 500) as f64 + if r.bool() { 0.7 } else { 0.0 },
                start_date: if r.bool() {
                    Some("2024-01-02".to_owned())
                } else {
                    None
                },
                finish_date: if r.bool() { Some(String::new()) } else { None },
            },
            |fields| {
                let pairs = mal_update_form_pairs(fields);
                let encoded = serde_json::to_string(&pairs).map_err(|e| e.to_string())?;
                let decoded: Vec<(String, String)> =
                    serde_json::from_str(&encoded).map_err(|e| e.to_string())?;
                if decoded != pairs {
                    return Err(format!("pairs changed across JSON: {encoded}"));
                }
                Ok(())
            },
        );
    }

    #[test]
    fn mal_form_pairs_keep_the_upstream_field_order() {
        let fields = MalUpdateFields {
            status: "reading".to_owned(),
            is_rereading: false,
            score: 7.0,
            last_chapter_read: 12.0,
            start_date: Some("2024-01-02".to_owned()),
            finish_date: None,
        };
        let pairs = mal_update_form_pairs(&fields);
        let keys: Vec<&str> = pairs.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec![
                "status",
                "is_rereading",
                "score",
                "num_chapters_read",
                "start_date"
            ]
        );
        let values: Vec<&str> = pairs.iter().map(|(_, v)| v.as_str()).collect();
        assert_eq!(values, vec!["reading", "false", "7.0", "12", "2024-01-02"]);
    }

    #[test]
    fn mal_form_pairs_omit_absent_dates() {
        let fields = MalUpdateFields {
            status: "reading".to_owned(),
            is_rereading: false,
            score: 0.0,
            last_chapter_read: 0.0,
            start_date: None,
            finish_date: None,
        };
        let keys: Vec<String> = mal_update_form_pairs(&fields)
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            keys,
            vec!["status", "is_rereading", "score", "num_chapters_read"]
        );
    }

    #[test]
    fn json_boundary_rejects_garbage() {
        assert!(anilist_payload("query", "not json").is_err());
        assert!(mal_update_form_pairs_json("nope").is_err());
        assert!(anilist_score_list_json("POINT_NOPE").is_err());
    }
}

use proptest::prelude::*;
use serde_json::{json, Value};

proptest! {
    #[test]
    fn tracker_fields_round_trip(id in any::<i64>(), status in 1i64..7, index in 0i64..11, private in any::<bool>()) {
        use komikku_rust_core::tracker_payload::*;
        let state = anilist_status_to_api(status).unwrap().to_owned();
        let add = AnilistAddVars { manga_id: id, progress: index, status: state.clone(), private };
        let update = AnilistUpdateVars {
            list_id: id, progress: index, status: state, score: index * 10, private,
            started_at: FuzzyDate::new(2024, 1, 1), completed_at: FuzzyDate::new(2024, 2, 1),
        };
        prop_assert_eq!(serde_json::from_str::<AnilistAddVars>(&anilist_add_vars_json(&add).unwrap()).unwrap(), add);
        prop_assert_eq!(serde_json::from_str::<AnilistUpdateVars>(&anilist_update_vars_json(&update).unwrap()).unwrap(), update);
        let scale = "POINT_10";
        let score = anilist_index_to_score(index, scale).unwrap();
        prop_assert_eq!(anilist_index_to_score_json(index, scale).unwrap().parse::<f64>().unwrap(), score);
        prop_assert_eq!(anilist_score_to_api_json(score, scale).unwrap(), index.to_string());
        let list: Vec<String> = serde_json::from_str(&anilist_score_list_json(scale).unwrap()).unwrap();
        prop_assert_eq!(list, anilist_score_list(scale).unwrap());
        prop_assert_eq!(anilist_display_score_json(score, scale), anilist_display_score(score, scale));
        let mal = MalUpdateFields {
            status: mal_status_to_api(status).unwrap_or("reading").into(), is_rereading: false,
            score: index as f64, last_chapter_read: index as f64 + 0.5, start_date: None, finish_date: None,
        };
        let pairs = mal_update_form_pairs_json(&serde_json::to_string(&mal).unwrap()).unwrap();
        prop_assert_eq!(serde_json::from_str::<Vec<(String, String)>>(&pairs).unwrap(), mal_update_form_pairs(&mal));
        prop_assert_eq!(mal_status_from_api(Some(&mal.status)), if status == 5 { MAL_READING } else { status });
    }

    #[test]
    fn graphql_round_trip(query in any::<String>(), id in any::<i64>(), note in any::<String>()) {
        let variables = json!({"id": id, "notes": note});
        let body = komikku_sync::anilist_body(query.clone(), variables.to_string()).unwrap();
        let parsed: Value = serde_json::from_str(&body).unwrap();
        prop_assert_eq!(parsed, json!({"query": query, "variables": variables}));
    }
}

#[test]
fn malformed_input_requests_fallback() {
    assert!(komikku_sync::anilist_body("q".into(), "{".into()).is_none());
    assert!(komikku_sync::chapter_patch("[]".into(), "[{}]".into()).is_none());
    assert!(komikku_sync::download_ids("{".into()).is_none());
}

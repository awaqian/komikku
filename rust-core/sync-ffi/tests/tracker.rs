use proptest::prelude::*;
use serde_json::{json, Value};

proptest! {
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

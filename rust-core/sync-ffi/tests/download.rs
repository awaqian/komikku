use komikku_rust_core::download_plan::*;
use proptest::prelude::*;

proptest! {
    #[test]
    fn stable_and_complete(
        rows in prop::collection::vec((-10i64..10, any::<bool>()), 0..100),
        cutoff in 0i64..30,
        urgent in 0i64..100,
    ) {
        let input = EnqueueInput {
            candidates: rows.iter().enumerate()
                .map(|(i, &(order, d))| QueueCandidate::new(i as i64, order, d)).collect(),
            queued: (0..cutoff).map(|i| QueuedEntry::new(i, 1, false)).collect(),
            new_source_id: 1,
            new_source_unmetered: false,
            warn_queued_threshold: 30,
            warn_per_source_threshold: 15,
        };
        let mut expected: Vec<_> = input.candidates.iter()
            .filter(|c| !c.downloaded && c.chapter_id >= cutoff)
            .map(|c| (-c.source_order, c.chapter_id)).collect();
        expected.sort_unstable();
        let json = serde_json::to_string(&input).unwrap();
        let plan: EnqueuePlan = serde_json::from_str(&plan_enqueue_json(&json).unwrap()).unwrap();
        let actual = komikku_sync::download_ids(json).unwrap();
        prop_assert_eq!(&actual, &plan.ids);
        prop_assert_eq!(plan.is_empty(), expected.is_empty());
        prop_assert_eq!(&actual, &expected.into_iter().map(|r| r.1).collect::<Vec<_>>());
        let queue = serde_json::to_string(&actual).unwrap();
        let moved: Vec<i64> = serde_json::from_str(&move_to_front_json(&queue, urgent).unwrap()).unwrap();
        prop_assert_eq!(moved[0], urgent);
        prop_assert_eq!(&moved[1..], actual.into_iter().filter(|id| *id != urgent).collect::<Vec<_>>());
    }
}

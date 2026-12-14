use komikku_rust_core::download_plan::{EnqueueInput, QueueCandidate, QueuedEntry};
use proptest::prelude::*;
proptest! {
 #[test]
 fn stable_and_complete(rows in prop::collection::vec((-10i64..10,any::<bool>()),0..100), cutoff in 0i64..30){
 let input=EnqueueInput{candidates:rows.iter().enumerate().map(|(i,&(order,d))|QueueCandidate::new(i as i64,order,d)).collect(),queued:(0..cutoff).map(|i|QueuedEntry::new(i,1,false)).collect(),new_source_id:1,new_source_unmetered:false,warn_queued_threshold:30,warn_per_source_threshold:15};
 let mut expected:Vec<_>=input.candidates.iter().filter(|c|!c.downloaded && c.chapter_id>=cutoff).map(|c|(-c.source_order,c.chapter_id)).collect();
 expected.sort_unstable();
 let actual=komikku_sync::download_ids(serde_json::to_string(&input).unwrap()).unwrap();
 prop_assert_eq!(actual,expected.into_iter().map(|r|r.1).collect::<Vec<_>>());
 }
}

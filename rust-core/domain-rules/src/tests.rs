use super::*;
use proptest::prelude::*;

#[test]
fn doubling_does_not_send_update_into_past() {
    assert_eq!(next_update_day(10, 1), Some(12));
    assert_eq!(next_update_day(10, -1), Some(11));
    assert_eq!(next_update_day(10, 0), None);
}

proptest! {
    #[test]
    fn update_monotone(day in -1000i32..100000, interval in -28i32..=28) {
        prop_assume!(interval != 0);
        let next = next_update_day(day, interval).unwrap();
        prop_assert!(next > i64::from(day));
        prop_assert!(next <= next_update_day(day+1, interval).unwrap());
    }
}
proptest! {
 #[test]
 fn bounded_retry(attempt in -2..10i32, jitter in 0..250i32, seconds in any::<i64>()) {
    let delay = retry_delay_ms(attempt,jitter,None);
    prop_assert_eq!(delay.is_some(), (0..2).contains(&attempt));
    if let Some(ms) = delay {
        prop_assert_eq!(ms, (600i64 << attempt) + i64::from(jitter));
        let expected = (i128::from(seconds)*1000).clamp(500,10000) as i64;
        prop_assert_eq!(retry_delay_ms(attempt,jitter,Some(seconds)),Some(expected));
    }
 }
}
proptest! {
 #[test]
 fn cache_suffix_distinguishes_shared_prefix(prefix in ".{48,80}", suffix in ".*") {
    let key = prefix+&suffix;
    let name = translation_cache_name(key.clone());
    prop_assert_eq!(name.len(), 56);
    prop_assert!(name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'));
    prop_assert_eq!(&name, &translation_cache_name(key.clone()));
    prop_assert_ne!(name,translation_cache_name(key+"!"));
 }
}
proptest! {
 #[test]
 fn array_preserves_literal_brackets(text in ".*") {
   let json=serde_json::json!([{"text":text,"tail":"]\\\"["}]).to_string();
   let raw=format!("[note] ```json\n{json}\n``` []");
   prop_assert_eq!(translation_array(raw), Some(json));
 }
}
#[test]
fn skips_numeric_citations_before_objects() {
    assert_eq!(
        translation_array("[1] [{}]".into()).as_deref(),
        Some("[{}]")
    );
}

#[test]
fn malformed_bracket_storm_defers_to_caller() {
    assert_eq!(translation_array("[".repeat(10000)), None);
}
proptest! {
 #[test]
 fn read_filter_is_stable_partition(flags in proptest::collection::vec(any::<bool>(),0..512)) {
   for read in [false,true] {
     let expected:Vec<_>=flags.iter().enumerate().filter(|(_,flag)| **flag==read).map(|(i,_)|i as i64).collect();
     prop_assert_eq!(chapter_indices(flags.clone(),read),expected);
   }
 }
}
proptest! {
 #[test]
 fn reorder_excludes_only_system(ids in proptest::collection::vec(-5i64..6,0..128)) {
    let mut expected=ids.clone();
    expected.retain(|id| *id!=0);
    prop_assert_eq!(reorderable_categories(ids), expected);
 }
}

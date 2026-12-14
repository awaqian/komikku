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

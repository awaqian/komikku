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

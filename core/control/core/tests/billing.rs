use commonty_control_core::wall_minutes;
#[test]
fn billing_rounds_wall_time_without_clock_or_integer_wraparound() {
    assert_eq!(wall_minutes(100, 100, 10), Some(1));
    assert_eq!(wall_minutes(100, 160, 10), Some(1));
    assert_eq!(wall_minutes(100, 161, 10), Some(2));
    assert_eq!(wall_minutes(100, 99, 10), None);
    assert_eq!(wall_minutes(100, 101, 0), None);
    assert_eq!(wall_minutes(0, u64::MAX, 10), Some(10));
    assert_eq!(wall_minutes(u64::MAX-61, u64::MAX, 10), Some(2));
}

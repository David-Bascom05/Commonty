//! What commonty-app-backup promises the window: a scheduled backup never
//! starts on battery or a metered network, one the member asks for asks
//! first, every backup pauses under 20% battery, and a missed slot runs
//! once, within the day.

use commonty_app_backup::schedule::{due, last_slot, may_start, must_pause, Power, Start};
use commonty_app_backup::settings::{Freq, Schedule};

#[test]
fn a_scheduled_backup_never_starts_on_battery_or_metered() {
    let battery = Power { on_battery: true, battery: Some(80), metered: false };
    let metered = Power { on_battery: false, battery: None, metered: true };
    for p in [battery, metered] {
        assert!(matches!(may_start(&p, true), Start::Wait(_)));
        assert!(matches!(may_start(&p, false), Start::Ask(_)));
    }
    assert_eq!(may_start(&Power::default(), true), Start::Go);
}

#[test]
fn a_backup_pauses_under_twenty_percent_on_battery() {
    assert!(must_pause(&Power { on_battery: true, battery: Some(19), metered: false }));
    assert!(!must_pause(&Power { on_battery: true, battery: Some(20), metered: false }));
}

#[test]
fn a_missed_slot_runs_once_within_the_day() {
    let now = 1_797_768_000;
    let s = Schedule { on: true, freq: Freq::Daily, day: 0, hour: 2, tz_minutes: 0 };
    let slot = due(&s, 0, now).expect("due");
    assert_eq!(slot, last_slot(&s, now));
    assert_eq!(due(&s, slot, now), None);
    assert_eq!(due(&Schedule { on: false, ..s }, 0, now), None);
}

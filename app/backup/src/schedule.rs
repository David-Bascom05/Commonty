// When a backup may run (device-backups.md, Starting it and While it
// runs): a scheduled backup never starts on battery or a metered network; one
// asked for on battery or metered asks first; every backup pauses under 20%
// battery and goes on once on power. A missed slot (the machine was off) runs
// the next time the machine is on and plugged in, within the day.

use crate::settings::{Freq, Schedule};

pub const PAUSE_UNDER: u8 = 20;
// a missed slot still runs this long after it
pub const MISSED_WITHIN: u64 = 86_400;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Power {
    pub on_battery: bool,
    // the charge left, when the system says
    pub battery: Option<u8>,
    // the network costs by the byte (Windows' cost, NetworkManager's
    // metered flag, macOS' expensive or constrained path)
    pub metered: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Start {
    Go,
    // asked for by the member: shown, and started once they say so
    Ask(String),
    // scheduled: not now, tried again later
    Wait(&'static str),
}

pub fn may_start(p: &Power, scheduled: bool) -> Start {
    let why = match (p.on_battery, p.metered) {
        (false, false) => return if low(p) { Start::Wait("the battery is low") } else { Start::Go },
        (true, true) => "on battery and a metered network",
        (true, false) => "on battery",
        (false, true) => "on a metered network",
    };
    if scheduled {
        return Start::Wait(if p.on_battery { "on battery" } else { "on a metered network" });
    }
    if low(p) {
        return Start::Wait("the battery is low");
    }
    Start::Ask(format!("This computer is {why}. Back up anyway?"))
}

fn low(p: &Power) -> bool {
    p.on_battery && p.battery.is_some_and(|b| b < PAUSE_UNDER)
}

// a running backup pauses here, and goes on once this is false again
pub fn must_pause(p: &Power) -> bool {
    low(p)
}

// The newest slot of the schedule at or before `now` (seconds since 1970,
// UTC), in the member's clock as the schedule says it
pub fn last_slot(s: &Schedule, now: u64) -> u64 {
    let off = s.tz_minutes as i64 * 60;
    let local = now as i64 + off;
    let day = local.div_euclid(86_400);
    let at_hour = day * 86_400 + s.hour as i64 * 3600;
    let slot = match s.freq {
        Freq::Daily => {
            if at_hour <= local { at_hour } else { at_hour - 86_400 }
        }
        Freq::Weekly => {
            // 1970-01-01 was a Thursday: Monday is day 0 when 3 is added
            let weekday = (day + 3).rem_euclid(7);
            let mut t = at_hour - (weekday - s.day as i64) * 86_400;
            if t > local {
                t -= 7 * 86_400;
            }
            if t + 7 * 86_400 <= local {
                t += 7 * 86_400;
            }
            t
        }
    };
    (slot - off).max(0) as u64
}

// A backup a lock stopped goes on by itself after the next unlock, from what
// was stored (the upload session and the chunks already up are kept): when the
// device says one was running, none is under way now, and it may start as a
// scheduled one may
pub fn resume(running: bool, job_under_way: bool, p: &Power) -> bool {
    running && !job_under_way && matches!(may_start(p, true), Start::Go)
}

// The slot a scheduled backup should run for now, if one is due: on, not run
// for that slot yet, and missed by no more than a day
pub fn due(s: &Schedule, last_ran_slot: u64, now: u64) -> Option<u64> {
    if !s.on {
        return None;
    }
    let slot = last_slot(s, now);
    (slot > last_ran_slot && now.saturating_sub(slot) < MISSED_WITHIN).then_some(slot)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ON_POWER: Power = Power { on_battery: false, battery: Some(100), metered: false };

    #[test]
    fn schedule_skips_battery_and_metered() {
        let battery = Power { on_battery: true, battery: Some(80), metered: false };
        let metered = Power { on_battery: false, battery: None, metered: true };
        let both = Power { on_battery: true, battery: Some(80), metered: true };
        for p in [battery, metered, both] {
            assert!(matches!(may_start(&p, true), Start::Wait(_)), "{p:?}");
            // asked for by the member: asked first, never refused outright
            assert!(matches!(may_start(&p, false), Start::Ask(_)), "{p:?}");
        }
        assert_eq!(may_start(&ON_POWER, true), Start::Go);
        assert_eq!(may_start(&ON_POWER, false), Start::Go);
        // under 20% on battery: nothing starts, and a running one pauses
        let low = Power { on_battery: true, battery: Some(19), metered: false };
        assert!(matches!(may_start(&low, false), Start::Wait(_)));
        assert!(must_pause(&low));
        assert!(!must_pause(&Power { battery: Some(19), on_battery: false, metered: false }));
        assert!(!must_pause(&Power { battery: Some(20), ..low }));
    }

    #[test]
    fn a_backup_a_lock_stopped_goes_on_after_the_unlock() {
        assert!(resume(true, false, &ON_POWER));
        // nothing was running, or one is under way already
        assert!(!resume(false, false, &ON_POWER));
        assert!(!resume(true, true, &ON_POWER));
        // it waits for power and a network that costs nothing, as a scheduled one does
        let battery = Power { on_battery: true, battery: Some(80), metered: false };
        assert!(!resume(true, false, &battery));
    }

    #[test]
    fn weekly_slot_is_the_chosen_day_and_hour() {
        // Sunday 2026-12-20 12:00 UTC
        let now = 1_797_768_000;
        let s = Schedule { on: true, freq: Freq::Weekly, day: 6, hour: 2, tz_minutes: 0 };
        let slot = last_slot(&s, now);
        assert_eq!(slot, now - 10 * 3600);
        // Monday 02:00 is six days before
        let m = Schedule { day: 0, ..s };
        assert_eq!(last_slot(&m, now), now - 10 * 3600 - 6 * 86_400);
        // in New York (UTC-5) Sunday 02:00 is 07:00 UTC
        let ny = Schedule { tz_minutes: -300, ..s };
        assert_eq!(last_slot(&ny, now), now - 5 * 3600);
    }

    #[test]
    fn a_missed_slot_runs_within_the_day_once() {
        let now = 1_797_768_000;
        let s = Schedule { on: true, freq: Freq::Daily, day: 0, hour: 2, tz_minutes: 0 };
        let slot = due(&s, 0, now).expect("due");
        assert_eq!(due(&s, slot, now), None, "ran already");
        // the machine was off more than a day past the slot: wait for the next
        let s3 = Schedule { hour: 11, freq: Freq::Weekly, day: 5, ..s };
        assert_eq!(due(&s3, 0, now), None);
        assert_eq!(due(&Schedule { on: false, ..s }, 0, now), None);
        // every slot is in the past, and at most a period back
        for h in 0..24 {
            for d in 0..7 {
                let w = Schedule { on: true, freq: Freq::Weekly, day: d, hour: h, tz_minutes: 60 };
                let t = last_slot(&w, now);
                assert!(t <= now && now - t < 7 * 86_400, "{d} {h}");
            }
        }
    }
}

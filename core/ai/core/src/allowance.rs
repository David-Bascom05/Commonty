//! GPU allowance (docs/design/ai.md, Allowance). One unit is the work of
//! 1,000 output tokens of a 3B-active model; each model's weights scale it.
//! David (answer 3): a contributor earns the full measured capacity their
//! boxes give (give-back 1.0); the base share comes only from idle
//! capacity, runs only in free slots and may wait; and it fades out once
//! GPUs are plentiful: metering of base requests stops while idle capacity
//! stays above the plentiful mark, and comes back the first month it falls
//! below. Own hardware is free. Nothing carries past a month. Every number
//! is a fleet setting.
use commonty_ai_runtime::list::Cost;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FleetSettings {
    /// share of measured capacity a box earns (answer 3: 1.0)
    pub give_back: f64,
    /// share of last month's idle units handed out as base shares
    pub base_fraction: f64,
    /// units a month every member gets at least, while the fleet is new
    pub base_floor: u64,
    /// idle units at least this many times the units spent, for a whole
    /// month: base requests stop being metered
    pub plentiful: f64,
    /// the abuse limits' month: what a member can spend at most when unmetered
    pub abuse_month: u64,
}

impl Default for FleetSettings {
    fn default() -> Self {
        FleetSettings { give_back: 1.0, base_fraction: 0.5, base_floor: 200, plentiful: 4.0, abuse_month: 200_000 }
    }
}

/// A request's cost in units, rounded up: prompt tokens are far cheaper
/// than output tokens, which run one at a time
pub fn cost(c: &Cost, prompt: u32, output: u32) -> u64 {
    let units = (f64::from(prompt) * c.prompt + f64::from(output) * c.output) / 1000.0;
    if !units.is_finite() || units <= 0.0 {
        return 0;
    }
    units.ceil() as u64
}

/// A box's capacity in units an hour, from its measured output tokens an
/// hour at its slot count and its model's output weight
pub fn capacity(tokens_an_hour: f64, c: &Cost) -> f64 {
    (tokens_an_hour / 1000.0 * c.output).max(0.0)
}

/// What a box earns its owner for a month: hours it shared within the
/// owner's cap and passed its probes
pub fn earned(capacity_an_hour: f64, available_hours: f64, cap_share: f64, s: &FleetSettings) -> u64 {
    let u = capacity_an_hour * available_hours.max(0.0) * cap_share.clamp(0.0, 1.0) * s.give_back.clamp(0.0, 1.0);
    if u.is_finite() { u.floor() as u64 } else { 0 }
}

/// Last month, summed by the controller from the boxes' hourly counts
/// (no account in any of them)
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Month {
    pub capacity: u64,
    pub spent: u64,
    pub members: u64,
}

impl Month {
    pub fn idle(&self) -> u64 {
        self.capacity.saturating_sub(self.spent)
    }

    pub fn plentiful(&self, s: &FleetSettings) -> bool {
        self.idle() as f64 >= s.plentiful * self.spent.max(1) as f64
    }
}

/// Each member's base batch for the coming month, and whether base
/// requests are metered
pub fn base_share(last: &Month, s: &FleetSettings) -> (u64, bool) {
    let from_idle = (last.idle() as f64 * s.base_fraction.clamp(0.0, 1.0) / last.members.max(1) as f64).floor() as u64;
    let batch = from_idle.max(s.base_floor);
    if last.plentiful(s) {
        (batch.max(s.abuse_month), false)
    } else {
        (batch, true)
    }
}

/// The box's classes, highest first (Queueing and scheduling on a box)
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Class {
    Base = 0,
    Earned = 1,
    Family = 2,
    Owner = 3,
}

/// Unmetered (plentiful), earned and base are scheduled as one
pub fn effective(class: Class, metered: bool) -> Class {
    if !metered && class == Class::Base { Class::Earned } else { class }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const C: Cost = Cost { prompt: 0.1, output: 1.0 };

    #[test]
    fn a_request_costs_its_tokens_rounded_up() {
        assert_eq!(cost(&C, 0, 1000), 1);
        assert_eq!(cost(&C, 2000, 1), 1);
        assert_eq!(cost(&C, 10_000, 3000), 4);
        assert_eq!(cost(&C, 0, 0), 0);
        assert_eq!(cost(&Cost { prompt: f64::NAN, output: 1.0 }, 1, 1), 0);
    }

    #[test]
    fn a_contributor_earns_the_full_measured_capacity_within_the_owners_cap() {
        let s = FleetSettings::default();
        let cap = capacity(100_000.0, &C);
        assert_eq!(cap, 100.0);
        assert_eq!(earned(cap, 720.0, 1.0, &s), 72_000);
        assert_eq!(earned(cap, 720.0, 0.5, &s), 36_000);
        assert_eq!(earned(cap, -1.0, 1.0, &s), 0);
    }

    #[test]
    fn the_base_share_follows_idle_capacity_and_fades_out_when_plentiful() {
        let s = FleetSettings::default();
        let busy = Month { capacity: 1_000_000, spent: 900_000, members: 100 };
        assert_eq!(base_share(&busy, &s), (500, true));
        let new = Month { capacity: 10_000, spent: 9_900, members: 100 };
        assert_eq!(base_share(&new, &s), (200, true), "the floor while the fleet is new");
        let plenty = Month { capacity: 10_000_000, spent: 1_000_000, members: 100 };
        let (batch, metered) = base_share(&plenty, &s);
        assert!(!metered && batch >= s.abuse_month);
        assert_eq!(effective(Class::Base, metered), Class::Earned);
        assert_eq!(effective(Class::Base, true), Class::Base);
        assert!(Class::Owner > Class::Family && Class::Family > Class::Earned && Class::Earned > Class::Base);
    }

    proptest! {
        #[test]
        fn cost_grows_with_tokens(p in 0u32..1_000_000, o in 0u32..100_000, dp in 0u32..1000, d_o in 0u32..1000) {
            prop_assert!(cost(&C, p + dp, o + d_o) >= cost(&C, p, o));
        }

        #[test]
        fn base_share_never_below_the_floor(cap in 0u64..1u64<<40, spent in 0u64..1u64<<40, members in 0u64..1_000_000) {
            let s = FleetSettings::default();
            let m = Month { capacity: cap, spent, members };
            prop_assert!(base_share(&m, &s).0 >= s.base_floor);
        }
    }
}

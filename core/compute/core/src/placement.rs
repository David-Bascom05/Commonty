// Where a member's computer, site or database may run, and what it costs
// them (docs/design/compute.md: Where things run, Allowance, The box
// owner's view). Modelled in proofs/model/Compute.
//
// - The member chooses per computer, site or database: any box (the
//   default) or "My hardware only" (their own boxes, or their
//   organisation's for what the organisation owns).
// - Another owner's box takes a member's work only if it proves with its TPM
//   that it runs genuine Commonty (so the VM, its encrypted disk and the
//   egress rules are Commonty's), and its owner has not said "My internet
//   plan doesn't allow servers".
// - A box leaving, banned or out of the fleet takes nothing new.
// - On their own boxes an owner may pin ("My hardware only") at most
//   `pin_percent` of the whole cores and memory of all their boxes together,
//   CPU and memory each: the rest stays for the fleet. Work an owner placed on "any box" that lands on their own
//   box is not pinned.
// - Own hardware is unlimited; other people's boxes are paid for from the
//   member's allowance, in one of two modes (`Mode`). A database's standby
//   copy is never charged.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Any,
    MineOnly,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BoxFacts {
    // the box is the member's own, or the owning organisation's
    pub ours: bool,
    // TPM-attested genuine Commonty release
    pub attested: bool,
    // its owner has not opted out of hosting for others
    pub hosts_for_others: bool,
    // leaving, banned or out of the fleet
    pub leaving: bool,
}

/// May this box run the member's work, by where they chose it to run?
/// (Capacity, the pin cap and the allowance are checked apart.)
pub fn may_run(choice: Choice, b: BoxFacts) -> bool {
    if b.leaving {
        return false;
    }
    if b.ours {
        return true;
    }
    match choice {
        Choice::MineOnly => false,
        Choice::Any => b.attested && b.hosts_for_others,
    }
}

/// Pinned work: "My hardware only" on the owner's own box
pub fn pinned(choice: Choice, b: BoxFacts) -> bool {
    choice == Choice::MineOnly && b.ours
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Res {
    pub cpu_millis: u64,
    pub memory: u64,
}

pub fn add(a: Res, b: Res) -> Option<Res> {
    Some(Res {
        cpu_millis: a.cpu_millis.checked_add(b.cpu_millis)?,
        memory: a.memory.checked_add(b.memory)?,
    })
}

pub fn fits(a: Res, limit: Res) -> bool {
    a.cpu_millis <= limit.cpu_millis && a.memory <= limit.memory
}

// percent of x, rounded down, without overflow
pub fn percent_of(x: u64, percent: u64) -> u64 {
    let p = if percent > 100 { 100 } else { percent };
    ((x as u128) * (p as u128) / 100) as u64
}

/// The most of this box its owner may pin
pub fn pin_limit(capacity: Res, pin_percent: u64) -> Res {
    Res {
        cpu_millis: percent_of(capacity.cpu_millis, pin_percent),
        memory: percent_of(capacity.memory, pin_percent),
    }
}

/// May the owner pin `request` more on this box, with `pinned` pinned now?
pub fn pin_allowed(capacity: Res, pinned: Res, request: Res, pin_percent: u64) -> bool {
    match add(pinned, request) {
        Some(total) => fits(total, pin_limit(capacity, pin_percent)),
        None => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    // reserved cores and memory, never sleeping, replicated across homes
    AlwaysOn,
    // the same value as CPU and memory minutes a month, spent flexibly
    Metered,
}

/// The fleet's numbers (an admin-signed setting, compute.md, Allowance)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Allowance {
    // always-on: what may run at once on other people's boxes
    pub always_on: Res,
    // metered: a month's CPU minutes (millicores x minutes / 1000) and
    // memory MiB-minutes
    pub cpu_minutes: u64,
    pub memory_mib_minutes: u64,
    // metered: what may run at once
    pub at_once: Res,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Used {
    pub cpu_minutes: u64,
    pub memory_mib_minutes: u64,
}

/// May `request` start on another owner's box, with `running` already
/// running on other people's boxes and `used` spent this month? Own hardware
/// is never asked.
pub fn admit(mode: Mode, a: Allowance, running: Res, used: Used, request: Res) -> bool {
    let total = match add(running, request) {
        Some(t) => t,
        None => return false,
    };
    match mode {
        Mode::AlwaysOn => fits(total, a.always_on),
        Mode::Metered => fits(total, a.at_once) && used.cpu_minutes < a.cpu_minutes && used.memory_mib_minutes < a.memory_mib_minutes,
    }
}

/// What `minutes` of `r` on another owner's box costs a metered member; a
/// standby copy and own hardware cost nothing
pub fn charge(used: Used, r: Res, minutes: u64, standby: bool, ours: bool) -> Used {
    if standby || ours {
        return used;
    }
    let cpu = (r.cpu_millis as u128) * (minutes as u128) / 1000;
    let mem = (r.memory as u128 / (1024 * 1024)) * (minutes as u128);
    Used {
        cpu_minutes: used.cpu_minutes.saturating_add(cpu.min(u64::MAX as u128) as u64),
        memory_mib_minutes: used.memory_mib_minutes.saturating_add(mem.min(u64::MAX as u128) as u64),
    }
}

/// Chip-in (compute.md, Allowance): a member gives part of their allowance
/// to one server, site or computer they can access. What they have given in
/// all, `given`, with `more`, stays within their own allowance for their
/// mode (`own`: always-on's cores and memory, or metered's at-once cap), and
/// what they give is theirs no longer: their own work is admitted against
/// `own` less `given`. Giving needs access to the thing, never ownership.
pub fn chip_in_allowed(may_access: bool, own: Res, given: Res, more: Res) -> bool {
    if !may_access {
        return false;
    }
    match add(given, more) {
        Some(total) => fits(total, own),
        None => false,
    }
}

/// What a member keeps for their own work after giving `given`
pub fn kept(own: Res, given: Res) -> Res {
    Res {
        cpu_millis: own.cpu_millis.saturating_sub(given.cpu_millis),
        memory: own.memory.saturating_sub(given.memory),
    }
}

/// A member's allowance in all (compute.md, Allowance): the whole of every
/// box of theirs that counts, summed, and never less than `least`
pub fn whole(boxes: &[Res], least: Res) -> Res {
    let mut cpu_millis: u64 = 0;
    let mut memory: u64 = 0;
    let mut i = 0;
    while i < boxes.len() {
        cpu_millis = cpu_millis.saturating_add(boxes[i].cpu_millis);
        memory = memory.saturating_add(boxes[i].memory);
        i += 1;
    }
    Res {
        cpu_millis: if cpu_millis < least.cpu_millis { least.cpu_millis } else { cpu_millis },
        memory: if memory < least.memory { least.memory } else { memory },
    }
}

/// What of an allowance may still be taken on other people's boxes: less what
/// the member gave to others' servers, and less all they run, wherever
pub fn elsewhere(allowance: Res, given: Res, running: Res) -> Res {
    kept(kept(allowance, given), running)
}

/// A server's or site's pool on other people's boxes: its owner's share and
/// every chip-in to it
pub fn pool(owner: Res, chipped: &[Res]) -> Option<Res> {
    let mut total = owner;
    let mut i = 0;
    while i < chipped.len() {
        total = add(total, chipped[i])?;
        i += 1;
    }
    Some(total)
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const OTHERS: BoxFacts = BoxFacts { ours: false, attested: true, hosts_for_others: true, leaving: false };
    const MINE: BoxFacts = BoxFacts { ours: true, attested: false, hosts_for_others: false, leaving: false };

    #[test]
    fn my_hardware_only_never_runs_elsewhere() {
        assert!(!may_run(Choice::MineOnly, OTHERS));
        assert!(may_run(Choice::MineOnly, MINE));
        assert!(may_run(Choice::Any, OTHERS));
        assert!(may_run(Choice::Any, MINE), "own boxes need no attestation and no opt-in");
    }

    #[test]
    fn others_must_be_genuine_and_willing() {
        assert!(!may_run(Choice::Any, BoxFacts { attested: false, ..OTHERS }));
        assert!(!may_run(Choice::Any, BoxFacts { hosts_for_others: false, ..OTHERS }));
        assert!(!may_run(Choice::Any, BoxFacts { leaving: true, ..OTHERS }));
        assert!(!may_run(Choice::MineOnly, BoxFacts { leaving: true, ..MINE }));
    }

    #[test]
    fn the_pin_cap_keeps_forty_percent_for_the_fleet() {
        let cap = Res { cpu_millis: 8000, memory: 32 << 30 };
        let half = Res { cpu_millis: 4000, memory: 16 << 30 };
        assert!(pin_allowed(cap, Res::default(), half, 60));
        assert!(!pin_allowed(cap, half, Res { cpu_millis: 1000, memory: 0 }, 60), "4.8 cores is the most");
        assert!(pin_allowed(cap, half, Res { cpu_millis: 800, memory: 0 }, 60));
        assert!(!pin_allowed(cap, Res::default(), Res { cpu_millis: u64::MAX, memory: 0 }, 60));
        assert!(pinned(Choice::MineOnly, MINE) && !pinned(Choice::Any, MINE));
    }

    #[test]
    fn allowances() {
        let a = Allowance {
            always_on: Res { cpu_millis: 2000, memory: 4 << 30 },
            cpu_minutes: 2 * 60 * 24 * 30,
            memory_mib_minutes: 4096 * 60 * 24 * 30,
            at_once: Res { cpu_millis: 8000, memory: 16 << 30 },
        };
        let one = Res { cpu_millis: 1000, memory: 2 << 30 };
        assert!(admit(Mode::AlwaysOn, a, one, Used::default(), one));
        assert!(!admit(Mode::AlwaysOn, a, add(one, one).unwrap(), Used::default(), one));
        assert!(admit(Mode::Metered, a, add(one, one).unwrap(), Used::default(), one), "metered bursts past 2 cores");
        let spent = Used { cpu_minutes: a.cpu_minutes, memory_mib_minutes: 0 };
        assert!(!admit(Mode::Metered, a, Res::default(), spent, one), "the month is spent");
        assert_eq!(charge(Used::default(), one, 60, true, false), Used::default(), "a standby is free");
        assert_eq!(charge(Used::default(), one, 60, false, true), Used::default(), "own hardware is free");
        assert_eq!(charge(Used::default(), one, 60, false, false), Used { cpu_minutes: 60, memory_mib_minutes: 2048 * 60 });
    }

    #[test]
    fn chipping_in() {
        let own = Res { cpu_millis: 2000, memory: 4 << 30 };
        let half = Res { cpu_millis: 1000, memory: 2 << 30 };
        assert!(chip_in_allowed(true, own, Res::default(), half));
        assert!(!chip_in_allowed(false, own, Res::default(), half), "only to what they can access");
        assert!(chip_in_allowed(true, own, half, half));
        assert!(!chip_in_allowed(true, own, add(half, half).unwrap(), Res { cpu_millis: 1, memory: 0 }), "never more than their own");
        assert_eq!(kept(own, half), half);
        assert_eq!(pool(half, &[half, half]), Some(Res { cpu_millis: 3000, memory: 6 << 30 }));
    }

    proptest! {
        // whatever sequence of pins is asked, those allowed never pass the cap
        #[test]
        fn pins_never_pass_the_cap(asks in proptest::collection::vec((0u64..5000, 0u64..(20u64 << 30)), 0..40), percent in 0u64..=100) {
            let cap = Res { cpu_millis: 16000, memory: 64 << 30 };
            let mut pinned = Res::default();
            for (c, m) in asks {
                let r = Res { cpu_millis: c, memory: m };
                if pin_allowed(cap, pinned, r, percent) {
                    pinned = add(pinned, r).unwrap();
                }
                prop_assert!(fits(pinned, pin_limit(cap, percent)));
            }
        }
    }
}

#[cfg(test)]
mod allowance_tests {
    use super::*;
    use proptest::prelude::*;

    fn res() -> impl Strategy<Value = Res> {
        (prop_oneof![0..100_000u64, Just(u64::MAX)], prop_oneof![0..(1u64 << 40), Just(u64::MAX)])
            .prop_map(|(cpu_millis, memory)| Res { cpu_millis, memory })
    }

    proptest! {
        // whatever is added, given and run: what may still go on others'
        // boxes, with what runs, is never past the allowance
        #[test]
        fn never_more_elsewhere_than_the_allowance_less_what_runs(boxes in prop::collection::vec(res(), 0..6), least in res(), given in res(), running in res()) {
            let all = whole(&boxes, least);
            let free = elsewhere(all, given, running);
            prop_assert!(free.cpu_millis <= all.cpu_millis.saturating_sub(running.cpu_millis));
            prop_assert!(free.memory <= all.memory.saturating_sub(running.memory));
            prop_assert!(fits(least, all));
            for b in &boxes {
                prop_assert!(fits(*b, all));
            }
        }
    }
}

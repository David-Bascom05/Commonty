//! What a server needs against what it has (games.md, Where they run, and Chip
//! in): unlimited on the owner's own boxes; on other people's, the owner's
//! allowance plus what others chipped in. The numbers come from the fleet
//! settings; nothing here is a constant of the fleet.
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Share {
    pub cores: u32,
    pub memory_mib: u32,
}

impl Share {
    pub fn plus(self, o: Share) -> Share {
        Share { cores: self.cores.saturating_add(o.cores), memory_mib: self.memory_mib.saturating_add(o.memory_mib) }
    }
    pub fn covers(self, need: Share) -> bool {
        self.cores >= need.cores && self.memory_mib >= need.memory_mib
    }
}

/// Who chipped in to one server, and how much. Members only: a guest has no
/// allowance and is refused before anything is written.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChipIns {
    given: BTreeMap<String, Share>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ChipRefused {
    // a guest, or someone not on the server
    NotAllowed,
    // more than the member has left of their own allowance
    MoreThanTheyHave,
    Nothing,
}

/// What someone sees of the chip-ins: the owner the list, everyone else the total.
#[derive(Debug, PartialEq, Eq)]
pub enum ChipView {
    Everyone(Vec<(String, Share)>, Share),
    Total(Share),
}

impl ChipIns {
    /// `left` is what the member has not yet given anywhere.
    pub fn give(&mut self, who: &str, may: bool, share: Share, left: Share) -> Result<(), ChipRefused> {
        if !may {
            return Err(ChipRefused::NotAllowed);
        }
        if share == Share::default() {
            return Err(ChipRefused::Nothing);
        }
        if !left.covers(share) {
            return Err(ChipRefused::MoreThanTheyHave);
        }
        let e = self.given.entry(who.to_string()).or_default();
        *e = e.plus(share);
        Ok(())
    }

    /// Taking back is always allowed, all of it at once.
    pub fn take_back(&mut self, who: &str) -> Share {
        self.given.remove(who).unwrap_or_default()
    }

    pub fn total(&self) -> Share {
        self.given.values().fold(Share::default(), |a, &b| a.plus(b))
    }

    pub fn view(&self, is_owner: bool) -> ChipView {
        if is_owner {
            ChipView::Everyone(self.given.iter().map(|(k, v)| (k.clone(), *v)).collect(), self.total())
        } else {
            ChipView::Total(self.total())
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Fit {
    // on the owner's own hardware: no limit
    Own,
    Fits,
    // short by this much
    Short(Share),
}

pub fn fit(need: Share, own_hardware: bool, owner_allowance: Share, chips: &ChipIns) -> Fit {
    if own_hardware {
        return Fit::Own;
    }
    let have = owner_allowance.plus(chips.total());
    if have.covers(need) {
        Fit::Fits
    } else {
        Fit::Short(Share {
            cores: need.cores.saturating_sub(have.cores),
            memory_mib: need.memory_mib.saturating_sub(have.memory_mib),
        })
    }
}

/// After someone takes back what they gave: a running server that no longer
/// fits warns its players, then saves and stops.
#[derive(Debug, PartialEq, Eq)]
pub enum AfterTakeBack {
    Runs,
    WarnThenStop,
}

pub fn after_take_back(need: Share, own_hardware: bool, owner_allowance: Share, chips: &ChipIns) -> AfterTakeBack {
    match fit(need, own_hardware, owner_allowance, chips) {
        Fit::Short(_) => AfterTakeBack::WarnThenStop,
        _ => AfterTakeBack::Runs,
    }
}

/// One running server per member on other people's boxes, to start
/// (a fleet setting); none is counted on their own hardware.
pub fn may_start_elsewhere(running_elsewhere: u32, per_member: u32) -> bool {
    running_elsewhere < per_member
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const FREE: Share = Share { cores: 2, memory_mib: 4096 };

    #[test]
    fn light_games_fit_the_free_allowance() {
        let none = ChipIns::default();
        assert_eq!(fit(Share { cores: 2, memory_mib: 2048 }, false, FREE, &none), Fit::Fits);
        assert_eq!(fit(Share { cores: 4, memory_mib: 12288 }, false, FREE, &none), Fit::Short(Share { cores: 2, memory_mib: 8192 }));
        assert_eq!(fit(Share { cores: 4, memory_mib: 12288 }, true, FREE, &none), Fit::Own);
    }

    #[test]
    fn chipping_in_and_taking_back() {
        let need = Share { cores: 2, memory_mib: 8192 };
        let mut c = ChipIns::default();
        let lots = Share { cores: 8, memory_mib: 1 << 16 };
        assert_eq!(c.give("guest", false, Share { cores: 0, memory_mib: 4096 }, lots), Err(ChipRefused::NotAllowed));
        assert_eq!(c.give("sam", true, Share { cores: 0, memory_mib: 4096 }, Share { cores: 0, memory_mib: 1024 }), Err(ChipRefused::MoreThanTheyHave));
        c.give("sam", true, Share { cores: 0, memory_mib: 2048 }, lots).unwrap();
        c.give("ana", true, Share { cores: 0, memory_mib: 2048 }, lots).unwrap();
        assert_eq!(fit(need, false, FREE, &c), Fit::Fits);
        assert_eq!(c.view(false), ChipView::Total(Share { cores: 0, memory_mib: 4096 }));
        assert!(matches!(c.view(true), ChipView::Everyone(ref v, _) if v.len() == 2));
        assert_eq!(c.take_back("sam"), Share { cores: 0, memory_mib: 2048 });
        assert_eq!(after_take_back(need, false, FREE, &c), AfterTakeBack::WarnThenStop);
        assert_eq!(after_take_back(need, true, FREE, &c), AfterTakeBack::Runs);
        assert_eq!(c.take_back("nobody"), Share::default());
    }

    proptest! {
        #[test]
        fn the_total_is_what_is_given_and_not_taken_back(gifts in proptest::collection::vec((0usize..4, 0u32..4, 0u32..4096), 0..20)) {
            let names = ["a", "b", "c", "d"];
            let lots = Share { cores: 1000, memory_mib: 1 << 30 };
            let mut c = ChipIns::default();
            let mut sum: BTreeMap<&str, Share> = BTreeMap::new();
            for (i, cores, mem) in gifts {
                let s = Share { cores, memory_mib: mem };
                if c.give(names[i], true, s, lots).is_ok() {
                    let e = sum.entry(names[i]).or_default();
                    *e = e.plus(s);
                }
            }
            let back = c.take_back("a");
            prop_assert_eq!(back, sum.remove("a").unwrap_or_default());
            prop_assert_eq!(c.total(), sum.values().fold(Share::default(), |a, &b| a.plus(b)));
        }
    }
}

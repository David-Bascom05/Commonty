// How long something deleted has waited (a backup in "Recently deleted"),
// counted by the device that would let it go, and by no other's clock: the
// time a deletion carries is from the clock of whoever deleted, which may be
// years off.
//
// The device looks now and then, and each look adds what its own clock says has
// passed since the look before, never more than STEP: a clock set from 2000 to
// today is one step and not 26 years. A clock set back adds nothing. So a
// device seldom used counts slower, and lets go later, never sooner.

use crate::history::DAY;

pub const KEPT: u64 = 30 * DAY;
// a weekend without a look still counts in full
pub const STEP: u64 = 3 * DAY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Watch {
    pub waited: u64,
    pub last: u64,
}

pub fn first_look(now: u64) -> Watch {
    Watch { waited: 0, last: now }
}

pub fn look(w: &Watch, now: u64) -> Watch {
    let passed = if now > w.last { now - w.last } else { 0 };
    let counted = if passed > STEP { STEP } else { passed };
    Watch { waited: w.waited.saturating_add(counted), last: now }
}

// One step more than is promised, so one clock put right on the way takes
// nothing from it
pub fn over(w: &Watch) -> bool {
    w.waited >= KEPT + STEP
}

// Let go only when both clocks say so: this device watched it wait long enough,
// and 30 days are over since the date the deletion itself carries. A date still
// to come keeps it.
pub fn goes(w: &Watch, deleted: u64, now: u64) -> bool {
    if over(w) && now >= deleted { now - deleted >= KEPT } else { false }
}

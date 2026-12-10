//! Where a video is converted (movies.md, Playing). A converting box sees
//! the video, so only a box whose owner can already see the library is
//! ever chosen; the viewer's own boxes first, then the library owner's,
//! then the other permitted boxes; else the device, else nowhere
//! (proofs/model/Movies/Placement.lean).
use crate::access::{can_see, Library, Members};

#[derive(Clone, Debug, PartialEq)]
pub struct BoxFacts {
    pub id: String,
    /// the account (or organisation) the box belongs to
    pub owner: String,
    /// "hosting for others" turned off by its owner (compute.md, The box
    /// owner's view)
    pub opted_out: bool,
    /// answering now
    pub up: bool,
    /// a hardware encoder (VA-API, NVENC, Quick Sync)
    pub hw_encode: bool,
    /// cores free now, in tenths
    pub spare: u32,
    /// measured upload, in Mbit/s
    pub upload: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Placement {
    Box(String),
    /// this device converts it itself
    Device,
    /// nowhere can: say so, and offer the phone-friendly copy
    Cannot,
}

/// What the viewer's situation allows.
#[derive(Clone, Debug, Default)]
pub struct Viewer {
    pub account: String,
    /// conversions this viewer runs now on boxes not their own (one at once)
    pub others_running: u32,
    /// their metered allowance has room (compute.md, Allowance)
    pub metered_room: bool,
    /// this device can convert (a computer with a converter)
    pub device_converts: bool,
}

/// May this box convert a video of this library for this viewer?
pub fn permitted(lib: &Library, m: &Members, v: &Viewer, b: &BoxFacts) -> bool {
    let own = b.owner == v.account;
    can_see(lib, &b.owner, m)
        && (own || (!b.opted_out && v.others_running == 0 && v.metered_room))
}

fn owner_of(lib: &Library) -> &str { match lib { Library::Personal(o) | Library::Shared(o) => o } }

/// The box to convert on, or the device, or nowhere.
pub fn choose(lib: &Library, m: &Members, v: &Viewer, boxes: &[BoxFacts]) -> Placement {
    let rank = |b: &BoxFacts| {
        let tier = if b.owner == v.account { 0 } else if b.owner == owner_of(lib) { 1 } else { 2 };
        (tier, !b.hw_encode, std::cmp::Reverse(b.spare), std::cmp::Reverse(b.upload), b.id.clone())
    };
    let best = boxes.iter().filter(|b| b.up && b.spare >= 10 && permitted(lib, m, v, b)).min_by_key(|b| rank(b));
    match best {
        Some(b) => Placement::Box(b.id.clone()),
        None if v.device_converts => Placement::Device,
        None => Placement::Cannot,
    }
}

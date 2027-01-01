//! This device's own network key record: its number, when a new one is
//! signed, and who must know such records before the networks change over.
//! Decisions alone: the app does what they say.
use crate::netkey::{NetKey, AHEAD};
use crate::records::{self, Facts, Key};
use crate::rules::Network;
use commonty_transport::NodeKey;
use serde::{Deserialize, Serialize};

const DAY: u64 = 24 * 3600;
/// a key is replaced at the first unlock after this
pub const KEY_FOR: u64 = 7 * DAY;

/// What this device signed last, kept beside its other state
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub number: u64,
    /// the highest it ever signed: one signed while its clock ran ahead may
    /// still be shown by somebody when its time comes
    pub highest: u64,
    /// since when the key in it is the one it is; none without a key
    pub key_since: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// the one there is
    Same,
    /// one made now
    New,
    /// none: carried by the device's own key
    None,
}

/// The number a box accepted, by the record it gave back: counted only when
/// it is this very device's, and not past a day ahead of the clock here
pub fn accepted<'a>(back: impl IntoIterator<Item = &'a NetKey>, account: &Key, device: &Key, now: u64) -> u64 {
    back.into_iter().filter(|r| r.account == *account && r.device == *device && r.number <= now.saturating_add(AHEAD)).map(|r| r.number).max().unwrap_or(0)
}

/// The next number: the clock, or one more than the last a box accepted. One
/// more than the last signed only where the clock got there already, so that
/// two signed in one second are two
pub fn number(last: &Signed, accepted: u64, now: u64) -> u64 {
    let own = if last.number <= now { last.number + 1 } else { 0 };
    now.max(accepted.saturating_add(1)).max(own)
}

/// Whether a record is signed now, and with which key. `unlocked`: just now
pub fn due(last: &Signed, want_key: bool, unlocked: bool, now: u64) -> Option<Which> {
    let old = unlocked && last.key_since.is_some_and(|s| s > now || now - s >= KEY_FOR);
    let which = match (want_key, last.key_since) {
        (false, _) => Which::None,
        (true, Some(_)) if !old => Which::Same,
        (true, _) => Which::New,
    };
    let other = want_key != last.key_since.is_some();
    let again = last.number.saturating_add(DAY) <= now;
    // one signed far ahead is outdone as soon as the clock is past it
    let outdo = last.number < last.highest && last.highest < now;
    (other || unlocked || again || outdo).then_some(which)
}

impl Signed {
    pub fn after(&self, which: Which, number: u64, now: u64) -> Signed {
        let key_since = match which {
            Which::None => None,
            Which::New => Some(now),
            Which::Same => self.key_since.or(Some(now)),
        };
        Signed { number, highest: self.highest.max(number), key_since }
    }
}

/// What a box was heard to say about these records
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoxSays {
    /// it answers on their protocol
    Knows,
    /// it is there and does not have it
    Older,
    /// not reached
    Nothing,
}

/// Everybody this device speaks to on the networks a network key carries
#[derive(Clone, Debug, Default)]
pub struct Others {
    /// the account's other devices, and whether each ever signed such a record
    pub devices: Vec<(String, bool)>,
    /// the boxes that carry something this device reaches there
    pub boxes: Vec<(String, BoxSays)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    /// the person turned it off
    Off,
    /// carried by the device's own key until these have updated, or answered
    Waits(Vec<String>),
    /// carried by the network key
    On,
}

/// By which key the networks go. Changing over waits for everybody; once
/// changed over, a box that is only away changes nothing, one that no longer
/// knows the records does
pub fn phase(on: bool, others: &Others, over: bool) -> Phase {
    if !on {
        return Phase::Off;
    }
    let waits: Vec<String> = others
        .devices
        .iter()
        .filter(|(_, knows)| !knows)
        .map(|(n, _)| n)
        .chain(others.boxes.iter().filter(|(_, s)| *s == BoxSays::Older || *s == BoxSays::Nothing && !over).map(|(n, _)| n))
        .cloned()
        .collect();
    if waits.is_empty() { Phase::On } else { Phase::Waits(waits) }
}

/// The boxes this device speaks to on the networks a network key of its own
/// would carry, by the very rule that makes them (`records::networks`): never
/// one it meets on an organisation's alone, which hears nothing of such a key,
/// nor one of a network not among `joined`: a server the person has not said
/// yes to. None: it is on no such network
pub fn boxes(mut facts: Facts, joined: &[Network], account: &Key, device: &Key) -> Option<Vec<NodeKey>> {
    // no key is this one: the networks as they would be
    let by = NodeKey([0; 32]);
    facts.net_keys.insert((*account, *device), by);
    let mut out: Option<Vec<NodeKey>> = None;
    for n in records::networks(&facts).into_iter().filter(|n| joined.iter().any(|j| j.id == n.id)) {
        for a in (0..n.nodes.len()).filter(|a| n.nodes[*a].carrier == by && n.nodes[*a].device == Some(NodeKey(*device))) {
            let out = out.get_or_insert_default();
            for b in (0..n.nodes.len()).filter(|b| n.nodes[*b].hosted && (crate::rules::may(&n, a, *b) || crate::rules::may(&n, *b, a))) {
                out.push(n.nodes[b].carrier);
            }
        }
    }
    out.map(|mut o| {
        o.sort();
        o.dedup();
        o
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;
    const YEAR: u64 = 365 * DAY;

    fn rec(device: u8, number: u64) -> NetKey {
        NetKey { account: [1; 32], device: [device; 32], key: None, number, until: number + 1 }
    }

    #[test]
    fn a_number_comes_from_the_clock_and_from_what_a_box_accepted_never_from_a_wrong_clock() {
        let mut s = Signed::default();
        assert_eq!(number(&s, 0, NOW), NOW);
        assert_eq!(number(&s, NOW + 50, NOW), NOW + 51, "a little ahead, and accepted");
        s = s.after(Which::None, NOW, NOW);
        assert_eq!(number(&s, 0, NOW), NOW + 1, "two in one second are two");
        // the clock ran a year ahead, and every box refused what it signed
        s = s.after(Which::None, NOW + YEAR, NOW + YEAR);
        assert_eq!(number(&s, NOW, NOW + 60), NOW + 60, "taken at once when the clock is right");
        // no box moves it: another's record, or one far ahead
        let back = [rec(2, NOW + 5), rec(3, NOW + 9), rec(2, NOW + AHEAD + 1), NetKey { account: [9; 32], ..rec(2, NOW + 8) }];
        assert_eq!(accepted(&back, &[1; 32], &[2; 32], NOW), NOW + 5);
    }

    #[test]
    fn one_signed_ahead_is_outdone_when_the_clock_gets_there() {
        let s = Signed::default().after(Which::New, NOW + YEAR, NOW + YEAR).after(Which::New, NOW, NOW);
        assert_eq!((s.number, s.highest), (NOW, NOW + YEAR));
        assert_eq!(due(&s, true, false, NOW + 60), None);
        // signed a few hours before that time, and again as soon as it is past
        let s = s.after(Which::Same, NOW + YEAR - 60, NOW + YEAR - 60);
        assert_eq!(due(&s, true, false, NOW + YEAR), None);
        assert!(due(&s, true, false, NOW + YEAR + 1).is_some());
        assert!(number(&s, 0, NOW + YEAR + 1) > s.highest);
    }

    #[test]
    fn a_record_is_signed_at_every_unlock_every_day_and_when_the_key_changes() {
        let s = Signed::default().after(Which::New, NOW, NOW);
        assert_eq!(due(&s, true, false, NOW + 60), None);
        assert_eq!(due(&s, true, true, NOW + 60), Some(Which::Same));
        assert_eq!(due(&s, true, false, NOW + DAY), Some(Which::Same));
        assert_eq!(due(&s, false, false, NOW + 60), Some(Which::None), "turned off, or back");
        // replaced after seven days, at an unlock and not in use
        assert_eq!(due(&s, true, false, NOW + KEY_FOR), Some(Which::Same));
        assert_eq!(due(&s, true, true, NOW + KEY_FOR), Some(Which::New));
        assert_eq!(due(&s, true, true, NOW - DAY), Some(Which::New), "made by a clock that ran ahead");
        let none = Signed::default().after(Which::None, NOW, NOW);
        assert_eq!(due(&none, true, false, NOW + 60), Some(Which::New));
        assert_eq!(due(&none, false, false, NOW + 60), None);
        assert_eq!(due(&Signed::default(), false, false, NOW), Some(Which::None), "the first says it knows");
    }

    #[test]
    fn the_networks_change_over_when_everybody_knows_and_back_when_one_does_not() {
        let all = |phone: bool, b: BoxSays| Others { devices: vec![("Old phone".into(), phone)], boxes: vec![("attic".into(), b), ("shed".into(), BoxSays::Knows)] };
        let waits = |n: &[&str]| Phase::Waits(n.iter().map(|s| s.to_string()).collect());
        assert_eq!(phase(true, &all(false, BoxSays::Older), false), waits(&["Old phone", "attic"]));
        assert_eq!(phase(true, &all(true, BoxSays::Nothing), false), waits(&["attic"]), "not heard is not known");
        assert_eq!(phase(true, &all(true, BoxSays::Knows), false), Phase::On);
        assert_eq!(phase(true, &all(true, BoxSays::Nothing), true), Phase::On, "a box that is away");
        assert_eq!(phase(true, &all(true, BoxSays::Older), true), waits(&["attic"]), "it went back a release");
        assert_eq!(phase(true, &all(false, BoxSays::Knows), true), waits(&["Old phone"]), "one added with an older app");
        assert_eq!(phase(false, &all(true, BoxSays::Knows), true), Phase::Off);
        assert_eq!(phase(true, &Others::default(), false), Phase::On);
    }
}

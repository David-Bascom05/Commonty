// What a device has of each document, by each writing device's sequence
// numbers: repeated objects change nothing (T9), gaps are named (T8), and a
// snapshot is checked against the updates it claims to cover (T7).

use crate::update::DeviceKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    // every sequence number at or below `upto` is had
    upto: BTreeMap<DeviceKey, u64>,
    above: BTreeMap<DeviceKey, BTreeSet<u64>>,
}

// how far past what a device has a sequence number may jump: a device
// flushes at most every two seconds, so this is days of edits held back
pub const MAX_AHEAD: u64 = 100_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Take {
    New,
    Again,
    // refused: too far past what is had, not counted
    TooFar,
}

impl Seen {
    // sequence numbers start at 1
    pub fn take(&mut self, d: &DeviceKey, seq: u64) -> Take {
        let have = self.upto.get(d).copied().unwrap_or(0);
        if seq <= have {
            return Take::Again;
        }
        if seq - have > MAX_AHEAD {
            return Take::TooFar;
        }
        let upto = self.upto.entry(*d).or_insert(0);
        let above = self.above.entry(*d).or_default();
        if !above.insert(seq) {
            return Take::Again;
        }
        while above.remove(&(*upto + 1)) {
            *upto += 1;
        }
        Take::New
    }

    pub fn has(&self, d: &DeviceKey, seq: u64) -> bool {
        self.upto.get(d).is_some_and(|u| seq <= *u) || self.above.get(d).is_some_and(|a| a.contains(&seq))
    }

    // the runs of sequence numbers missing below the highest seen of each
    // device, as inclusive ranges: one entry per run, however long
    pub fn gaps(&self) -> Vec<(DeviceKey, u64, u64)> {
        let mut out = vec![];
        for (d, a) in &self.above {
            let mut next = self.upto.get(d).copied().unwrap_or(0) + 1;
            for s in a {
                if *s > next {
                    out.push((*d, next, s - 1));
                }
                next = s + 1;
            }
        }
        out
    }

    // a snapshot's claim: each device's updates up to this number
    pub fn covers(&self, claim: &BTreeMap<DeviceKey, u64>) -> bool {
        claim.iter().all(|(d, s)| self.upto.get(d).is_some_and(|u| u >= s))
    }

    // after loading a snapshot the device has what it covers
    pub fn take_snapshot(&mut self, claim: &BTreeMap<DeviceKey, u64>) {
        for (d, s) in claim {
            let u = self.upto.entry(*d).or_insert(0);
            if *s > *u {
                *u = *s;
            }
            if let Some(a) = self.above.get_mut(d) {
                a.retain(|x| x > s);
                while a.remove(&(*u + 1)) {
                    *u += 1;
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SnapshotClaim {
    pub covers: BTreeMap<DeviceKey, u64>,
    // a hash of the document's state at that version, as the engine renders
    // it canonically
    pub state_hash: [u8; 32],
}

pub fn version_hash(covers: &BTreeMap<DeviceKey, u64>) -> [u8; 32] {
    let mut h = blake3::Hasher::new_derive_key("commonty pages version v1");
    for (d, s) in covers {
        h.update(d);
        h.update(&s.to_le_bytes());
    }
    *h.finalize().as_bytes()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    // the device holds the updates and its state there matches
    Matches,
    // it holds them and the state differs: flag it, never use the snapshot
    Rewritten,
    // it lacks some of them: it can neither confirm nor refute
    CannotCheck,
    // older than what the device already has: ignored (T9)
    Older,
}

// `mine` is the hash of this device's own state at the claimed version, when
// it holds every update the claim covers
pub fn judge(seen: &Seen, claim: &SnapshotClaim, mine: Option<[u8; 32]>) -> Verdict {
    let dominated = claim.covers.iter().all(|(d, s)| seen.upto.get(d).is_some_and(|u| u >= s));
    let newer = seen.upto.iter().any(|(d, u)| claim.covers.get(d).map_or(*u > 0, |s| s < u));
    if dominated && newer {
        if let Some(m) = mine {
            return if m == claim.state_hash { Verdict::Older } else { Verdict::Rewritten };
        }
        return Verdict::Older;
    }
    if !seen.covers(&claim.covers) {
        return Verdict::CannotCheck;
    }
    match mine {
        Some(m) if m == claim.state_hash => Verdict::Matches,
        Some(_) => Verdict::Rewritten,
        None => Verdict::CannotCheck,
    }
}

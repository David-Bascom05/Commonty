// What a device has of each document, by each writing device's sequence
// numbers: repeated objects change nothing (T9), gaps are named (T8), and a
// snapshot is checked against the updates it claims to cover (T7).

use crate::update::DeviceKey;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seen {
    // every sequence number at or below `upto` is had: taken as an update the
    // device signed
    upto: BTreeMap<DeviceKey, u64>,
    above: BTreeMap<DeviceKey, BTreeSet<u64>>,
    // what snapshots this device took say each device had made. A claim is
    // someone's word, kept apart from `upto`: it covers a range (so it is not
    // fetched again) but never makes a real update look already seen
    #[serde(default)]
    claimed: BTreeMap<DeviceKey, u64>,
}

// a snapshot's claim refused, as a whole
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotRefused {
    // a device's number further past what is known of it than any device flushes
    TooFar { device: DeviceKey, claimed: u64, limit: Option<u64> },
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
    // the highest number known of a device: taken as its own update, or claimed
    fn floor(&self, d: &DeviceKey) -> u64 {
        self.upto.get(d).copied().unwrap_or(0).max(self.claimed.get(d).copied().unwrap_or(0))
    }

    // sequence numbers start at 1
    pub fn take(&mut self, d: &DeviceKey, seq: u64) -> Take {
        let have = self.upto.get(d).copied().unwrap_or(0);
        // only an update really taken is "again": a claim of a snapshot never is
        if seq <= have {
            return Take::Again;
        }
        if seq - self.floor(d).min(seq) > MAX_AHEAD {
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

    // had as an update, or covered by a snapshot this device took
    pub fn has(&self, d: &DeviceKey, seq: u64) -> bool {
        self.upto.get(d).is_some_and(|u| seq <= *u) || self.above.get(d).is_some_and(|a| a.contains(&seq)) || self.claimed.get(d).is_some_and(|c| seq <= *c)
    }

    // what snapshots claim and this device never held, by device: from the
    // first number not held to the claim. For a caller that wants to fetch
    // and check it; a claim is never taken as held
    pub fn to_fetch(&self) -> Vec<(DeviceKey, u64, u64)> {
        self.claimed
            .iter()
            .filter_map(|(d, c)| {
                let have = self.upto.get(d).copied().unwrap_or(0);
                (*c > have).then(|| (*d, have.saturating_add(1), *c))
            })
            .collect()
    }

    // the runs of sequence numbers missing below the highest seen of each
    // device, as inclusive ranges: one entry per run, however long
    pub fn gaps(&self) -> Vec<(DeviceKey, u64, u64)> {
        let mut out = vec![];
        for (d, a) in &self.above {
            // what a snapshot covers is not missing
            let mut next = self.floor(d).saturating_add(1);
            for s in a {
                if *s > next {
                    out.push((*d, next, s - 1));
                }
                next = next.max(s.saturating_add(1));
            }
        }
        out
    }

    // a snapshot's claim: each device's updates up to this number
    pub fn covers(&self, claim: &BTreeMap<DeviceKey, u64>) -> bool {
        claim.iter().all(|(d, s)| self.upto.get(d).is_some_and(|u| u >= s) || self.claimed.get(d).is_some_and(|c| c >= s))
    }

    // After loading a snapshot the device has what it covers, as claimed. The
    // whole claim is checked before anything changes: a device's number may
    // be no further past what is known of it than an update's may (MAX_AHEAD,
    // the sum checked), and a claim that is not refused as one. A claim never
    // lifts what was taken as an update, so it can never make a real update
    // that comes later look already seen
    pub fn take_snapshot(&mut self, claim: &BTreeMap<DeviceKey, u64>) -> Result<(), SnapshotRefused> {
        for (d, s) in claim {
            let limit = self.floor(d).checked_add(MAX_AHEAD);
            if limit.is_none_or(|l| *s > l) {
                return Err(SnapshotRefused::TooFar { device: *d, claimed: *s, limit });
            }
        }
        for (d, s) in claim {
            let c = self.claimed.entry(*d).or_insert(0);
            *c = (*c).max(*s);
        }
        Ok(())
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

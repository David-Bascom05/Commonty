// Who may be in a set's group, at a place in the access record and the names
// log: the listed ways of every account the record gives the set to there.
// Both are what the device fetched and checked whole (Users::state,
// Users::access_read); a place beyond them is not known yet, never guessed.
//
// Commits are read in order and their places only move forwards, so the
// record is folded and the names log applied forwards once, each place's
// answer kept; a place behind both (another set's older commit) is worked out
// from the start again.

use commonty_accounts_core::access::{keys_for, same_where, Access, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::mls::place_bytes;
use commonty_accounts_worker::orgs::{check_chain, Checker, Stored};
use commonty_accounts_worker::service::State;
use commonty_accounts_worker::wire::{to_entry, Kind, Record};
use std::collections::{BTreeMap, BTreeSet};

// record folds kept for places asked for, the newest
const SNAPS: usize = 32;

type GroupPosition = (u64, u64, Vec<u8>);
type GroupMembers = (u64, BTreeSet<Key>);

pub struct Truth<'a> {
    owner: Key,
    names: &'a [Record],
    record: Key,
    changes: &'a [Stored],
    // the record folded forwards, and the names log applied forwards
    ck: Checker,
    st: State,
    applied: u64,
    snaps: BTreeMap<u64, Access>,
    // (record length, names length, place) -> the set's epoch and its holders' ways
    seen: BTreeMap<GroupPosition, GroupMembers>,
}

impl<'a> Truth<'a> {
    pub fn new(owner: Key, names: &'a [Record], record: Key, changes: &'a [Stored]) -> Truth<'a> {
        Truth {
            owner,
            names,
            record,
            changes,
            ck: Checker::new(&owner, None, &record),
            st: State::new(owner),
            applied: 0,
            snaps: BTreeMap::new(),
            seen: BTreeMap::new(),
        }
    }

    // the newest place the device holds
    pub fn newest(&self) -> (u64, u64) {
        (self.changes.len() as u64, self.names.len() as u64)
    }

    fn fold(&mut self, record: u64) -> Result<Access, String> {
        if let Some(a) = self.snaps.get(&record) {
            return Ok(a.clone());
        }
        let bad = |m: String| format!("the record does not fold there: {m}");
        let a = if record >= self.ck.len() {
            while self.ck.len() < record {
                let s = &self.changes[self.ck.len() as usize];
                self.ck.feed(self.names, s, u64::MAX).map_err(|f| bad(f.message()))?;
            }
            self.ck.access().cloned().ok_or_else(|| bad("empty".into()))?
        } else {
            check_chain(&self.owner, None, self.names, &self.record, &self.changes[..record as usize], u64::MAX)
                .map_err(|f| bad(f.message()))?
                .access
        };
        if self.snaps.len() >= SNAPS {
            if let Some(first) = self.snaps.keys().next().copied() {
                self.snaps.remove(&first);
            }
        }
        self.snaps.insert(record, a.clone());
        Ok(a)
    }

    fn apply(st: &mut State, owner: &Key, names: &[Record], from: u64, to: u64) -> Result<(), String> {
        for i in from..to {
            let r = &names[i as usize];
            let kind = Kind::from_path(&r.signed.action).ok_or("a names log record of no kind")?;
            let p = to_entry(owner, kind, &r.signed, r.at).map_err(|m| format!("{m:?}"))?;
            st.apply_at(&p.act, &p.by, i).map_err(|f| f.message())?;
        }
        Ok(())
    }

    // The set's record epoch at that place and the ways that may be in its
    // group; None when the device does not hold that place yet, an error when
    // the place makes no sense (a names log too short for the record there).
    pub fn holders(&mut self, record: u64, names: u64, set: &Where) -> Result<Option<(u64, BTreeSet<Key>)>, String> {
        if record == 0 || record > self.changes.len() as u64 || names > self.names.len() as u64 {
            return Ok(None);
        }
        let key = (record, names, place_bytes(set));
        if let Some(h) = self.seen.get(&key) {
            return Ok(Some(h.clone()));
        }
        // every change up to there came in with no more of the names log
        if self.changes[record as usize - 1].names_at > names {
            return Err("the record does not fold there: a names log too short for it".into());
        }
        let a = self.fold(record)?;
        let Some(ks) = a.keys.iter().find(|k| same_where(&k.at, set)) else {
            return Err("the set is not in the record there".into());
        };
        let epoch = ks.epoch;
        let older;
        let st = if names >= self.applied {
            Self::apply(&mut self.st, &self.owner, self.names, self.applied, names)?;
            self.applied = names;
            &self.st
        } else {
            let mut s = State::new(self.owner);
            Self::apply(&mut s, &self.owner, self.names, 0, names)?;
            older = s;
            &older
        };
        let mut ways = BTreeSet::new();
        for w in &st.signin.accounts {
            if keys_for(&a, &w.account).iter().any(|k| same_where(&k.at, set)) {
                ways.extend(w.ways.iter().map(|w| w.key));
            }
        }
        self.seen.insert(key, (epoch, ways.clone()));
        Ok(Some((epoch, ways)))
    }
}

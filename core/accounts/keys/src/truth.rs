// Who may be in a set's group, at a place in the access record and the names
// log: the listed ways of every account the record gives the set to there.
// Both are what the device fetched and checked whole (Users::state,
// Users::access_read); a place beyond them is not known yet, never guessed.

use commonty_accounts_core::access::{keys_for, same_where, Access, Where};
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::orgs::{check_chain, Stored};
use commonty_accounts_worker::service::State;
use commonty_accounts_worker::wire::{to_entry, Kind, Record};
use std::collections::{BTreeMap, BTreeSet};

pub struct Truth<'a> {
    owner: Key,
    names: &'a [Record],
    record: Key,
    changes: &'a [Stored],
    // (record length, names length) -> the set epochs and their holders' ways
    seen: BTreeMap<(u64, u64), (Access, State)>,
}

impl<'a> Truth<'a> {
    pub fn new(owner: Key, names: &'a [Record], record: Key, changes: &'a [Stored]) -> Truth<'a> {
        Truth {
            owner,
            names,
            record,
            changes,
            seen: BTreeMap::new(),
        }
    }

    // the newest place the device holds
    pub fn newest(&self) -> (u64, u64) {
        (self.changes.len() as u64, self.names.len() as u64)
    }

    fn at(&mut self, record: u64, names: u64) -> Result<Option<&(Access, State)>, String> {
        if record == 0 || record > self.changes.len() as u64 || names > self.names.len() as u64 {
            return Ok(None);
        }
        if !self.seen.contains_key(&(record, names)) {
            let ch = check_chain(&self.owner, None, &self.names[..names as usize], &self.record, &self.changes[..record as usize], u64::MAX)
                .map_err(|f| format!("the record does not fold there: {}", f.message()))?;
            let mut st = State::new(self.owner);
            for (i, r) in self.names[..names as usize].iter().enumerate() {
                let kind = Kind::from_path(&r.signed.action).ok_or("a names log record of no kind")?;
                let p = to_entry(&self.owner, kind, &r.signed, r.at).map_err(|m| format!("{m:?}"))?;
                st.apply_at(&p.act, &p.by, i as u64).map_err(|f| f.message())?;
            }
            self.seen.insert((record, names), (ch.access, st));
        }
        Ok(self.seen.get(&(record, names)))
    }

    // The set's record epoch at that place and the ways that may be in its
    // group; None when the device does not hold that place yet, an error when
    // the place makes no sense (a names log too short for the record there).
    pub fn holders(&mut self, record: u64, names: u64, set: &Where) -> Result<Option<(u64, BTreeSet<Key>)>, String> {
        let Some((a, st)) = self.at(record, names)? else {
            return Ok(None);
        };
        let Some(ks) = a.keys.iter().find(|k| same_where(&k.at, set)) else {
            return Err("the set is not in the record there".into());
        };
        let mut ways = BTreeSet::new();
        for w in &st.signin.accounts {
            if keys_for(a, &w.account).iter().any(|k| same_where(&k.at, set)) {
                ways.extend(w.ways.iter().map(|w| w.key));
            }
        }
        Ok(Some((ks.epoch, ways)))
    }
}

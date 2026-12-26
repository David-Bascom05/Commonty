//! A game server's invite list, changed by any of its owner's devices
//! (docs/design/games.md, Friends' servers). The box goes by the newest list, whole:
//! of two that devices signed without knowing of each other the later one wins, and
//! what the other changed is lost. So each device keeps what it changed, and on which
//! lists it knew of then, in one file of its own beside the person's others. Where the
//! newest list was made without knowing of a change, that change is made on it: a
//! removal always, and somebody let in unless a removal says otherwise.
//!
//! A list signed by an earlier version of the app has no such note. What it left out
//! may be a removal, so nobody is let in again past it.
use crate::device::Device;
use crate::privnet::ServerList;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const FOLDER: &str = ".commonty/people-lists/";
/// Changes one device keeps for one server; the oldest go
const MOST: usize = 64;

type Key = [u8; 32];

/// How somebody stands on the list. Of two that do not know of each other the
/// lower counts
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Stand {
    Off,
    Invited,
    Manager,
}

/// What one signed list changed
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub version: u64,
    /// the lists it was made knowing of, by id, with their versions
    pub knew: BTreeMap<String, u64>,
    /// by account in hex
    pub set: BTreeMap<String, Stand>,
}

/// The changes of one server's list, by the id of the list each was signed in
pub type Changes = BTreeMap<String, Change>;

/// A list as it is held: its id and its version
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    pub id: String,
    pub version: u64,
    pub list: ServerList,
}

// The lists `id` was made knowing of, itself among them, and those of them no
// change is here for: what came before those is not known
fn past(all: &Changes, id: &str, version: u64) -> (BTreeSet<String>, BTreeMap<String, u64>) {
    let (mut known, mut ends, mut left) = (BTreeSet::new(), BTreeMap::new(), vec![(id.to_string(), version)]);
    while let Some((id, version)) = left.pop() {
        match all.get(&id) {
            None => drop(ends.insert(id, version)),
            Some(c) => {
                if known.insert(id) {
                    left.extend(c.knew.iter().map(|(k, v)| (k.clone(), *v)));
                }
            }
        }
    }
    (known, ends)
}

/// How those stand whom the list `held` was signed without knowing of a change to,
/// and the changes that are in the list once they do
pub fn missed(all: &Changes, held: &Held) -> (BTreeMap<String, Stand>, BTreeSet<String>) {
    let (known, ends) = past(all, &held.id, held.version);
    // one older than a list nothing is known of may be what that was made from
    let missed: BTreeSet<&String> = all.iter().filter(|(id, c)| !known.contains(*id) && ends.values().all(|v| c.version >= *v)).map(|(id, _)| id).collect();
    let who: BTreeSet<&String> = missed.iter().flat_map(|id| all[*id].set.keys()).collect();
    let (mut out, mut unsure) = (BTreeMap::new(), BTreeSet::new());
    for w in who {
        let about: Vec<(&String, &Change, _)> = all.iter()
            .filter(|(id, c)| c.set.contains_key(w) && (known.contains(*id) || missed.contains(id)))
            .map(|(id, c)| (id, c, past(all, id, c.version)))
            .collect();
        // the last word, or words where none knew of the other
        let last: Vec<_> = about.iter().filter(|(id, ..)| !about.iter().any(|(other, _, p)| other != id && p.0.contains(*id))).collect();
        let Some(stand) = last.iter().map(|(_, c, _)| c.set[w]).min() else { continue };
        // a list without a note may have taken them off
        let sure = last.iter().all(|(id, _, p)| known.contains(*id) || ends.keys().all(|e| p.0.contains(e) || p.1.contains_key(e)));
        if stand == Stand::Off || sure {
            out.insert(w.clone(), stand);
        } else {
            unsure.insert(w);
        }
    }
    let waits = |id: &String| !known.contains(id) && (!missed.contains(id) || all[id].set.keys().any(|w| unsure.contains(w)));
    let taken = all.keys().filter(|id| !past(all, id, 0).0.iter().any(waits)).cloned().collect();
    (out, taken)
}

fn set(list: &ServerList, who: impl Iterator<Item = (Key, Stand)>) -> ServerList {
    let mut l = list.clone();
    for (k, stand) in who {
        let (invited, manager) = (l.invited.contains(&k), l.managers.contains(&k));
        if (invited, manager) == (stand == Stand::Invited, stand == Stand::Manager) {
            continue;
        }
        l.invited.retain(|x| *x != k);
        l.managers.retain(|x| *x != k);
        match stand {
            Stand::Off => {}
            Stand::Invited => l.invited.push(k),
            Stand::Manager => l.managers.push(k),
        }
    }
    l
}

fn joined(all: &Changes, held: &Held) -> (ServerList, BTreeSet<String>) {
    let (stands, taken) = missed(all, held);
    (set(&held.list, stands.into_iter().filter_map(|(w, s)| Some((commonty_accounts::users::hex32(&w).ok()?, s)))), taken)
}

/// The list after a change to `held`, and what to keep of the change
pub fn next(all: &Changes, held: Option<&Held>, who: &[(Key, Stand)], now: u64) -> (ServerList, Change) {
    // a first list starts empty: what is here may be of a server of that name before it
    let (list, taken) = held.map_or_else(|| (ServerList::default(), all.keys().cloned().collect()), |h| joined(all, h));
    // what waits for another device's note is not said to be known: it would be lost
    let mut knew: BTreeMap<String, u64> = taken.iter()
        .filter(|id| !taken.iter().any(|t| all[t].knew.contains_key(*id)))
        .map(|id| (id.clone(), all[id].version)).collect();
    knew.extend(held.map(|h| (h.id.clone(), h.version)));
    // never below the clock, so a list made on another device is passed
    let version = all.values().map(|c| c.version).chain(knew.values().copied()).max().map_or(0, |v| v.saturating_add(1)).max(now);
    (set(&list, who.iter().copied()), Change { version, knew, set: who.iter().map(|(k, s)| (hex::encode(k), *s)).collect() })
}

type File = BTreeMap<String, Changes>;

impl Device {
    // this device's own file, its name, and what all of them say
    fn list_changes(&self) -> Result<(String, File, File), String> {
        let own = self.with_client(|c| Ok(format!("{FOLDER}{}", hex::encode(c.device_key().public()))))?;
        let mut names = self.with_client(|c| Ok(c.list().into_iter().map(|l| l.name).filter(|n| n.starts_with(FOLDER)).collect::<Vec<_>>()))?;
        // saved while a sync has the storage: not in its list yet
        if !names.contains(&own) && self.file_exists(&own)? {
            names.push(own.clone());
        }
        let (mut mine, mut all) = (File::new(), File::new());
        for n in names {
            let f: File = serde_json::from_slice(&self.get_file(&n)?).map_err(|e| format!("what changed on the invite lists cannot be read: {e}"))?;
            for (server, c) in &f {
                all.entry(server.clone()).or_default().extend(c.clone());
            }
            if n == own {
                mine = f;
            }
        }
        Ok((own, mine, all))
    }

    /// The invite list of this account's game server `name` changed for `who`,
    /// signed by this device and handed to its box at once: the network goes by
    /// the box's. With `Privnet::one_list` held since the list was looked at
    pub fn change_invites(&self, name: &str, who: &[(Key, Stand)]) -> Result<(), String> {
        let (account, view) = (self.account_key()?, self.read_copy()?);
        let held = self.privnet.newest_list(&account, name);
        // the list is changed whatever becomes of the note: somebody may be taken off
        let kept = self.list_changes().inspect_err(|e| eprintln!("games: {e}")).ok();
        let none = Changes::new();
        let all = kept.as_ref().and_then(|(_, _, all)| all.get(name)).unwrap_or(&none);
        let (list, change) = next(all, held.as_ref(), who, crate::device::now());
        let (id, rec) = self.privnet.signed_list(&account, name, &list, change.version, view.device_key().as_ref())?;
        // noted before it goes: stopped between the two, it is made after all
        if let Some((own, mut mine, _)) = kept {
            let of = mine.entry(name.to_string()).or_default();
            of.insert(id, change);
            while of.len() > MOST {
                let oldest = of.iter().min_by_key(|(id, c)| (c.version, (*id).clone())).map(|(id, _)| id.clone());
                oldest.and_then(|id| of.remove(&id));
            }
            let saved = serde_json::to_vec(&mine).map_err(|e| e.to_string()).and_then(|b| self.by("people").save_file(&own, &b));
            if let Err(e) = saved {
                eprintln!("games: what changed on an invite list is not noted: {e}");
            }
        }
        self.privnet.set_invites(rec);
        self.offer_records();
        Ok(())
    }

    /// Each server's list made again where the newest was signed without knowing
    /// of a change another device made
    pub fn join_invites(&self) -> Result<(), String> {
        let account = self.account_key()?;
        for (name, all) in self.list_changes()?.2 {
            let _one = self.privnet.one_list();
            let Some(held) = self.privnet.newest_list(&account, &name).filter(|_| self.privnet.has_server(&account, &name)) else { continue };
            if joined(&all, &held).0 != held.list {
                self.change_invites(&name, &[])?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Key = [1; 32];
    const B: Key = [2; 32];
    const C: Key = [3; 32];

    // a device: the changes it knows of, and the list it holds
    #[derive(Clone, Default)]
    struct Dev {
        all: Changes,
        held: Option<Held>,
        name: &'static str,
        n: u32,
    }

    impl Dev {
        fn change(&mut self, who: &[(Key, Stand)], now: u64) {
            let (list, c) = next(&self.all, self.held.as_ref(), who, now);
            self.n += 1;
            let id = format!("{}{}", self.name, self.n);
            self.held = Some(Held { id: id.clone(), version: c.version, list });
            self.all.insert(id, c);
        }
        fn join(&mut self, now: u64) {
            if self.held.as_ref().is_some_and(|h| joined(&self.all, h).0 != h.list) {
                self.change(&[], now);
            }
        }
        // the newest list, as from a box, and the other's file
        fn hears(&mut self, of: &Dev, file: bool) {
            if let Some(h) = of.held.clone().filter(|h| self.held.as_ref().is_none_or(|m| h.version > m.version)) {
                self.held = Some(h);
            }
            if file {
                self.all.extend(of.all.clone());
            }
        }
        fn on(&self) -> Vec<Key> {
            let mut v = self.held.as_ref().unwrap().list.invited.clone();
            v.sort();
            v
        }
    }

    fn two() -> (Dev, Dev) {
        (Dev { name: "x", ..Dev::default() }, Dev { name: "y", ..Dev::default() })
    }

    // both hear of each other until nothing changes
    fn settle(x: &mut Dev, y: &mut Dev, now: u64) {
        for i in 0..6 {
            let was = x.clone();
            x.hears(y, true);
            y.hears(&was, true);
            x.join(now + i);
            y.join(now + i);
        }
        assert_eq!(x.on(), y.on());
    }

    #[test]
    fn two_devices_that_each_let_somebody_in_let_both_in() {
        for (at_x, at_y) in [(10, 10), (10, 11), (11, 10)] {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited)], at_x);
            y.change(&[(B, Stand::Invited)], at_y);
            settle(&mut x, &mut y, 20);
            assert_eq!(x.on(), [A, B]);
        }
    }

    #[test]
    fn a_removal_wins_over_what_did_not_know_of_it_and_not_over_what_did() {
        for later in [false, true] {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited), (B, Stand::Invited)], 1);
            settle(&mut x, &mut y, 2);
            // one takes A off, the other lets C in, or A in again, without knowing
            x.change(&[(A, Stand::Off)], 10 + u64::from(later) * 2);
            y.change(&[(C, Stand::Invited), (A, Stand::Invited)], 11);
            settle(&mut x, &mut y, 20);
            assert_eq!(x.on(), [B, C]);
            y.change(&[(A, Stand::Invited)], 30);
            settle(&mut x, &mut y, 31);
            assert_eq!(x.on(), [A, B, C], "invited again by hand");
        }
    }

    // The list of a removal comes before its note: nobody is let in again meanwhile
    #[test]
    fn who_is_missing_from_a_list_nothing_is_known_of_is_not_let_in_again() {
        let (mut x, mut y) = two();
        x.change(&[(A, Stand::Invited)], 1);
        settle(&mut x, &mut y, 2);
        y.change(&[(A, Stand::Off)], 10);
        // x lets B in without knowing, and the later list, y's next, comes alone
        x.change(&[(B, Stand::Invited)], 11);
        y.change(&[(C, Stand::Invited)], 12);
        x.hears(&y, false);
        x.join(13);
        assert_eq!(x.on(), [C]);
        settle(&mut x, &mut y, 14);
        assert_eq!(x.on(), [B, C]);
    }

    // A server deleted and one of its name made again: nobody of the first is on it
    #[test]
    fn a_first_list_starts_empty() {
        let (mut x, mut y) = two();
        x.change(&[(A, Stand::Invited)], 1);
        x.held = None;
        x.change(&[(B, Stand::Invited)], 5);
        settle(&mut x, &mut y, 6);
        assert_eq!(x.on(), [B]);
    }

    // Any order of changes and of what is heard ends the same on both, and who was
    // taken off last, or beside being let in, is on neither
    #[test]
    fn any_order_ends_the_same_on_both() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut roll = |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for _ in 0..3000 {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited)], 1);
            for t in 2..12 {
                let was = x.clone();
                match roll(5) {
                    0 => x.hears(&y, roll(2) == 0),
                    1 => y.hears(&was, roll(2) == 0),
                    n => {
                        let d = if n == 2 { &mut x } else { &mut y };
                        d.change(&[([A, B, C][roll(3) as usize], if roll(2) == 0 { Stand::Off } else { Stand::Invited })], t);
                    }
                }
            }
            settle(&mut x, &mut y, 50);
            let all = &x.all;
            for k in [A, B, C] {
                let k_hex = hex::encode(k);
                let about: Vec<_> = all.iter().filter(|(_, c)| c.set.contains_key(&k_hex)).collect();
                let off_stands = about.iter().any(|(id, c)| c.set[&k_hex] == Stand::Off && !about.iter().any(|(o, oc)| o != id && past(all, o, oc.version).0.contains(*id)));
                assert!(!off_stands || !x.on().contains(&k), "{all:#?}");
            }
        }
    }
}

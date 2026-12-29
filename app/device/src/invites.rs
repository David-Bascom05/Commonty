//! A game server's invite list, changed by any of its owner's devices
//! (docs/design/games.md, Friends' servers). The box goes by the newest list, whole:
//! of two that devices signed without knowing of each other the later one wins, and
//! what the other changed is lost. So each device keeps what it changed, and on which
//! lists it knew of then, in one file of its own beside the person's others. Where the
//! newest list was made without knowing of a change, that change is made on it: a
//! removal always, and somebody let in unless a removal says otherwise.
//!
//! A list signed by an earlier version of the app has no such note, and one's note may
//! come after it. What such a list left out may be a removal, so nobody is let in again
//! past it; whom it has on it though they were taken off before goes, once the note had
//! time to come.
//!
//! A server of a name an earlier one had starts afresh: whoever was let in without
//! knowing that the earlier one is gone was let in there.
use crate::device::Device;
use crate::privnet::ServerList;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

pub const FOLDER: &str = ".commonty/people-lists/";
/// Changes one device keeps for one server
const MOST: usize = 64;
/// How long a list's note may take to follow it, in seconds
const NOTE_COMES: u64 = 600;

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
    /// the changes about the same people that were here: theirs is said again,
    /// whatever is no longer kept between
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub over: BTreeSet<String>,
    /// from here on it is another server than the one of that name before
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fresh: bool,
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

type Past = (BTreeSet<String>, BTreeMap<String, u64>);

fn pasts(all: &Changes) -> BTreeMap<&String, Past> {
    all.iter().map(|(id, c)| (id, past(all, id, c.version))).collect()
}

// Whether `other`, about the same person, was said knowing of `id`
fn over(all: &Changes, pasts: &BTreeMap<&String, Past>, other: &String, id: &String) -> bool {
    other != id && (pasts[other].0.contains(id) || all[other].over.contains(id))
}

// The last word on `who`, or words where none knew of the other
fn last<'a>(all: &'a Changes, pasts: &BTreeMap<&String, Past>, who: &str) -> Vec<&'a String> {
    let about: Vec<&String> = all.iter().filter(|(_, c)| c.set.contains_key(who)).map(|(id, _)| id).collect();
    about.iter().filter(|id| !about.iter().any(|other| over(all, pasts, other, id))).copied().collect()
}

/// How everybody stands by what is known, for the list `held`; without whom it
/// does not say for sure
fn stands(all: &Changes, held: &Held, now: u64) -> BTreeMap<String, Stand> {
    let pasts = pasts(all);
    // the lists under `held` whose note is not here
    let ends = past(all, &held.id, held.version).1;
    let fresh: Vec<&String> = all.iter().filter(|(_, c)| c.fresh).map(|(id, _)| id).collect();
    let everybody: BTreeSet<&String> = all.values().flat_map(|c| c.set.keys()).collect();
    let mut out = BTreeMap::new();
    for who in everybody {
        let last = last(all, &pasts, who);
        let Some(stand) = last.iter().map(|id| all[*id].set[who]).min() else { continue };
        let sure = if stand == Stand::Off {
            // one of those lists may have let them in again: its note says so
            let since = last.iter().filter(|id| all[**id].set[who] == Stand::Off).map(|id| all[*id].version).max().unwrap_or(0);
            !ends.values().any(|v| *v > since && now < v.saturating_add(NOTE_COMES))
        } else {
            // one of those lists may have taken them off, or it was another server
            last.iter().any(|id| {
                let (known, under) = &pasts[id];
                ends.keys().all(|e| known.contains(e) || under.contains_key(e)) && fresh.iter().all(|f| known.contains(*f))
            })
        };
        if sure {
            out.insert(who.clone(), stand);
        }
    }
    out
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

fn joined(all: &Changes, held: &Held, now: u64) -> ServerList {
    set(&held.list, stands(all, held, now).into_iter().filter_map(|(w, s)| Some((commonty_accounts::users::hex32(&w).ok()?, s))))
}

// A change knowing of all that is here
fn change(all: &Changes, held: Option<&Held>, who: &[(Key, Stand)], fresh: bool, now: u64) -> Change {
    let under: BTreeSet<&String> = all.values().flat_map(|c| c.knew.keys()).collect();
    let mut knew: BTreeMap<String, u64> = all.iter().filter(|(id, _)| !under.contains(id)).map(|(id, c)| (id.clone(), c.version)).collect();
    knew.extend(held.map(|h| (h.id.clone(), h.version)));
    // never below the clock, so a list made on another device is passed
    let version = all.values().map(|c| c.version).chain(knew.values().copied()).max().map_or(0, |v| v.saturating_add(1)).max(now);
    let set: BTreeMap<String, Stand> = who.iter().map(|(k, s)| (hex::encode(k), *s)).collect();
    let over = all.iter().filter(|(_, c)| c.set.keys().any(|w| set.contains_key(w))).map(|(id, _)| id.clone()).collect();
    Change { version, knew, set, over, fresh }
}

/// The list after a change to `held`, and what to keep of the change
pub fn next(all: &Changes, held: Option<&Held>, who: &[(Key, Stand)], now: u64) -> (ServerList, Change) {
    // a first list starts empty: what is here is of a server of that name before
    // it, unless that one's end is known already
    let list = held.map_or_else(ServerList::default, |h| joined(all, h, now));
    let gone: BTreeSet<String> = all.iter().filter(|(_, c)| c.fresh).flat_map(|(id, c)| past(all, id, c.version).0).collect();
    let fresh = held.is_none() && all.keys().any(|id| !gone.contains(id));
    (set(&list, who.iter().copied()), change(all, held, who, fresh, now))
}

// Which of a device's own changes goes when they are too many: first one that says
// nothing any more, then one that lets somebody in, the oldest of each. Last a
// removal, what answers one, and where a server started afresh
fn goes(own: &Changes, all: &Changes) -> Option<String> {
    let pasts = pasts(all);
    let off = |id: &String| all[id].set.values().any(|s| *s == Stand::Off);
    let rank = |id: &String, c: &Change| {
        if c.fresh {
            2
        } else if c.set.keys().all(|w| !last(all, &pasts, w).contains(&id)) {
            0
        } else if off(id) || all.iter().any(|(o, x)| off(o) && x.set.keys().any(|w| c.set.contains_key(w)) && over(all, &pasts, id, o)) {
            2
        } else {
            1
        }
    };
    own.iter().min_by_key(|(id, c)| (rank(id, c), c.version, (*id).clone())).map(|(id, _)| id.clone())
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
        if let Some(kept) = kept {
            if let Err(e) = self.note_change(kept, name, id, change) {
                eprintln!("games: what changed on an invite list is not noted: {e}");
            }
        }
        self.privnet.set_invites(rec);
        self.offer_records();
        Ok(())
    }

    fn note_change(&self, (own, mut mine, mut all): (String, File, File), name: &str, id: String, change: Change) -> Result<(), String> {
        let (of, all) = (mine.entry(name.to_string()).or_default(), all.entry(name.to_string()).or_default());
        all.insert(id.clone(), change.clone());
        of.insert(id, change);
        while of.len() > MOST {
            let Some(id) = goes(of, all) else { break };
            of.remove(&id);
            all.remove(&id);
        }
        let saved = serde_json::to_vec(&mine).map_err(|e| e.to_string())?;
        self.by("people").save_file(&own, &saved)
    }

    /// This account's game server `name` is deleted: who is let in without
    /// knowing of it is not let in on a new one of that name
    pub fn invites_end(&self, name: &str) -> Result<(), String> {
        let _one = self.privnet.one_list();
        let held = self.privnet.newest_list(&self.account_key()?, name);
        let kept = self.list_changes()?;
        let end = change(kept.2.get(name).unwrap_or(&Changes::new()), held.as_ref(), &[], true, crate::device::now());
        let id = format!("end {} {}", end.version, kept.0.trim_start_matches(FOLDER));
        self.note_change(kept, name, id, end)
    }

    /// Each server's list made again where the newest was signed without knowing
    /// of a change another device made
    pub fn join_invites(&self) -> Result<(), String> {
        let account = self.account_key()?;
        for (name, all) in self.list_changes()?.2 {
            let _one = self.privnet.one_list();
            let Some(held) = self.privnet.newest_list(&account, &name).filter(|_| self.privnet.has_server(&account, &name)) else { continue };
            if joined(&all, &held, crate::device::now()) != held.list {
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
            if self.held.as_ref().is_some_and(|h| joined(&self.all, h, now) != h.list) {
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
        // a list signed by an app of before the notes, or whose note never came
        fn change_unnoted(&mut self, who: &[(Key, Stand)], now: u64) {
            let h = self.held.clone().unwrap();
            self.n += 1;
            self.held = Some(Held { id: format!("{}{}", self.name, self.n), version: now.max(h.version + 1), list: set(&h.list, who.iter().copied()) });
        }
        fn delete(&mut self, now: u64) {
            let end = change(&self.all, self.held.as_ref(), &[], true, now);
            self.n += 1;
            self.all.insert(format!("end {}{}", self.name, self.n), end);
            self.held = None;
        }
        // what `note_change` keeps, of one device's own
        fn keep(&mut self) {
            loop {
                let own: Changes = self.all.iter().filter(|(id, _)| id.trim_start_matches("end ").starts_with(self.name)).map(|(id, c)| (id.clone(), c.clone())).collect();
                if own.len() <= MOST {
                    return;
                }
                self.all.remove(&goes(&own, &self.all).unwrap());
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

    // Let in offline on the server of before: not on the new one, whether that was
    // deleted in the app or its first list alone says that it is another
    #[test]
    fn an_old_invitation_opens_no_new_server() {
        for (deleted, listed, late) in [(true, true, 3), (true, false, 3), (false, true, 3), (true, true, 30), (true, false, 30), (false, true, 30)] {
            let (mut x, mut y) = two();
            if listed {
                x.change(&[(C, Stand::Invited)], 1);
                settle(&mut x, &mut y, 2);
            }
            y.change(&[(A, Stand::Invited)], late);
            if deleted { x.delete(10) } else { x.held = None }
            x.change(&[(B, Stand::Invited)], 20);
            // the note comes after the new server's list
            x.all.extend(y.all.clone());
            y.held = None;
            settle(&mut x, &mut y, 1000);
            assert_eq!(x.on(), [B], "{deleted} {listed} {late}");
            y.change(&[(A, Stand::Invited)], 3000);
            settle(&mut x, &mut y, 3001);
            assert_eq!(x.on(), [A, B], "invited to the new one");
        }
    }

    // Two devices that each let the first somebody in on the new server let both in
    #[test]
    fn after_a_deleted_server_both_let_in_too() {
        let (mut x, mut y) = two();
        x.change(&[(C, Stand::Invited)], 1);
        x.delete(10);
        y.all.extend(x.all.clone());
        x.change(&[(A, Stand::Invited)], 20);
        y.change(&[(B, Stand::Invited)], 20);
        settle(&mut x, &mut y, 1000);
        assert_eq!(x.on(), [A, B]);
    }

    // Taken off offline while the other device signs a list without a note, and
    // then one with: off, once the note had time to come
    #[test]
    fn a_removal_counts_past_a_list_without_a_note() {
        for again in [false, true] {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited), (B, Stand::Invited)], 1);
            settle(&mut x, &mut y, 2);
            x.change(&[(A, Stand::Off)], 100);
            y.change_unnoted(&[(C, Stand::Invited)], 101);
            if again {
                y.change(&[(C, Stand::Manager)], 102);
            }
            x.hears(&y, true);
            x.join(103);
            assert!(x.on().contains(&A), "that list's note may say they were let in again");
            settle(&mut x, &mut y, 1000);
            assert!(!x.on().contains(&A) && x.on().contains(&B));
            y.change(&[(A, Stand::Invited)], 2000);
            settle(&mut x, &mut y, 2001);
            assert!(x.on().contains(&A), "invited again by hand");
        }
    }

    // Let in again after a removal: the list comes first, its note a day later
    #[test]
    fn who_is_let_in_again_is_on_when_the_note_comes() {
        for gap in [5, 86400] {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited)], 1);
            x.change(&[(A, Stand::Off)], 2);
            settle(&mut x, &mut y, 3);
            y.change(&[(A, Stand::Invited)], 10);
            x.hears(&y, false);
            x.join(10 + gap);
            assert_eq!(x.on().contains(&A), gap < NOTE_COMES);
            settle(&mut x, &mut y, 10 + 2 * gap);
            assert_eq!(x.on(), [A]);
        }
    }

    // More changes than are kept, on either side: the removal counts, and nobody
    // let in again since goes off by it
    #[test]
    fn a_removal_counts_after_more_changes_than_are_kept() {
        let one = |n: u8| [100 + n; 32];
        for busy in ["who removed", "the other"] {
            let (mut x, mut y) = two();
            x.change(&[(A, Stand::Invited), (B, Stand::Invited)], 1);
            settle(&mut x, &mut y, 2);
            // B taken off there and let in again here
            y.change(&[(B, Stand::Off)], 50);
            settle(&mut x, &mut y, 51);
            x.change(&[(B, Stand::Invited)], 60);
            settle(&mut x, &mut y, 61);
            x.change(&[(A, Stand::Off)], 100);
            for n in 0..70 {
                let d = if busy == "the other" { &mut y } else { &mut x };
                d.change(&[(one(n), Stand::Invited)], 101 + u64::from(n));
                d.keep();
            }
            y.change(&[(C, Stand::Invited)], 200);
            settle(&mut x, &mut y, 1000);
            assert!(!x.on().contains(&A) && x.on().contains(&B) && x.on().contains(&C), "{busy}");
        }
    }

    // Any order of changes and of what is heard ends the same on both: on the list is
    // who was let in last, and nobody who was taken off beside that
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
            settle(&mut x, &mut y, 1000);
            let (all, pasts) = (&x.all, pasts(&x.all));
            for k in [A, B, C] {
                let k_hex = hex::encode(k);
                let said: Vec<Stand> = last(all, &pasts, &k_hex).iter().map(|id| all[*id].set[&k_hex]).collect();
                let on = !said.is_empty() && !said.contains(&Stand::Off);
                assert_eq!(x.on().contains(&k), on, "{said:?} {all:#?}");
            }
            // whoever is let in or taken off by hand after all that is
            for (i, k) in [A, B, C].into_iter().enumerate() {
                let stand = if roll(2) == 0 { Stand::Off } else { Stand::Invited };
                (if roll(2) == 0 { &mut x } else { &mut y }).change(&[(k, stand)], 3000 + 10 * i as u64);
                settle(&mut x, &mut y, 3001 + 10 * i as u64);
                assert_eq!(x.on().contains(&k), stand == Stand::Invited);
            }
        }
    }
}

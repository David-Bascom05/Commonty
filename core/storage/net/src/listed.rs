//! The fleet's storing boxes as the storage Worker last signed them
//! (arbiter::boxes_signed): boxes are data, so a box's settings name no
//! peers, and this list is how its repair reaches the others and how its
//! piece server knows them as boxes. Replaced whole on each refresh: a box
//! the Worker no longer lists is no peer from then on.
//!
//! The list counts only for FRESH_FOR after this box last heard and checked
//! it, by its own clock (the Worker signs each entry, not the list's age:
//! trusted time will): a box the Worker dropped while refreshes fail is no
//! peer a day later. The newest list is kept on disk with when it was heard,
//! checked again when read back, so a restart neither forgets it nor makes it
//! young again.
//!
//! Beside it, the reach book (reach.rs): where each box answers and its
//! relay, as the boxes themselves signed them. The Worker's list names keys
//! only; the book fills in the rest, and is kept on disk too, so the boxes
//! find each other while Cloudflare is down.
use crate::arbiter::{parse_boxes, FleetBox};
use crate::book_asks::Asks;
use crate::reach::Book;
use crate::wire::{now, Key};
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, RwLock};
use std::time::Duration;

pub const FRESH_FOR: u64 = 24 * 60 * 60;

pub const FILE: &str = "boxes-list";

#[derive(Default)]
pub struct Listed {
    // the boxes, and when the list was heard
    heard: RwLock<(Vec<FleetBox>, u64)>,
    // where it is kept, when it is
    kept: Option<PathBuf>,
    // the reach book, and where it is kept beside the list
    book: RwLock<Book>,
    // this box's own key, whose record the book keeps before the list names it
    own: RwLock<Option<Key>>,
    // the boxes this box's settings name as its peers (offline fleets, tests):
    // boxes of the fleet as much as the list's
    peers: RwLock<Vec<Key>>,
    // which owners' names for homes count: those a device of the fleet's
    // owner signed (server.rs, PieceServer::fleet_named_ok); none without it
    names_ok: RwLock<Option<NameCheck>>,
    // which boxes to ask for the book again and when, and who waits for that
    asks: Mutex<Asks>,
    wake: Condvar,
    // how many requests each box has signed to this one since it started
    spoke: Mutex<std::collections::HashMap<Key, u64>>,
}

pub type NameCheck = std::sync::Arc<dyn Fn(&commonty_storage::locate::Named) -> bool + Send + Sync>;

impl Listed {
    pub fn new(boxes: Vec<FleetBox>) -> Listed {
        Listed { heard: RwLock::new((boxes, now())), ..Listed::default() }
    }

    // the list kept at `path`, when it is there and still checks out against
    // the Worker's key; kept there from now on. The book beside it too.
    pub fn kept_at(path: PathBuf, worker_key: &Key) -> Listed {
        let heard = read_kept(&path, worker_key).unwrap_or_default();
        let book = std::fs::read(path.with_file_name(crate::reach::FILE))
            .map(|b| Book::parse(&b, worker_key))
            .unwrap_or_default();
        Listed { heard: RwLock::new(heard), kept: Some(path), book: RwLock::new(book), ..Listed::default() }
    }

    // which names for homes the book keeps (NameCheck)
    pub fn set_names_ok(&self, check: NameCheck) {
        *self.names_ok.write().unwrap_or_else(|e| e.into_inner()) = Some(check);
    }

    fn names_allowed(&self, named: &mut Vec<commonty_storage::locate::Named>) {
        match self.names_ok.read().unwrap_or_else(|e| e.into_inner()).as_ref() {
            Some(ok) => named.retain(|n| ok(n)),
            None => named.clear(),
        }
    }

    // the keys a record may be kept for: the boxes the list names now, and
    // this box itself
    fn known(&self) -> Vec<Key> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        let mut keys: Vec<Key> = if fresh(h.1, now()) { h.0.iter().map(|b| b.key).collect() } else { Vec::new() };
        keys.extend(*self.own.read().unwrap_or_else(|e| e.into_inner()));
        for k in self.peers.read().unwrap_or_else(|e| e.into_inner()).iter() {
            if !keys.contains(k) {
                keys.push(*k);
            }
        }
        keys
    }

    // the peers this box's settings name (BoxConfig::peers)
    pub fn set_peers(&self, keys: Vec<Key>) {
        *self.peers.write().unwrap_or_else(|e| e.into_inner()) = keys;
    }

    // records newer than the book's, from another box: only of boxes the
    // signed list names, so no box can fill the book with keys of its own
    // making; how many were newer
    pub fn take_book(&self, mut other: Book) -> usize {
        let known = self.known();
        other.keep_only(&known);
        // names only of the fleet owner's devices: an invented signer fills nothing
        self.names_allowed(&mut other.named);
        let taken = {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            let n = book.merge(other);
            book.keep_only(&known);
            n
        };
        if taken > 0 {
            self.keep_book();
        }
        taken
    }

    // what this box saw of others (observe.rs), or a name an owner's device
    // gave it: into the book, of listed boxes only
    pub fn take_statements(&self, statements: Vec<commonty_storage::homes::Statement>, named: Vec<commonty_storage::locate::Named>) -> usize {
        let mut b = Book::default();
        b.take_statements(statements, named);
        self.take_book(b)
    }

    // each listed box's home, as every node works it out from the book's
    // statements (commonty_storage::homes); and the owners' names for homes
    pub fn homes(&self) -> (std::collections::BTreeMap<Key, String>, Vec<commonty_storage::locate::Named>) {
        let keys = self.known();
        let book = self.book();
        // trusted observers: the boxes of the Worker's signed list, each
        // bound by a TPM key the fleet's admin named (the boxes list holds
        // no one else's boxes); a box that is not on it vouches for no one
        (book.homes_of(&keys, &keys, now()), book.named)
    }

    // Whether the signed list's boxes are in too few homes for protection
    // against losing one (docs/design/storage.md, Home-loss protection),
    // counting only homes seen from outside, as the protection does. None
    // while no fresh list says which boxes there are
    pub fn homes_short(&self) -> Option<bool> {
        let keys: Vec<Key> = self.boxes().iter().map(|b| b.key).collect();
        if keys.is_empty() {
            return None;
        }
        let homes = self.book().homes_of(&keys, &keys, now());
        let seen: std::collections::BTreeSet<&String> = homes.values().filter(|h| *h != commonty_storage::locate::UNKNOWN).collect();
        Some(seen.len() < 3)
    }

    // The same as a line of this box's log, which its report reads
    // (os/base/alerts/report.sh). One box speaks for the fleet, the first by
    // key, so that its owner gets one mail and not one per box; the others
    // say it is well. Only in a build that protects
    pub fn homes_line(&self, me: &Key) -> Option<&'static str> {
        if !commonty_storage::protection::ON {
            return None;
        }
        let speaks = self.boxes().iter().map(|b| b.key).min() == Some(*me);
        Some(if self.homes_short()? && speaks { "homes: too few" } else { "homes: well" })
    }

    // this box's own record, as it signed it now: it replaces whatever was
    // held for it, and is kept whether the list names it yet or not
    pub fn take_own(&self, mut own: crate::reach::Record) {
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(own.key);
        {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            // the room is signed on its own (copies.rs): a new binding keeps it
            if own.room.is_none() {
                own.room = book.records.get(&own.key).and_then(|r| r.room.clone());
            }
            book.put(own);
        }
        self.keep_book();
    }

    // this box's room for copies, as it signed it now (copies.rs): into its
    // own record, whatever else that holds; kept on disk at most hourly
    pub fn take_own_room(&self, key: Key, room: crate::copies::Room) {
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(key);
        let write = {
            let mut book = self.book.write().unwrap_or_else(|e| e.into_inner());
            let held = book.records.get(&key).cloned();
            let last = held.as_ref().and_then(|r| r.room.as_ref()).map_or(0, |r| r.at);
            let mut r = held.unwrap_or(crate::reach::Record {
                key, addrs: Vec::new(), addrs_at: 0, addrs_sig: None, relay: None, room: None,
            });
            r.room = Some(room.clone());
            book.put(r);
            room.at.saturating_sub(last) >= 3600
        };
        if write {
            self.keep_book();
        }
    }

    // a box's own word that it will not run a copy (copies.rs), into the book
    pub fn take_declines(&self, declines: Vec<crate::copies::Decline>) -> usize {
        self.take_book(Book { declines, ..Book::default() })
    }

    fn keep_book(&self) {
        let Some(path) = &self.kept else { return };
        let path = path.with_file_name(crate::reach::FILE);
        let mut book = self.book.read().unwrap_or_else(|e| e.into_inner()).clone();
        book.keep_only(&self.known());
        let text = serde_json::to_vec(&book.to_json()).unwrap_or_default();
        let tmp = path.with_extension("tmp");
        if let Err(e) = std::fs::write(&tmp, text).and_then(|_| std::fs::rename(&tmp, &path)) {
            eprintln!("reach book: not kept: {e}");
        }
    }

    // the book, of the boxes the list names now
    pub fn book(&self) -> Book {
        let keys = self.known();
        let mut book = self.book.read().unwrap_or_else(|e| e.into_inner()).current(now());
        book.keep_only(&keys);
        // names checked again: an owner removed or a device revoked since
        self.names_allowed(&mut book.named);
        book
    }

    // the boxes of the list, but this one, whose own word of where they
    // answer the book lacks (never had, or too old to count)
    pub fn missing(&self, me: &Key) -> Vec<Key> {
        let book = self.book();
        self.known().into_iter().filter(|k| k != me && book.records.get(k).is_none_or(|r| r.addrs_sig.is_none())).collect()
    }

    pub fn asks(&self) -> std::sync::MutexGuard<'_, Asks> {
        self.asks.lock().unwrap_or_else(|e| e.into_inner())
    }

    // a box asked this one something, its signature checked: it is up
    pub fn heard_from(&self, key: &Key) {
        *self.spoke.lock().unwrap_or_else(|e| e.into_inner()).entry(*key).or_default() += 1;
        if self.asks().heard_from(key) {
            self.wake.notify_all();
        }
    }

    pub fn spoke(&self, key: &Key) -> u64 {
        self.spoke.lock().unwrap_or_else(|e| e.into_inner()).get(key).copied().unwrap_or(0)
    }

    // sleeps `most`, or until a box waited for is heard from
    pub fn wait(&self, most: Duration) {
        drop(self.wake.wait_timeout(self.asks(), most));
    }

    pub fn replace(&self, boxes: Vec<FleetBox>) {
        self.replace_at(boxes, now());
    }

    pub fn replace_at(&self, boxes: Vec<FleetBox>, at: u64) {
        *self.heard.write().unwrap_or_else(|e| e.into_inner()) = (boxes, at);
    }

    // a list heard now, as the Worker sent it: kept on disk too
    pub fn heard(&self, text: &str, boxes: Vec<FleetBox>) {
        let at = now();
        if let Some(path) = &self.kept {
            let tmp = path.with_extension("tmp");
            let done = std::fs::write(&tmp, format!("{at}\n{text}")).and_then(|_| std::fs::rename(&tmp, path));
            if let Err(e) = done {
                eprintln!("boxes list: not kept: {e}");
            }
        }
        let legacy = boxes.iter().any(|b| !b.addrs.is_empty());
        self.replace_at(boxes, at);
        // the boxes' own signed addresses an old Worker still lists, into the
        // book: handed on to whoever asks this box, as any record is
        if legacy {
            self.take_book(Book::from_legacy_list(text, at));
        }
    }

    // the boxes while the list is fresh, with where each answers from the
    // book; none once it is not
    pub fn boxes(&self) -> Vec<FleetBox> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        if fresh(h.1, now()) {
            let mut boxes = h.0.clone();
            self.book.read().unwrap_or_else(|e| e.into_inner()).apply(&mut boxes);
            boxes
        } else {
            Vec::new()
        }
    }

    // a box of the signed list while it is fresh, or a peer the settings name
    pub fn has(&self, key: &Key) -> bool {
        if self.peers.read().unwrap_or_else(|e| e.into_inner()).contains(key) {
            return true;
        }
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        fresh(h.1, now()) && h.0.iter().any(|b| &b.key == key)
    }
}

fn fresh(at: u64, t: u64) -> bool {
    at > 0 && t.saturating_sub(at) < FRESH_FOR
}

pub fn read_kept(path: &PathBuf, worker_key: &Key) -> Option<(Vec<FleetBox>, u64)> {
    let text = std::fs::read_to_string(path).ok()?;
    let (at, list) = text.split_once('\n')?;
    Some((parse_boxes(list, worker_key).ok()?, at.parse().ok()?))
}

// The box's status: whether the kept list is too old to count at `t` (or
// missing), and how many other boxes it names while it counts
pub fn kept_status(path: &PathBuf, worker_key: &Key, me: &str, t: u64) -> (bool, usize) {
    match read_kept(path, worker_key) {
        Some((boxes, at)) if fresh(at, t) => (false, boxes.iter().filter(|b| b.name != me).count()),
        _ => (true, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::arbiter::box_message;
    use crate::wire::hex;
    use ed25519_dalek::{Signer, SigningKey};

    fn signed_list(worker: &SigningKey, names: &[(&str, [u8; 32])]) -> String {
        let boxes: Vec<_> = names
            .iter()
            .map(|(name, key)| {
                let sig = worker.sign(box_message(name, key, 10).as_bytes());
                serde_json::json!({ "name": name, "key": hex(key), "at": 10, "sig": hex(&sig.to_bytes()) })
            })
            .collect();
        serde_json::json!({ "boxes": boxes }).to_string()
    }

    // A list heard within a day counts, kept across a restart with when it was
    // heard; one older than a day grants no box anything, nor does a kept one
    // whose signatures do not check out; a refresh without a box drops it
    #[test]
    fn a_list_counts_for_a_day_after_it_was_heard_and_a_restart_keeps_its_age() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let text = signed_list(&worker, &[("home1", [1; 32]), ("home2", [2; 32])]);
        let l = Listed::kept_at(path.clone(), &wk);
        assert!(!l.has(&[1; 32]) && l.boxes().is_empty(), "nothing heard yet");
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert!(l.has(&[1; 32]) && l.has(&[2; 32]));
        assert_eq!(kept_status(&path, &wk, "home1", now()), (false, 1));

        // restarted: the kept list, with its age
        let again = Listed::kept_at(path.clone(), &wk);
        assert!(again.has(&[2; 32]));
        let old = now() - FRESH_FOR - 1;
        std::fs::write(&path, format!("{old}\n{text}")).unwrap();
        let aged = Listed::kept_at(path.clone(), &wk);
        assert!(!aged.has(&[2; 32]) && aged.boxes().is_empty(), "a list older than a day still counts");
        assert_eq!(kept_status(&path, &wk, "home1", now()), (true, 0));

        // a kept list another key signed is not taken
        let forged = signed_list(&SigningKey::from_bytes(&[7; 32]), &[("home9", [9; 32])]);
        std::fs::write(&path, format!("{}\n{forged}", now())).unwrap();
        assert!(!Listed::kept_at(path.clone(), &wk).has(&[9; 32]));

        // in memory too: aged out, then a refresh without home2 drops it
        l.replace_at(l.boxes(), old);
        assert!(!l.has(&[1; 32]));
        let fewer = signed_list(&worker, &[("home1", [1; 32])]);
        l.heard(&fewer, parse_boxes(&fewer, &wk).unwrap());
        assert!(l.has(&[1; 32]) && !l.has(&[2; 32]));
    }

    // Three boxes in one house are in too few homes, and one of them says
    // so; once each is seen in a home of its own, none does. With no fresh
    // list nothing is said
    #[test]
    fn one_box_says_the_fleet_is_in_too_few_homes_until_it_is_not() {
        use commonty_storage::homes::{Kind, Statement};
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let boxes: Vec<SigningKey> = (1..=3).map(|n| SigningKey::from_bytes(&[n; 32])).collect();
        let keys: Vec<Key> = boxes.iter().map(|k| k.verifying_key().to_bytes()).collect();
        let text = signed_list(&worker, &[("home1", keys[0]), ("home2", keys[1]), ("home3", keys[2])]);
        let fleet = |kind: Kind| {
            let l = Listed::default();
            assert_eq!((l.homes_short(), l.homes_line(&keys[0])), (None, None), "no list yet");
            l.heard(&text, parse_boxes(&text, &wk).unwrap());
            let mut said = Vec::new();
            for (i, by) in boxes.iter().enumerate() {
                let other = keys[(i + 1) % 3];
                said.push(Statement::signed(kind, &keys[i], other, None, now(), &|m| by.sign(m).to_bytes()));
            }
            l.take_statements(said, vec![]);
            (l.homes_short(), keys.iter().filter(|k| l.homes_line(k) == Some("homes: too few")).count())
        };
        let on = usize::from(commonty_storage::protection::ON);
        assert_eq!(fleet(Kind::With), (Some(true), on), "one house: one box says so");
        assert_eq!(fleet(Kind::Saw), (Some(false), 0), "a home each");
    }
}

#[cfg(test)]
mod peer_tests {
    use super::*;
    use ed25519_dalek::SigningKey;

    // a box with no signed list yet (or none at all) still counts the peers
    // its settings name: their records and what it saw of them stay in its
    // book, written beside the list
    #[test]
    fn the_settings_peers_are_boxes_of_the_book() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let (me, peer) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]));
        let l = Listed::kept_at(path.clone(), &[9; 32]);
        let pk = peer.verifying_key().to_bytes();
        assert!(!l.has(&pk));
        l.set_peers(vec![pk]);
        assert!(l.has(&pk));
        let mk = me.verifying_key().to_bytes();
        l.take_own_room(mk, crate::copies::Room::signed(&me, 1, 1, true, vec![], now()));
        let o = crate::observe::Observer::new(mk);
        o.note(pk, "10.1.0.12:7480".parse().unwrap(), now());
        let n = l.take_statements(o.statements(now(), &|m| ed25519_dalek::Signer::sign(&me, m).to_bytes()), vec![]);
        assert!(n > 0);
        let kept: serde_json::Value = serde_json::from_slice(&std::fs::read(path.with_file_name(crate::reach::FILE)).unwrap()).unwrap();
        assert!(!kept["homes"].as_array().unwrap().is_empty());
    }
}

#[cfg(test)]
mod book_tests {
    use super::*;
    use crate::arbiter::addrs_message;
    use crate::reach::Record;
    use ed25519_dalek::{Signer, SigningKey};

    fn record(k: &SigningKey, at: u64) -> Record {
        let key = k.verifying_key().to_bytes();
        let addrs = vec!["http://192.168.1.21:7480".to_string()];
        Record { key, addrs_sig: Some(k.sign(addrs_message(&key, at, &addrs).as_bytes()).to_bytes()), addrs, addrs_at: at, relay: None, room: None }
    }

    fn listed_box(k: &SigningKey) -> FleetBox {
        FleetBox { name: "b".into(), key: k.verifying_key().to_bytes(), at: 1, tpm_sig: None, addrs: vec![], relay: None }
    }

    // a book takes records only of boxes the list names (and the box's own),
    // and a box dropped from the list goes from the book and its file
    #[test]
    fn a_book_holds_only_the_listed_boxes_and_this_one() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join(FILE);
        let worker = SigningKey::from_bytes(&[9; 32]).verifying_key().to_bytes();
        let (a, b, me, stranger) = (SigningKey::from_bytes(&[1; 32]), SigningKey::from_bytes(&[2; 32]), SigningKey::from_bytes(&[3; 32]), SigningKey::from_bytes(&[4; 32]));
        let l = Listed::kept_at(path.clone(), &worker);
        l.replace(vec![listed_box(&a), listed_box(&b)]);
        let mut got = Book::default();
        for k in [&a, &b, &stranger] {
            got.take(record(k, now()));
        }
        assert_eq!(l.take_book(got), 2, "the stranger's record is not taken");
        l.take_own(record(&me, now()));
        let held: Vec<Key> = l.book.read().unwrap().records.keys().copied().collect();
        assert_eq!(held.len(), 3);
        assert!(!held.contains(&stranger.verifying_key().to_bytes()));
        // b leaves the list: gone from the book at the next change, and from the file
        l.replace(vec![listed_box(&a)]);
        let mut again = Book::default();
        again.take(record(&a, now() + 1));
        assert_eq!(l.take_book(again), 1);
        let file = std::fs::read_to_string(path.with_file_name(crate::reach::FILE)).unwrap();
        assert!(!file.contains(&crate::wire::hex(&b.verifying_key().to_bytes())));
        assert!(file.contains(&crate::wire::hex(&me.verifying_key().to_bytes())));
    }

    // A rollout (2026-12-20): a Worker from before the reach book lists the
    // boxes' own signed addresses, and boxes of the old release answer no
    // Op::Reach. A box of the new release takes those addresses (into its
    // book too, so it hands them on), and the book's newer word wins
    #[test]
    fn an_old_workers_list_fills_the_book_until_the_book_says_newer() {
        use crate::arbiter::{box_message, parse_boxes};
        use crate::wire::hex;
        let worker = SigningKey::from_bytes(&[9; 32]);
        let wk = worker.verifying_key().to_bytes();
        let old = SigningKey::from_bytes(&[1; 32]);
        let ok = old.verifying_key().to_bytes();
        let t = now();
        let addrs = vec!["http://192.168.1.21:7480".to_string(), "udp://192.168.1.21:7481".to_string()];
        let entry = |with: bool| {
            let mut e = serde_json::json!({ "name": "home1", "key": hex(&ok), "at": 10,
                "sig": hex(&worker.sign(box_message("home1", &ok, 10).as_bytes()).to_bytes()) });
            if with {
                e["addrs"] = serde_json::json!(addrs);
                e["addrs_at"] = serde_json::json!(t - 60);
                e["addrs_sig"] = serde_json::json!(hex(&old.sign(addrs_message(&ok, t - 60, &addrs).as_bytes()).to_bytes()));
            }
            serde_json::json!({ "boxes": [e] }).to_string()
        };
        let l = Listed::default();
        let text = entry(true);
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, addrs, "the old box's addresses, from the old Worker's list");
        let book = l.book();
        assert_eq!(book.records[&ok].addrs, addrs, "and in the book, handed to whoever asks");
        assert_eq!(book.records[&ok].addrs_at, t - 60);
        // the box's own newer record wins over what the list carries
        let newer = vec!["http://192.168.1.30:7480".to_string()];
        let mut b = Book::default();
        b.take(Record { key: ok, addrs_sig: Some(old.sign(addrs_message(&ok, t, &newer).as_bytes()).to_bytes()), addrs: newer.clone(), addrs_at: t, relay: None, room: None });
        assert_eq!(l.take_book(b), 1);
        assert_eq!(l.boxes()[0].addrs, newer);
        // heard again, the old list's older word changes nothing
        l.heard(&text, parse_boxes(&text, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, newer);
        // a Worker of the reach book: keys only
        let bare = entry(false);
        l.heard(&bare, parse_boxes(&bare, &wk).unwrap());
        assert_eq!(l.boxes()[0].addrs, newer, "the book still says where it is");
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;
    use commonty_storage::locate::{home_message, Named};
    use ed25519_dalek::{Signer, SigningKey};

    // names in the book only as the check allows (the fleet owner's devices):
    // none without a check, and an invented signer's never, so they cannot
    // fill the book's room
    #[test]
    fn only_allowed_signers_names_are_kept() {
        let (fleet_dev, invented) = (SigningKey::from_bytes(&[5; 32]), SigningKey::from_bytes(&[6; 32]));
        let b = SigningKey::from_bytes(&[1; 32]).verifying_key().to_bytes();
        let n = |k: &SigningKey| Named {
            box_key: b,
            home: "ab".repeat(16),
            at: now() * 1000,
            signer: k.verifying_key().to_bytes(),
            sig: k.sign(home_message(&b, &"ab".repeat(16), now() * 1000).as_bytes()).to_bytes(),
        };
        let l = Listed::new(vec![FleetBox { name: "b".into(), key: b, at: 1, tpm_sig: None, addrs: vec![], relay: None }]);
        l.take_statements(vec![], vec![n(&fleet_dev)]);
        assert!(l.homes().1.is_empty(), "taken with no check set");
        let allowed = fleet_dev.verifying_key().to_bytes();
        l.set_names_ok(std::sync::Arc::new(move |x| x.signer == allowed));
        l.take_statements(vec![], vec![n(&invented), n(&fleet_dev)]);
        let names = l.homes().1;
        assert_eq!(names.len(), 1);
        assert_eq!(names[0].signer, allowed);
    }
}

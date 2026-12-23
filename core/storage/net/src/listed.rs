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
    // which boxes to ask for the book again and when, and who waits for that
    asks: Mutex<Asks>,
    wake: Condvar,
}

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

    // the keys a record may be kept for: the boxes the list names now, and
    // this box itself
    fn known(&self) -> Vec<Key> {
        let h = self.heard.read().unwrap_or_else(|e| e.into_inner());
        let mut keys: Vec<Key> = if fresh(h.1, now()) { h.0.iter().map(|b| b.key).collect() } else { Vec::new() };
        keys.extend(*self.own.read().unwrap_or_else(|e| e.into_inner()));
        keys
    }

    // records newer than the book's, from another box: only of boxes the
    // signed list names, so no box can fill the book with keys of its own
    // making; how many were newer
    pub fn take_book(&self, mut other: Book) -> usize {
        let known = self.known();
        other.keep_only(&known);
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

    // this box's own record, as it signed it now: it replaces whatever was
    // held for it, and is kept whether the list names it yet or not
    pub fn take_own(&self, own: crate::reach::Record) {
        *self.own.write().unwrap_or_else(|e| e.into_inner()) = Some(own.key);
        self.book.write().unwrap_or_else(|e| e.into_inner()).put(own);
        self.keep_book();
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
        if self.asks().heard_from(key) {
            self.wake.notify_all();
        }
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

    pub fn has(&self, key: &Key) -> bool {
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
        Record { key, addrs_sig: Some(k.sign(addrs_message(&key, at, &addrs).as_bytes()).to_bytes()), addrs, addrs_at: at, relay: None }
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
        b.take(Record { key: ok, addrs_sig: Some(old.sign(addrs_message(&ok, t, &newer).as_bytes()).to_bytes()), addrs: newer.clone(), addrs_at: t, relay: None });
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

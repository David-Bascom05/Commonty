//! Giving a TV what it may play (docs/design/tv.md, Writing it): the person's
//! device puts the shelf and the pass on their boxes and orders the pass at
//! the users Worker. The box's side is `tv.rs`.
//!
//! Any device of the person may do this, at any time, one that was away for a
//! month too. So the next pass is made from the one the Worker names now, read
//! from a box and held to the Worker's hash, never from what this device
//! remembers: a TV removed elsewhere stays removed.
use crate::tv::{pass_name, Heads};
use crate::wire::Key;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_limited::ordered::Order;
use commonty_accounts_limited::token::new_id;
use commonty_accounts_limited::tv::{Pass, NOTE_MOST};
use commonty_storage::boxes::PieceStore;
use commonty_storage::crypto::random_bytes;
use commonty_storage::shelf::{Item, ShelfKey, LIST};
use commonty_storage::stripe::hex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

/// Boxes by their place, each in the person's own space.
pub type Stores = HashMap<u64, Arc<dyn PieceStore>>;

/// The users Worker, as a device orders at it.
pub trait Orders: Heads {
    fn order(&self, account: &Key, id: &Key, next: &Order) -> Result<(), String>;
}

/// The Worker and the device key that signs what is ordered.
pub struct Signed<'a>(pub &'a Users, pub &'a (dyn Speaker + Send + Sync));

impl Heads for Signed<'_> {
    fn head(&self, account: &Key, id: &Key) -> Result<Option<Order>, String> {
        self.0.head(account, id)
    }
}
impl Orders for Signed<'_> {
    fn order(&self, account: &Key, id: &Key, next: &Order) -> Result<(), String> {
        self.0.order_list(account, self.1, id, next)
    }
}

/// What the person's devices keep of a TV, in the person's own storage. It
/// holds the shelf's key, so it is as private as anything there.
#[derive(Clone, Serialize, Deserialize)]
pub struct Tv {
    /// The TV's public signing key: what names it.
    pub key: Key,
    shelf: Key,
    /// Its first pass: the account, the name it is ordered under and the key.
    first: Vec<u8>,
}

impl Tv {
    /// A TV that was just approved. Nothing is let in until `bring`.
    pub fn new(account: Key, key: Key, now: u64) -> Result<Tv, String> {
        let e = |e: commonty_storage::Error| e.to_string();
        let id = new_id().map_err(|e| format!("{e:?}"))?;
        let first = Pass::new(account, random_bytes().map_err(e)?, random_bytes().map_err(e)?, &id, &key, now).map_err(|e| format!("{e:?}"))?;
        Ok(Tv { key, shelf: *ShelfKey::random().map_err(e)?.to_bytes(), first: first.encode() })
    }

    pub fn shelf_key(&self) -> ShelfKey {
        ShelfKey::from_bytes(self.shelf)
    }

    fn first(&self) -> Result<Pass, String> {
        Pass::decode(&self.first).map_err(|_| "this TV's record does not read".into())
    }

    fn dir(&self) -> String {
        format!("tv/{}/", hex(&self.key))
    }
    fn on_shelf(&self, name: &str) -> String {
        format!("{}shelf/{name}", self.dir())
    }
}

/// What came of a `bring`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Brought {
    /// Every box that answered has it all.
    Whole,
    /// The TV can use it, and a box lacks some: bring it again later.
    Partly,
    /// The TV was removed, here or on another device. Nothing was written.
    Removed,
}

/// One round of giving a TV its shelf: `put` each item, then `bring` the list.
pub struct Giving<'a> {
    tv: &'a Tv,
    key: ShelfKey,
    orders: &'a dyn Orders,
    boxes: BTreeMap<u64, OnBox>,
}

struct OnBox {
    store: Arc<dyn PieceStore>,
    /// the names on the shelf there
    has: BTreeSet<String>,
    /// took every item it was sent
    whole: bool,
}

fn current(tv: &Tv, head: Option<Order>, stores: &mut dyn Iterator<Item = Arc<dyn PieceStore>>) -> Result<Pass, String> {
    let first = tv.first()?;
    let Some(head) = head else { return Ok(first) };
    let name = pass_name(&tv.key, &head);
    stores
        .filter_map(|s| Pass::decode(&s.get(&name).ok()?).ok())
        .find(|p| p.order() == head && (p.account, p.id, p.shelf) == (first.account, first.id, first.shelf))
        .ok_or_else(|| "no box that answers has this TV's pass".into())
}

impl<'a> Giving<'a> {
    /// `stores`: the boxes to write to. One that does not answer is left out,
    /// and has it brought another time.
    pub fn start(tv: &'a Tv, orders: &'a dyn Orders, stores: &Stores) -> Giving<'a> {
        let dir = tv.on_shelf("");
        let boxes = stores
            .iter()
            .filter_map(|(place, store)| {
                let has = store.list(&dir).ok()?.into_iter().filter_map(|n| n.strip_prefix(&dir).map(String::from)).collect();
                Some((*place, OnBox { store: store.clone(), has, whole: true }))
            })
            .collect();
        Giving { tv, key: tv.shelf_key(), orders, boxes }
    }

    pub fn key(&self) -> ShelfKey {
        self.key.clone()
    }

    /// Whether every box has the item already
    pub fn has(&self, name: &str) -> bool {
        self.boxes.values().all(|b| b.has.contains(name))
    }

    /// The newest list on the boxes: what the TV has now
    pub fn before(&self) -> Option<Vec<u8>> {
        self.boxes.values().filter_map(|b| self.listed(b)).max_by_key(|l| l.0).map(|l| l.1)
    }

    /// On every box that lacks it. An error when none has it.
    pub fn put(&mut self, item: Item) -> Result<(), String> {
        let name = self.tv.on_shelf(&item.name);
        for b in self.boxes.values_mut().filter(|b| b.whole && !b.has.contains(&item.name)) {
            match b.store.put(&name, &item.bytes) {
                Ok(()) => drop(b.has.insert(item.name.clone())),
                Err(_) => b.whole = false,
            }
        }
        if self.boxes.values().any(|b| b.whole) { Ok(()) } else { Err("no box took the TV's list".into()) }
    }

    // the list on a box, its number and what it says
    fn listed(&self, b: &OnBox) -> Option<(u64, Vec<u8>)> {
        self.key.open_list(&b.store.get(&self.tv.on_shelf(LIST)).ok()?, 0).ok()
    }

    /// Lets the TV have `objects` and shows it `list`, which names `items`,
    /// each one `put` before. The pass goes first: a title the TV sees plays,
    /// and one taken back has stopped.
    pub fn bring(self, list: &[u8], items: &BTreeSet<String>, objects: BTreeSet<Key>) -> Result<Brought, String> {
        let first = self.tv.first()?;
        let head = self.orders.head(&first.account, &first.id)?;
        let now = current(self.tv, head, &mut self.boxes.values().map(|b| b.store.clone()))?;
        if now.keys.keys.is_empty() {
            return Ok(Brought::Removed);
        }
        let ordered = head.is_some() && now.objects == objects;
        let pass = if ordered { now } else { now.with_objects(objects).map_err(|e| format!("{e:?}"))? };
        let (name, bytes) = (pass_name(&self.tv.key, &pass.order()), pass.encode());
        let passed: BTreeSet<u64> = self.boxes.iter().filter(|(_, b)| holds(b.store.as_ref(), &name, &bytes)).map(|(p, _)| *p).collect();
        if passed.is_empty() {
            return Err("no box took the TV's pass".into());
        }
        if !ordered {
            self.orders.order(&pass.account, &pass.id, &pass.order())?;
        }

        // one more than any box has, so that no TV has seen it
        let lists: BTreeMap<u64, (u64, Vec<u8>)> = self.boxes.iter().filter_map(|(p, b)| Some((*p, self.listed(b)?))).collect();
        let newest = lists.values().map(|l| l.0).max().unwrap_or(0);
        let same = lists.values().any(|l| l.0 == newest && l.1 == list);
        let number = if same { newest } else { newest + 1 };
        let sealed = self.key.seal_list(number, list).map_err(|e| e.to_string())?;
        let mut all = passed.len() == self.boxes.len();
        for (place, b) in &self.boxes {
            if !b.whole {
                all = false;
                continue;
            }
            let before = lists.get(place);
            let has = before.is_some_and(|l| l.0 == number && l.1 == list);
            if !has && b.store.put(&self.tv.on_shelf(LIST), &sealed).is_err() {
                all = false;
                continue;
            }
            self.tidy(b, passed.contains(place).then_some(&name), before.map(|l| l.1.as_slice()), items);
        }
        Ok(if all { Brought::Whole } else { Brought::Partly })
    }

    // What this box no longer needs. Known here: the Worker has ordered the pass
    // named `pass` and this box holds it, so no older one can count again; and
    // this box holds the new list. Only an item the list before it named goes:
    // one that neither names may be another device's, whose list is on its way
    fn tidy(&self, b: &OnBox, pass: Option<&String>, before: Option<&[u8]>, items: &BTreeSet<String>) {
        if let Some(pass) = pass {
            older_passes_go(self.tv, b.store.as_ref(), pass);
        }
        let Some(before) = before.and_then(|l| std::str::from_utf8(l).ok()) else { return };
        for name in b.has.iter().filter(|n| *n != LIST && !items.contains(*n) && before.contains(n.as_str())) {
            let _ = b.store.delete(&self.tv.on_shelf(name));
        }
    }
}

fn holds(store: &dyn PieceStore, name: &str, bytes: &[u8]) -> bool {
    store.get(name).is_ok_and(|b| b == bytes) || store.put(name, bytes).is_ok()
}

// The pass named `kept` is ordered, and on this box: a number is ordered once,
// so none before it, nor another of its number, can ever count
fn older_passes_go(tv: &Tv, store: &dyn PieceStore, kept: &str) {
    for old in store.list(&format!("{}pass/", tv.dir())).unwrap_or_default() {
        if old.as_str() < kept {
            let _ = store.delete(&old);
        }
    }
}

/// Removes the TV. Once this is Ok every box refuses it within
/// `FRESH` seconds, one that was not reached too. On an error it is not
/// removed, and the person must hear that.
pub fn remove(tv: &Tv, orders: &dyn Orders, stores: &Stores, now: u64) -> Result<(), String> {
    let first = tv.first()?;
    let mut said = String::new();
    // another device may order one just before this
    for _ in 0..4 {
        let head = orders.head(&first.account, &first.id)?;
        // made from its first pass and the Worker's number alone: it needs no
        // box to answer
        let number = head.map_or(0, |h| h.number);
        let gone = Pass { number, ..first.clone() }.removed(now).map_err(|e| format!("{e:?}"))?;
        // the same, whichever device removes it
        let already = head.is_some_and(|h| {
            let name = pass_name(&tv.key, &h);
            stores.values().filter_map(|s| Pass::decode(&s.get(&name).ok()?).ok()).any(|p| p.order() == h && p.keys.keys.is_empty())
        });
        let name = pass_name(&tv.key, &gone.order());
        let bytes = gone.encode();
        let have: Vec<_> = if already { Vec::new() } else { stores.values().filter(|s| s.put(&name, &bytes).is_ok()).collect() };
        if !already {
            if let Err(e) = orders.order(&first.account, &first.id, &gone.order()) {
                said = e;
                continue;
            }
        }
        // the Worker has it removed: nothing here can count again
        for s in have {
            older_passes_go(tv, s.as_ref(), &name);
        }
        for s in stores.values() {
            clear_shelf(tv, s.as_ref());
        }
        return Ok(());
    }
    Err(said)
}

// a removed TV's shelf and note: made for it alone, and it is refused them
fn clear_shelf(tv: &Tv, store: &dyn PieceStore) {
    for name in store.list(&tv.on_shelf("")).unwrap_or_default() {
        let _ = store.delete(&name);
    }
    let _ = store.delete(&format!("{}note", tv.dir()));
}

/// What the TV left, as each box that answers has it, opened; one that does
/// not open is passed by. A TV wrote it, so anything may be in it.
pub fn notes(tv: &Tv, stores: &Stores) -> Vec<Vec<u8>> {
    let (key, name) = (tv.shelf_key(), format!("{}note", tv.dir()));
    let small = |b: &Vec<u8>| b.len() as u64 <= NOTE_MOST;
    stores.values().filter_map(|s| s.get(&name).ok().filter(small).and_then(|b| key.open_note(&b).ok())).collect()
}

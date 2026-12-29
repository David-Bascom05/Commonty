//! A TV at a box (docs/design/tv.md). A TV is no device of the owner: its key
//! is on no account. It is served what the owner's pass for it names
//! (commonty_accounts_limited::tv) and nothing else, whatever it asks:
//!
//! - the files of its own shelf, `tv/<its key>/shelf/`, to read;
//! - the pieces and stripe records of the objects the pass names, to read;
//! - its one note, `tv/<its key>/note`, to write over.
//!
//! The passes are `tv/<its key>/pass/<number>-<digest>`, written by the owner's
//! devices. Which of them counts is the users Worker's word, asked for at
//! most every few seconds and never gone by once it is `FRESH` seconds old.
use crate::wire::{Answer, Key, Op, Request, Status};
use commonty_accounts::Users;
use commonty_accounts_limited::list::{Stale, FRESH};
use commonty_accounts_limited::ordered::Order;
use commonty_accounts_limited::rules::Maker;
use commonty_accounts_limited::tv::{Held, Pass, Wants};
use commonty_storage::boxes::{owner_prefix, PieceStore};
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, Mutex};

/// Asked again at half its life, so that a question that fails has a second
/// chance before a film stops.
const ASK_AFTER: u64 = FRESH / 2;
/// A TV just refused is not asked about again at once.
const REFUSED_FOR: u64 = 2;
/// TVs remembered at once, the longest unasked let go first.
const MOST: usize = 256;

/// What a box answers a TV the person removed, and no other TV. The TV clears
/// itself on it (tv_watch.rs), so it is never said for anything else: not
/// where the Worker is silent, nor where this box has not the newest pass.
pub const REMOVED: &str = "this TV was removed";

/// The users Worker's word on a list, as it stands now.
pub trait Heads: Send + Sync {
    fn head(&self, account: &Key, id: &Key) -> Result<Option<Order>, String>;
}
impl Heads for Users {
    fn head(&self, account: &Key, id: &Key) -> Result<Option<Order>, String> {
        self.read_list(account, id).map(|(order, _)| order)
    }
}

#[derive(Default)]
struct Slot {
    held: Option<Held>,
    refused: Option<u64>,
}
type Slots = BTreeMap<(Key, Key), (u64, Arc<Mutex<Slot>>)>;

pub struct TvGate {
    heads: Arc<dyn Heads>,
    slots: Mutex<Slots>,
}

fn denied(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::PermissionDenied, e.to_string())
}

fn dir(owner: &Key, tv: &Key) -> String {
    format!("{}tv/{}/", owner_prefix(owner), hex::encode(tv))
}

/// Where an owner's device puts a TV's pass, in the owner's space. Named by its
/// digest too: of two devices writing the same number at once, neither writes
/// over the one that is ordered.
pub fn pass_name(tv: &Key, order: &Order) -> String {
    format!("tv/{}/{}", hex::encode(tv), pass_file(order))
}

fn pass_file(order: &Order) -> String {
    format!("pass/{:020}-{}", order.number, hex::encode(order.digest))
}

impl TvGate {
    pub fn new(heads: Arc<dyn Heads>) -> TvGate {
        TvGate { heads, slots: Mutex::new(BTreeMap::new()) }
    }

    /// Whether this owner ever let this key in as a TV. It gives nothing by
    /// itself: every request still goes by the pass.
    pub fn known(&self, store: &dyn PieceStore, owner: &Key, tv: &Key) -> bool {
        if self.slots.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&(*owner, *tv)) {
            return true;
        }
        store.list_page(&format!("{}pass/", dir(owner, tv)), "", 1).is_ok_and(|p| !p.is_empty())
    }

    fn slot(&self, owner: &Key, tv: &Key, now: u64) -> Arc<Mutex<Slot>> {
        let mut slots = self.slots.lock().unwrap_or_else(|e| e.into_inner());
        let key = (*owner, *tv);
        if !slots.contains_key(&key) && slots.len() >= MOST {
            if let Some(oldest) = slots.iter().min_by_key(|(_, (used, _))| *used).map(|(k, _)| *k) {
                slots.remove(&oldest);
            }
        }
        let (used, slot) = slots.entry(key).or_default();
        *used = now;
        slot.clone()
    }

    // The newest pass here, to learn what it is ordered under
    fn newest(store: &dyn PieceStore, dir: &str) -> io::Result<Pass> {
        let names = store.list_page(&format!("{dir}pass/"), "", 1024)?;
        read_pass(store, names.last().ok_or_else(|| denied("no pass for this TV"))?)
    }

    // The pass the Worker names now, in the slot
    fn refresh(&self, slot: &mut Slot, store: &dyn PieceStore, dir: &str, now: u64) -> io::Result<()> {
        if slot.refused.is_some_and(|at| now >= at && now - at < REFUSED_FOR) {
            return Err(denied("this TV is not let in"));
        }
        if slot.held.as_ref().is_some_and(|h| now >= h.asked() && now - h.asked() < ASK_AFTER) {
            return Ok(());
        }
        let (account, id) = match &slot.held {
            Some(h) => (h.pass().account, h.pass().id),
            None => {
                let p = Self::newest(store, dir)?;
                (p.account, p.id)
            }
        };
        let named = match self.heads.head(&account, &id) {
            Ok(Some(order)) => order,
            Ok(None) => {
                slot.refused = Some(now);
                return Err(denied("no such TV is let in"));
            }
            // the last word still counts until it is FRESH seconds old, which
            // the check itself sees to
            Err(_) if slot.held.is_some() => return Ok(()),
            Err(e) => return Err(denied(e)),
        };
        slot.refused = None;
        let renewed = slot.held.as_mut().map(|h| h.renew(&named, now));
        let taken = match renewed {
            Some(Ok(())) => return Ok(()),
            Some(Err(Stale::Back)) => Err(denied("the TV's pass went back")),
            _ => read_pass(store, &format!("{dir}{}", pass_file(&named))).and_then(|pass| {
                if (pass.account, pass.id) != (account, id) {
                    return Err(denied("another TV's pass"));
                }
                Held::new(pass, &named, now, slot.held.as_ref()).map_err(|_| denied("not the pass that was ordered"))
            }),
        };
        match taken {
            Ok(held) => {
                slot.held = Some(held);
                Ok(())
            }
            Err(e) => {
                slot.refused = Some(now);
                Err(e)
            }
        }
    }

    pub fn answer(&self, req: &Request, owner: &Key, inner: &str, store: &dyn PieceStore, maker: Maker, now: u64) -> Answer {
        match self.perform(req, owner, inner, store, maker, now) {
            Ok(bytes) => Answer::ok(bytes),
            Err(e) => Answer::status(
                match e.kind() {
                    io::ErrorKind::NotFound => Status::NotFound,
                    io::ErrorKind::PermissionDenied => Status::Refused,
                    _ => Status::Failed,
                },
                &e.to_string(),
            ),
        }
    }

    // `inner`: the name asked for, in the owner's space
    fn perform(&self, req: &Request, owner: &Key, inner: &str, store: &dyn PieceStore, maker: Maker, now: u64) -> io::Result<Vec<u8>> {
        let tv = req.from;
        let own = inner.strip_prefix("tv/").and_then(|r| r.strip_prefix(hex::encode(tv).as_str())).and_then(|r| r.strip_prefix('/'));
        let wants = match (req.op, own) {
            (Op::Put, Some("note")) => Wants::Note(req.body.len() as u64),
            (Op::Get | Op::Range | Op::Exists, Some(name)) => {
                Wants::File(name.strip_prefix("shelf/").ok_or_else(|| denied("not on this TV's shelf"))?)
            }
            (Op::Get | Op::Range | Op::Exists, None) => {
                Wants::Object(crate::shared::referenced_bundle(inner).ok_or_else(|| denied("not something a TV plays"))?)
            }
            _ => return Err(denied("a TV plays, and leaves its note")),
        };
        let slot = self.slot(owner, &tv, now);
        {
            let mut slot = slot.lock().unwrap_or_else(|e| e.into_inner());
            self.refresh(&mut slot, store, &dir(owner, &tv), now)?;
            let held = slot.held.as_ref().ok_or_else(|| denied("no pass for this TV"))?;
            // the pass the Worker names, and the person's device made it so
            if held.pass().keys.keys.is_empty() {
                return Err(denied(REMOVED));
            }
            held.may(&tv, wants, maker, now).map_err(|_| denied("this TV was not given that"))?;
        }
        let full = format!("{}{inner}", owner_prefix(owner));
        match req.op {
            Op::Get => crate::resource::get(store, &full),
            Op::Range => store.get_range(&full, req.a, req.b.min(crate::wire::MOST_FRAME as u64 / 2)),
            Op::Exists => Ok(vec![u8::from(store.exists(&full)?)]),
            _ => store.put(&full, &req.body).map(|_| Vec::new()),
        }
    }
}

fn read_pass(store: &dyn PieceStore, name: &str) -> io::Result<Pass> {
    // a pass that is not here is this box's lack, never the film's: said as a
    // refusal, so the TV asks another box and does not take the film for lost
    let bytes = store.get(name).map_err(|e| if e.kind() == io::ErrorKind::NotFound { denied("this box has not the TV's newest pass") } else { e })?;
    Pass::decode(&bytes).map_err(|_| denied("this TV's pass does not read"))
}

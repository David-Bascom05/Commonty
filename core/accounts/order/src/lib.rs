#![forbid(unsafe_code)]
// `name` is in the subset Aeneas translates to Lean (proofs/code/SUBSET.md)
#![allow(clippy::manual_range_contains)]
// Ordered repository records (docs/design/git.md, Public and private): the
// users Worker orders every repository record of an account, one chain per
// repository, and signs each place with its names key. A device writes in the
// clear only when the Worker's current record, asked for with a fresh nonce,
// says public and is the newest record the device holds, so a device that
// missed the repository going private writes nothing in the clear, however
// many boxes are away. Modelled in proofs/model/Git/Lfs.lean (`Step.plainOrdered`).

pub mod name;

pub type Hash = [u8; 32];

pub const PLACE_CONTEXT: &[u8] = b"commonty git visibility place v1\0";
pub const VIEW_CONTEXT: &[u8] = b"commonty git visibility view v1\0";
pub const ORDER_CONTEXT: &[u8] = b"commonty git visibility order v1\0";
pub const READ_CONTEXT: &[u8] = b"commonty git visibility read v1\0";
pub const MIGRATED_CONTEXT: &[u8] = b"commonty git visibility migrated v1\0";

// One ordered record: its place in the repository's chain (from 1), the
// record's own number and id (the BLAKE3 of its signed bytes), what it says,
// and the place before it
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Head {
    pub index: u64,
    pub seq: u64,
    pub meta: Hash,
    pub public: bool,
    pub prev: Hash,
}

fn push_head(m: &mut Vec<u8>, h: &Head) {
    m.extend_from_slice(&h.index.to_be_bytes());
    m.extend_from_slice(&h.seq.to_be_bytes());
    m.extend_from_slice(&h.meta);
    m.push(if h.public { 1 } else { 0 });
    m.extend_from_slice(&h.prev);
}

// what the names key signs for a place: the fleet (the names log's owner),
// the account, the repository (an opaque hash of its owner and name) and
// the head
pub fn place_bytes(fleet: &Hash, account: &Hash, repo: &Hash, h: &Head) -> Vec<u8> {
    let mut m = PLACE_CONTEXT.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(repo);
    push_head(&mut m, h);
    m
}

// what the names key signs for an answer to a read: the asker's nonce, the
// Worker's time, the head or none, and whether the account's repositories
// are all ordered (`migrated`)
pub fn view_bytes(fleet: &Hash, account: &Hash, repo: &Hash, head: Option<&Head>, migrated: bool, nonce: &Hash, at: u64) -> Vec<u8> {
    let mut m = VIEW_CONTEXT.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(repo);
    match head {
        Some(h) => {
            m.push(1);
            push_head(&mut m, h);
        }
        None => m.push(0),
    }
    m.push(if migrated { 1 } else { 0 });
    m.extend_from_slice(nonce);
    m.extend_from_slice(&at.to_be_bytes());
    m
}

// what a device of the account signs to order a record
pub fn order_bytes(fleet: &Hash, account: &Hash, repo: &Hash, seq: u64, meta: &Hash, public: bool, time: u64) -> Vec<u8> {
    let mut m = ORDER_CONTEXT.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(repo);
    m.extend_from_slice(&seq.to_be_bytes());
    m.extend_from_slice(meta);
    m.push(if public { 1 } else { 0 });
    m.extend_from_slice(&time.to_be_bytes());
    m
}

// what a device of the account signs to read the current record
pub fn read_bytes(fleet: &Hash, account: &Hash, repo: &Hash, nonce: &Hash, time: u64) -> Vec<u8> {
    let mut m = READ_CONTEXT.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(repo);
    m.extend_from_slice(nonce);
    m.extend_from_slice(&time.to_be_bytes());
    m
}

// what a device signs to say every repository of the account is ordered
pub fn migrated_bytes(fleet: &Hash, account: &Hash, time: u64) -> Vec<u8> {
    let mut m = MIGRATED_CONTEXT.to_vec();
    m.extend_from_slice(fleet);
    m.extend_from_slice(account);
    m.extend_from_slice(&time.to_be_bytes());
    m
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // a record at or below the current number that is not the current one
    Behind,
    // the device's newest record is not the ordered one: it missed a record,
    // or holds one the Worker never ordered
    NotCurrent,
    // the ordered record says private
    Private,
    // no ordered record, and the device's view of storage is not whole
    // (every box answering): nothing in the clear until one of the two
    Unordered,
    // the record is older than one this device has seen
    Older,
}

// The Worker's rule for a new record: the chain only goes forward. The same
// record again (a retry) answers the head as it is; anything else must have a
// higher number than the head. `prev` is the hash of the head's place.
pub fn next(head: Option<&Head>, seq: u64, meta: &Hash, public: bool, prev: &Hash) -> Result<Head, Refused> {
    match head {
        None => Ok(Head { index: 1, seq, meta: *meta, public, prev: [0; 32] }),
        Some(h) if h.seq == seq && h.meta == *meta && h.public == public => Ok(*h),
        Some(h) if seq > h.seq && h.index < u64::MAX => Ok(Head { index: h.index + 1, seq, meta: *meta, public, prev: *prev }),
        Some(_) => Err(Refused::Behind),
    }
}

// The newest record a device holds: its number, its id and what it says
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Newest {
    pub seq: u64,
    pub id: Hash,
    pub public: bool,
}

// The device's rule for writing in the clear. With an ordered record: only
// when it says public and is the newest record the device holds. With none
// (a repository made before records were ordered): only on a view of
// storage that is whole, every box answering, whose newest record says
// public. Never on a record older than one the device has seen.
pub fn may_publish(head: Option<&Head>, newest: Option<&Newest>, seen: u64, whole: bool) -> Result<(), Refused> {
    let Some(n) = newest else { return Err(Refused::NotCurrent) };
    if n.seq < seen {
        return Err(Refused::Older);
    }
    match head {
        Some(h) => {
            if h.seq != n.seq || h.meta != n.id {
                return Err(Refused::NotCurrent);
            }
            if !h.public {
                return Err(Refused::Private);
            }
            Ok(())
        }
        None => {
            if !whole {
                return Err(Refused::Unordered);
            }
            if !n.public {
                return Err(Refused::Private);
            }
            Ok(())
        }
    }
}

// Whether a repository's first record is ordered: only on a whole view, or
// once the account says every repository it had is ordered (`migrated`).
// Ordered from a partial view, a first record could stand above a record
// on a box the device did not reach that the Worker never saw; left
// unordered, it is a record as before ordering, and writing in the clear
// still needs the whole view. After the first, every record is ordered.
pub fn order_first(migrated: bool, whole: bool) -> bool {
    migrated || whole
}

pub const NUMBER_CONTEXT: &[u8] = b"commonty git number v1\0";
// What the counter signs: the repository's opaque id, the number, and the
// hash of the record it goes to (ticket_subject, without the number). Nothing of its content.
pub fn number_message(rid: &[u8; 16], number: u64, subject_hash: &[u8; 32]) -> Vec<u8> {
    let mut m = NUMBER_CONTEXT.to_vec();
    m.extend_from_slice(rid);
    m.extend_from_slice(&number.to_be_bytes());
    m.extend_from_slice(subject_hash);
    m
}

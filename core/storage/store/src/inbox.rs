// Saving while locked (docs/design/app.md, Using it). The device holds no
// secret then: a new file is sealed to the inbox key of the account's
// current generation (`inbox-key` beside the catalog, written whenever the
// device's keys are) and kept in `inbox/` on this device. Unlocked, the
// client opens each item and saves it as any other file
// (Client::take_inbox); it reaches boxes only then, under the generation
// current at that time. One that cannot be taken in is held, never dropped,
// and holds back none after it: it waits in `inbox-held/`, which the version
// before this one does not look at, as that one stops at the first it cannot
// open.
use crate::account::{Account, ACCOUNT};
use crate::boxes::atomic_write;
use crate::codec::{Reader, Writer};
use crate::crypto::random_bytes;
use crate::keys::{seal_to, Key, Ring};
use crate::Error;
use commonty_storage_core::index::VersionId;
use commonty_storage_core::inbox::{seal_gen, takes};
use std::fs;
use std::path::{Path, PathBuf};

pub const INBOX: &str = "inbox";
pub const INBOX_HELD: &str = "inbox-held";
pub const INBOX_KEY: &str = "inbox-key";
const KEY_MAGIC: &[u8; 8] = b"CTYINBK1";
const ITEM_MAGIC: &[u8; 8] = b"CTYINBX1";
// a change made while the client was away: a build before this one does not
// open it, and holds it
const CHANGE_MAGIC: &[u8; 8] = b"CTYINBX2";

/// A file as it was made to be while this device's client was away: what it
/// was made from, so that it goes on that and beside anything since
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub path: String,
    /// none: deleted
    pub data: Option<Vec<u8>>,
    /// the version it was made from (none: there was no file)
    pub base: Option<VersionId>,
    /// the conflict copies it takes in
    pub over: Vec<VersionId>,
}

/// What an item holds
pub enum Item {
    File(String, Vec<u8>),
    Change(Change),
}

pub fn encode_key(gen: u64, public: &Key) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(KEY_MAGIC);
    w.u64(gen);
    w.raw(public);
    w.buf
}

fn decode_key(b: &[u8]) -> Result<(u64, Key), Error> {
    let mut r = Reader::new(b);
    if r.raw(8)? != KEY_MAGIC {
        return Err(Error::Corrupt("inbox key"));
    }
    let gen = r.u64()?;
    let public = r.hash()?;
    if !r.done() {
        return Err(Error::Corrupt("inbox key"));
    }
    Ok((gen, public))
}

// What a locked device seals to: the inbox key it last wrote, while the
// account it holds is still at that generation (core::inbox::seal_gen).
pub fn locked_key(dir: &Path) -> Result<(u64, Key), Error> {
    let (gen, public) = decode_key(&fs::read(dir.join(INBOX_KEY)).map_err(|_| {
        Error::Refused("this device has not been unlocked since it was set up".into())
    })?)?;
    let account = match fs::read(dir.join(ACCOUNT)) {
        Ok(b) => Account::decode(&b)?.gen(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => 0,
        Err(e) => return Err(e.into()),
    };
    let g = seal_gen(gen, account).ok_or(Error::Refused(
        "the account moved on since this device was last unlocked: unlock to save".into(),
    ))?;
    Ok((g, public))
}

// A file saved while locked, sealed and kept until the next unlock. Names
// sort in the order they were saved, so a later save of a path wins: by the
// second, then by a number counted up within it. The clock set back changes
// no order: a save is never named before one already waiting.
pub fn save_locked(dir: &Path, path: &str, data: &[u8], now: u64) -> Result<String, Error> {
    let mut plain = Writer::default();
    plain.str(path);
    plain.bytes(data);
    keep(dir, ITEM_MAGIC, &plain.buf, now)
}

/// A change kept, sealed, until the client takes it in; the item's name
pub fn save_change(dir: &Path, change: &Change, now: u64) -> Result<String, Error> {
    let version = |w: &mut Writer, v: &VersionId| {
        w.u64(v.device);
        w.u64(v.seq);
    };
    let mut plain = Writer::default();
    plain.str(&change.path);
    plain.u8(u8::from(change.data.is_some()));
    plain.bytes(change.data.as_deref().unwrap_or_default());
    plain.u8(u8::from(change.base.is_some()));
    change.base.iter().for_each(|b| version(&mut plain, b));
    plain.u64(change.over.len() as u64);
    change.over.iter().for_each(|o| version(&mut plain, o));
    keep(dir, CHANGE_MAGIC, &plain.buf, now)
}

/// An item a later one has taken the place of
pub fn remove(dir: &Path, name: &str) -> Result<(), Error> {
    match fs::remove_file(at(dir, name)) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

fn keep(dir: &Path, magic: &[u8; 8], plain: &[u8], now: u64) -> Result<String, Error> {
    let (gen, public) = locked_key(dir)?;
    let mut w = Writer::default();
    w.raw(magic);
    w.u64(gen);
    w.raw(&seal_to(&public, plain)?);
    let (at, seq) = next_in_order(&items(dir)?, now);
    // two programs saving at once may count the same: never one name for both
    let tail: [u8; 8] = random_bytes()?;
    let name = format!("{at:016x}-{seq:016x}{}", crate::stripe::hex(&tail));
    atomic_write(dir, &format!("{INBOX}/{name}"), &w.buf, None)?;
    Ok(name)
}

// The second and the number after every item waiting. App 0.13 and before
// wrote a random number there: past its end the next second is taken
fn next_in_order(waiting: &[String], now: u64) -> (u64, u64) {
    let last = waiting.iter().filter_map(|n| {
        let seq = u64::from_str_radix(n.get(17..33)?, 16).ok()?;
        Some((saved_at(n), seq))
    });
    match last.max() {
        Some((at, seq)) if at >= now => seq.checked_add(1).map_or((at.saturating_add(1), 0), |s| (at, s)),
        _ => (now, 0),
    }
}

// Every item waiting, held ones too, oldest first
pub fn items(dir: &Path) -> Result<Vec<String>, Error> {
    let mut names = in_folder(dir, INBOX)?;
    names.extend(in_folder(dir, INBOX_HELD)?);
    names.sort();
    Ok(names)
}

fn in_folder(dir: &Path, folder: &str) -> Result<Vec<String>, Error> {
    match fs::read_dir(dir.join(folder)) {
        Ok(rd) => Ok(rd
            .filter_map(|e| e.ok()?.file_name().into_string().ok())
            .filter(|n| !n.starts_with('.'))
            .collect()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(vec![]),
        Err(e) => Err(e.into()),
    }
}

// Where the item of this name is
pub(crate) fn at(dir: &Path, name: &str) -> PathBuf {
    let held = dir.join(INBOX_HELD).join(name);
    match is_held(name) && held.exists() {
        true => held,
        false => dir.join(INBOX).join(name),
    }
}

// Held items a build before this one left in the inbox itself, moved out
pub(crate) fn set_apart(dir: &Path) -> Result<(), Error> {
    for name in in_folder(dir, INBOX)?.iter().filter(|n| is_held(n)) {
        fs::create_dir_all(dir.join(INBOX_HELD))?;
        fs::rename(dir.join(INBOX).join(name), dir.join(INBOX_HELD).join(name))?;
    }
    Ok(())
}

// An item that could not be taken in is kept under its name with this after
// it: out of its turn from then on, across restarts too
const HELD: &str = "-held";

pub fn is_held(name: &str) -> bool {
    name.ends_with(HELD)
}

// When an item was saved, by its name; 0 for a name not of ours
pub fn saved_at(name: &str) -> u64 {
    name.get(..16).and_then(|t| u64::from_str_radix(t, 16).ok()).unwrap_or(0)
}

// Marked as held and moved out of the inbox; the name it has now
pub(crate) fn hold(dir: &Path, name: &str) -> Result<String, Error> {
    if is_held(name) {
        return Ok(name.to_string());
    }
    let held = format!("{name}{HELD}");
    fs::create_dir_all(dir.join(INBOX_HELD))?;
    fs::rename(dir.join(INBOX).join(name), dir.join(INBOX_HELD).join(&held))?;
    Ok(held)
}

// The saves kept here that could not be read, for the status, no key needed:
// how many, and when the oldest was saved
pub fn unread(dir: &Path) -> Option<(usize, u64)> {
    unread_read(dir).ok().flatten()
}

/// The same, and an error when the inbox cannot be listed: never "none" for
/// "not known"
pub fn unread_read(dir: &Path) -> Result<Option<(usize, u64)>, Error> {
    let names = items(dir)?;
    let at: Vec<u64> = names.iter().filter(|n| is_held(n)).map(|n| saved_at(n)).collect();
    Ok(at.iter().min().map(|oldest| (at.len(), *oldest)))
}

// One item opened
pub fn open_item(ring: &Ring, sealed: &[u8]) -> Result<Item, Error> {
    let mut r = Reader::new(sealed);
    let magic = r.raw(8)?;
    if magic != ITEM_MAGIC && magic != CHANGE_MAGIC {
        return Err(Error::Corrupt("inbox item"));
    }
    let gen = r.u64()?;
    if !takes(ring.current().0, gen) {
        return Err(Error::Refused(format!(
            "an inbox item of generation {gen}, newer than this device's keys"
        )));
    }
    let plain = ring.gen(gen)?.inbox_open(r.rest())?;
    let mut p = Reader::new(&plain);
    let path = p.string()?;
    let item = if magic == ITEM_MAGIC {
        Item::File(path, p.bytes()?.to_vec())
    } else {
        let version = |p: &mut Reader| Ok::<_, Error>(VersionId { device: p.u64()?, seq: p.u64()? });
        let there = p.u8()? != 0;
        let data = p.bytes()?.to_vec();
        let base = if p.u8()? != 0 { Some(version(&mut p)?) } else { None };
        let over = (0..p.u64()?).map(|_| version(&mut p)).collect::<Result<_, _>>()?;
        Item::Change(Change { path, data: there.then_some(data), base, over })
    };
    if !p.done() {
        return Err(Error::Corrupt("inbox item"));
    }
    Ok(item)
}

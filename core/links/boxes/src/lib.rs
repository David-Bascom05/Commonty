//! Links over the boxes (docs/design/links.md). The sealed packs of all of a
//! member's links lie in one shared space of theirs, which holds nothing
//! else: a door is given what opens each stored chunk of it, and finds bytes
//! sealed once more, to the link.

pub mod serving;

use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_keys::content::{Content, Opener};
use commonty_accounts_limited::ordered;
use commonty_buckets_files::publish::{chunks, hashes};
use commonty_links::door::{Door, Order, Refused, Worker};
use commonty_links::index::{Entry, Index, Parts};
use commonty_links::link::Key;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// How often a door reads who is a member still.
const MEMBERS: Duration = Duration::from_secs(600);
/// How soon again while they never came.
const FIRST: Duration = Duration::from_secs(8);
/// And how soon again for a device it does not know.
const UNKNOWN: Duration = Duration::from_secs(60);

fn pack_name(id: &Key, pack: u32) -> String {
    format!("{}/{pack}", hex::encode(id))
}

/// Puts one of a link's packs into the space under a number no pack had, and
/// says which. `next` is [`Parts::next`], or 0 for a new link, and moves on.
/// The caller commits, once for all.
pub fn put_pack(content: &mut Content<'_>, id: &Key, next: &mut u32, from: &mut dyn Read, time: u64) -> Result<u32, String> {
    let there: HashSet<String> = content.entries().into_iter().map(|e| e.name).collect();
    // one there already is from a change that stopped half way: a door may know
    // it, so it is not written over
    let pack = (*next..u32::MAX).find(|n| !there.contains(&pack_name(id, *n))).ok_or("this link's numbers are used up")?;
    *next = pack + 1;
    content.put_reader(&pack_name(id, pack), from, time).map(|_| pack)
}

/// Puts more after what a pack has, before any index names it: a long one is
/// stored in steps, each committed. `at` is how long it is, in whole MiB.
pub fn more_pack(content: &mut Content<'_>, id: &Key, pack: u32, at: u64, from: &mut dyn Read, time: u64) -> Result<(), String> {
    content.append_reader(&pack_name(id, pack), at, from, time)
}

/// How long a pack is so far, and when it was last added to.
pub fn pack_there(content: &Content<'_>, id: &Key, pack: u32) -> Option<(u64, u64)> {
    let name = pack_name(id, pack);
    content.entries().into_iter().find(|e| e.name == name).map(|e| (e.size, e.time))
}

/// A link's packs that are there, and when each was last added to.
pub fn packs_there(content: &Content<'_>, id: &Key) -> Vec<(u32, u64)> {
    let of = format!("{}/", hex::encode(id));
    content.entries().into_iter().filter_map(|e| Some((e.name.strip_prefix(&of)?.parse().ok()?, e.time))).collect()
}

/// Takes a link's packs out of the space, but those to `keep`: all of them for
/// an ended link, and what a changed one no longer shows. Only once the index
/// without them is ordered, or the link would name what is gone. True if there
/// were any: the caller commits.
pub fn remove_packs(content: &mut Content<'_>, id: &Key, keep: &BTreeSet<u32>) -> Result<bool, String> {
    let of = format!("{}/", hex::encode(id));
    let kept: HashSet<String> = keep.iter().map(|n| pack_name(id, *n)).collect();
    let names: Vec<String> =
        content.entries().into_iter().map(|e| e.name).filter(|n| n.starts_with(&of) && !kept.contains(n)).collect();
    names.iter().try_for_each(|n| content.remove(n))?;
    Ok(!names.is_empty())
}

/// What a door needs to serve a link that shows `packs`, with its list in the
/// pack `list`. `last`: the parts made before, whose chunks are not read again
/// for their hashes.
pub fn parts(content: &Content<'_>, id: &Key, list: u32, packs: &BTreeSet<u32>, next: u32, last: Option<&Parts>) -> Result<Parts, String> {
    let known = hashes(last.iter().flat_map(|p| p.packs.values().flatten()));
    let each = packs.iter().chain([&list]).map(|n| chunks(content, &pack_name(id, *n), &known).map(|(c, _)| (*n, c)));
    Ok(Parts { list, next, packs: each.collect::<Result<_, _>>()? })
}

/// Whether doors can still read what these parts name: the space's reader key
/// moves when one of the member's devices goes, and with it every opener.
pub fn current(content: &Content<'_>, id: &Key, parts: &Parts) -> Result<bool, String> {
    let Some(made) = parts.packs.get(&parts.list).and_then(|p| p.first()) else { return Ok(false) };
    let made: Opener = serde_json::from_str(&made.key).map_err(|e| e.to_string())?;
    let now = content.range_file(&pack_name(id, parts.list))?.openers();
    Ok(now.first().is_some_and(|o| o.reader() == made.reader()))
}

/// The same parts with openers that work now. No chunk is read for it. Every
/// device of the member looks after each unlock and now and then, and the one
/// that took another device away at once (docs/design/links.md).
pub fn renewed(content: &Content<'_>, id: &Key, parts: &Parts) -> Result<Parts, String> {
    self::parts(content, id, parts.list, &parts.packs.keys().copied().collect(), parts.next, Some(parts))
}

/// The id a member's index has at the users Worker.
pub fn list_id(account: &Key) -> Key {
    Sha256::digest([b"commonty links index v1\0".as_slice(), account].concat()).into()
}

/// The next index, made from the one the users Worker says holds now: the only
/// kind that can be ordered.
pub struct Next(Index);

impl Next {
    /// `base` is the index this device knows, None if there never was one, and
    /// `links` what the next has. Refused if another holds at the Worker: a
    /// device with an old one would otherwise order an ended link in again.
    /// Read what is there then, and make the change to that.
    pub fn new(users: &Users, account: &Key, base: Option<&Index>, links: BTreeMap<String, Entry>) -> Result<Next, String> {
        let (now, _) = users.read_list(account, &list_id(account))?;
        let known = base.map(|b| (b.number, commonty_links::index::digest(&b.bytes())));
        if now.map(|o| (o.number, o.digest)) != known {
            return Err("another device changed the links meanwhile".into());
        }
        let number = now.map_or(0, |o| o.number).checked_add(1).ok_or("the index's numbers are used up")?;
        let index = Index { number, links };
        // one a door does not read would stop every link of the member's
        match Index::read(&index.bytes()) {
            Some(_) => Ok(Next(index)),
            None => Err("these are more links than one can have".into()),
        }
    }

    pub fn index(&self) -> &Index {
        &self.0
    }

    /// Has the users Worker order it: every door serves by it within
    /// [`commonty_links::door::FRESH`] seconds, and by none before it. Refused
    /// if another device ordered one since it was made.
    pub fn order(&self, users: &Users, account: &Key, by: &dyn Speaker) -> Result<(), String> {
        let next = ordered::Order {
            number: self.0.number,
            digest: commonty_links::index::digest(&self.0.bytes()),
            public: !self.0.links.is_empty(),
        };
        users.order_list(account, by, &list_id(account), &next)
    }
}

fn sent_bytes(fleet: &Key, account: &Key, digest: &Key) -> Vec<u8> {
    [b"commonty links to a door v1\0".as_slice(), fleet, account, digest].concat()
}

/// A device's signature under an index it sends a door, or asks one for.
pub fn sign(users: &Users, account: &Key, by: &dyn Speaker, digest: &Key) -> [u8; 64] {
    by.sign(&sent_bytes(&users.owner(), account, digest))
}

/// What a device asks a door about what was added through its links, as its
/// signature has it. `what` is the request, `list`, `opened`, or `get` or `drop` with the
/// link and the file. The file's number is used once, so the same request again
/// does nothing new.
pub fn waiting(what: &str) -> Key {
    Sha256::digest([b"commonty links waiting v1\0".as_slice(), what.as_bytes()].concat()).into()
}

/// The users Worker as a door asks it, and who is a member.
#[derive(Clone)]
pub struct Asked {
    users: Arc<Users>,
    /// When the names were last asked for, and whether they ever came.
    read: Arc<Mutex<(Option<Instant>, bool)>>,
}

impl Asked {
    pub fn new(users: Arc<Users>) -> Asked {
        Asked { users, read: Arc::default() }
    }

    /// False while there are none to go by: then nobody is known to be a
    /// member, nor known not to be.
    fn names(&self, no_older: Duration) -> bool {
        let mut read = self.read.lock().unwrap_or_else(|p| p.into_inner());
        let (asked, came) = *read;
        // asked counts: what is known stays in use while the service is away
        let wait = if came { no_older } else { FIRST };
        if asked.is_none_or(|a| a.elapsed() >= wait) {
            let got = self.users.state().is_ok();
            *read = (Some(Instant::now()), came || got);
        }
        read.1
    }

    /// Whether a device of the member `account`, now, sends what has this
    /// digest: known before a byte of it is received.
    pub fn sent(&self, account: &Key, by: &Key, digest: &Key, signature: &[u8; 64], now: u64) -> bool {
        let signed = sent_bytes(&self.users.owner(), account, digest);
        let holds = |k: VerifyingKey| k.verify_strict(&signed, &Signature::from_bytes(signature)).is_ok();
        if !VerifyingKey::from_bytes(by).is_ok_and(holds) {
            return false;
        }
        let known = || {
            let (st, _) = self.users.display_state();
            Users::account_of_way(&st, by) == Some(*account) && st.access(account, Purpose::ContentWrite, now)
        };
        self.names(MEMBERS);
        known() || {
            self.names(UNKNOWN);
            known()
        }
    }
}

impl Worker for Asked {
    fn orders(&self, accounts: &[Key]) -> Option<(Vec<Option<Order>>, u64)> {
        let lists: Vec<(Key, Key)> = accounts.iter().map(|a| (*a, list_id(a))).collect();
        if !self.names(MEMBERS) {
            return None;
        }
        let (orders, at) = self.users.read_lists(&lists).ok()?;
        let (st, _) = self.users.display_state();
        let of = |(account, order): (&Key, Option<ordered::Order>)| {
            let o = order.filter(|_| st.access(account, Purpose::ContentWrite, at))?;
            Some(Order { number: o.number, digest: o.digest, public: o.public })
        };
        Some((accounts.iter().zip(orders).map(of).collect(), at))
    }
}

/// Takes what a device sent for the next index.
pub fn stage(door: &Door, asked: &Asked, account: &Key, by: &Key, bytes: &[u8], signature: &[u8; 64], now: u64) -> Result<Vec<String>, Refused> {
    if !asked.sent(account, by, &commonty_links::index::digest(bytes), signature, now) {
        return Err(Refused::Unknown);
    }
    door.stage(account, bytes)
}

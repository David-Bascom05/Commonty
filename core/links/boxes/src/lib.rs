//! Links over the boxes (docs/design/links.md). The sealed packs of all of a
//! member's links lie in one shared space of theirs, which holds nothing
//! else: a door is given what opens each stored chunk of it, and finds bytes
//! sealed once more, to the link.

use commonty_accounts::{Speaker, Users};
use commonty_accounts_core::policy::Purpose;
use commonty_accounts_keys::content::Content;
use commonty_accounts_limited::ordered;
use commonty_buckets_files::publish::chunks;
use commonty_links::door::{Door, Order, Refused, Worker};
use commonty_links::index::{Index, Parts};
use commonty_links::link::Key;
use ed25519_dalek::{Signature, VerifyingKey};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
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

/// Puts one of a link's packs into the space. The caller commits, once for all.
pub fn put_pack(content: &mut Content<'_>, id: &Key, pack: u32, from: &mut dyn Read, time: u64) -> Result<(), String> {
    content.put_reader(&pack_name(id, pack), from, time)
}

/// Takes a link's packs out of the space. The caller commits.
pub fn remove_packs(content: &mut Content<'_>, id: &Key) -> Result<(), String> {
    let of = format!("{}/", hex::encode(id));
    let names: Vec<String> = content.entries().into_iter().map(|e| e.name).filter(|n| n.starts_with(&of)).collect();
    names.iter().try_for_each(|n| content.remove(n))
}

/// What a door needs to serve a link's packs `0..packs`. `last`: the parts made
/// before, whose chunks are not read again for their hashes.
pub fn parts(content: &Content<'_>, id: &Key, packs: u32, last: Option<&Parts>) -> Result<Parts, String> {
    let known: HashMap<&str, &str> =
        last.iter().flat_map(|p| p.packs.iter().flatten()).map(|c| (c.key.as_str(), c.hash.as_str())).collect();
    let packs = (0..packs).map(|n| chunks(content, &pack_name(id, n), &known).map(|(c, _)| c));
    Ok(Parts { packs: packs.collect::<Result<_, _>>()? })
}

/// The id a member's index has at the users Worker.
pub fn list_id(account: &Key) -> Key {
    Sha256::digest([b"commonty links index v1\0".as_slice(), account].concat()).into()
}

/// The number the next index has.
pub fn next_number(users: &Users, account: &Key) -> Result<u64, String> {
    let (now, _) = users.read_list(account, &list_id(account))?;
    now.map_or(0, |o| o.number).checked_add(1).ok_or_else(|| "the index's numbers are used up".into())
}

/// Has the users Worker order `index`: every door serves by it within
/// [`commonty_links::door::FRESH`] seconds, and by none before it. Refused if
/// another device ordered one meanwhile: read what is there and make it anew.
pub fn order(users: &Users, account: &Key, by: &dyn Speaker, index: &Index) -> Result<(), String> {
    let next = ordered::Order {
        number: index.number,
        digest: commonty_links::index::digest(&index.bytes()),
        public: !index.links.is_empty(),
    };
    users.order_list(account, by, &list_id(account), &next)
}

fn sent_bytes(fleet: &Key, account: &Key, bytes: &[u8]) -> Vec<u8> {
    [b"commonty links to a door v1\0".as_slice(), fleet, account, &commonty_links::index::digest(bytes)].concat()
}

/// A device's signature under an index or parts it sends a door.
pub fn sign(users: &Users, account: &Key, by: &dyn Speaker, bytes: &[u8]) -> [u8; 64] {
    by.sign(&sent_bytes(&users.owner(), account, bytes))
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

    /// Whether a device of the member `account`, now, sent these bytes.
    pub fn sent(&self, account: &Key, by: &Key, bytes: &[u8], signature: &[u8; 64], now: u64) -> bool {
        let signed = sent_bytes(&self.users.owner(), account, bytes);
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
    if !asked.sent(account, by, bytes, signature, now) {
        return Err(Refused::Unknown);
    }
    door.stage(account, bytes)
}

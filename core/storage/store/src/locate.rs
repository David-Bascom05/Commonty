// Where boxes are (docs/design/storage.md, Placement): the region the
// storage Worker saw a box connect from, signed with the Worker's key; the
// home the boxes worked out from what they saw of each other (homes.rs),
// never the Worker's; and homes the owner named itself, signed by one of its
// devices, which win. Nothing a box says of itself counts.

use crate::codec::{Reader, Writer};
use crate::keys::{verify, Signers};
use crate::stripe::hex;
use crate::Error;
use std::collections::BTreeMap;

pub type Key = [u8; 32];

// a box no statement places: all such share one region and one home, so
// pieces are never spread further than is known
pub const UNKNOWN: &str = "unknown";

// what the Worker signs (workers/storage/worker.js, whereMessage)
pub fn where_message(box_key: &Key, region: &str, home: &str, at: u64) -> String {
    format!(
        "commonty storage where v1\n{}\n{region}\n{home}\n{at}",
        hex(box_key)
    )
}

// what an owner's device signs to name a box's home (homeMessage)
pub fn home_message(box_key: &Key, home: &str, at: u64) -> String {
    format!("commonty storage home v1\n{}\n{home}\n{at}", hex(box_key))
}

// the place number a box's key gives it (net's config::place_id)
pub fn box_place(box_key: &Key) -> u64 {
    let h = blake3::hash(format!("commonty box {}", hex(box_key)).as_bytes());
    u64::from_le_bytes(h.as_bytes()[..8].try_into().unwrap_or_default())
}

// The Worker saw this box in this region and home, as of `at`
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Seen {
    pub box_key: Key,
    pub region: String,
    pub home: String,
    pub at: u64,
    pub sig: [u8; 64],
}

impl Seen {
    pub fn valid(&self, worker: &Key) -> bool {
        plain(&self.region)
            && plain(&self.home)
            && verify(
                worker,
                where_message(&self.box_key, &self.region, &self.home, self.at).as_bytes(),
                &self.sig,
            )
    }
}

// The owner named this box's home; an empty name hands it back to the Worker's
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Named {
    pub box_key: Key,
    pub home: String,
    pub at: u64,
    pub signer: Key,
    pub sig: [u8; 64],
}

impl Named {
    pub fn valid(&self, owner: &Signers) -> bool {
        (self.home.is_empty() || plain(&self.home))
            && owner.accepts(&self.signer)
            && verify(
                &self.signer,
                home_message(&self.box_key, &self.home, self.at).as_bytes(),
                &self.sig,
            )
    }
}

// one line, printable, short: as the Worker writes them
fn plain(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.bytes().all(|b| (0x20..0x7f).contains(&b))
}

// Each box's region and home by its place: the region from the newest
// statement the Worker signed, the home from `homes` (homes::compute) unless
// the owner's newest name for it says otherwise. A box with neither is not
// in it; a box with a home and no region is in the unknown region.
pub fn locate(
    seen: &[Seen],
    named: &[Named],
    worker: &Key,
    owner: &Signers,
    homes: &BTreeMap<Key, String>,
) -> BTreeMap<u64, (String, String)> {
    locate_with(seen, named, worker, &|n| n.valid(owner), homes)
}

// the same, with names taken when `named_ok` says (a box serving several
// owners takes a name any of them signed)
pub fn locate_with(
    seen: &[Seen],
    named: &[Named],
    worker: &Key,
    named_ok: &dyn Fn(&Named) -> bool,
    homes: &BTreeMap<Key, String>,
) -> BTreeMap<u64, (String, String)> {
    let mut newest: BTreeMap<Key, &Seen> = BTreeMap::new();
    for s in seen.iter().filter(|s| s.valid(worker)) {
        if newest.get(&s.box_key).is_none_or(|o| s.at > o.at) {
            newest.insert(s.box_key, s);
        }
    }
    let mut names: BTreeMap<Key, &Named> = BTreeMap::new();
    for n in named.iter().filter(|n| named_ok(n)) {
        if names.get(&n.box_key).is_none_or(|o| n.at > o.at) {
            names.insert(n.box_key, n);
        }
    }
    let mut keys: std::collections::BTreeSet<Key> = newest.keys().copied().collect();
    keys.extend(homes.keys().copied());
    keys.into_iter()
        .map(|k| {
            let region = newest.get(&k).map_or(UNKNOWN.to_string(), |s| s.region.clone());
            // the two kinds of home never meet: a name is not an observed id.
            // The Worker's own word on a home is never taken.
            let home = match names.get(&k) {
                Some(n) if !n.home.is_empty() => format!("owner:{}", n.home),
                _ => homes.get(&k).cloned().unwrap_or_else(|| UNKNOWN.to_string()),
            };
            (box_place(&k), (region, home))
        })
        .collect()
}

pub fn encode(seen: &[Seen], named: &[Named]) -> Vec<u8> {
    let mut w = Writer::default();
    w.raw(b"commonty where v1");
    w.u64(seen.len() as u64);
    for s in seen {
        w.raw(&s.box_key);
        w.str(&s.region);
        w.str(&s.home);
        w.u64(s.at);
        w.raw(&s.sig);
    }
    w.u64(named.len() as u64);
    for n in named {
        w.raw(&n.box_key);
        w.str(&n.home);
        w.u64(n.at);
        w.raw(&n.signer);
        w.raw(&n.sig);
    }
    w.buf
}

pub fn decode(bytes: &[u8]) -> Result<(Vec<Seen>, Vec<Named>), Error> {
    let mut r = Reader::new(bytes);
    if r.raw(17)? != b"commonty where v1" {
        return Err(Error::Corrupt("not a where file"));
    }
    let mut seen = Vec::new();
    for _ in 0..r.count(32 + 8 + 8 + 8 + 64)? {
        seen.push(Seen {
            box_key: r.hash()?,
            region: r.string()?,
            home: r.string()?,
            at: r.u64()?,
            sig: r.raw(64)?.try_into().map_err(|_| Error::Corrupt("where"))?,
        });
    }
    let mut named = Vec::new();
    for _ in 0..r.count(32 + 8 + 8 + 32 + 64)? {
        named.push(Named {
            box_key: r.hash()?,
            home: r.string()?,
            at: r.u64()?,
            signer: r.hash()?,
            sig: r.raw(64)?.try_into().map_err(|_| Error::Corrupt("where"))?,
        });
    }
    if !r.done() {
        return Err(Error::Corrupt("where"));
    }
    Ok((seen, named))
}

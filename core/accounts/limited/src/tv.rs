//! A TV's pass (docs/design/tv.md): the one limited key a TV has, and the
//! stored objects its videos are in. A box serves a TV by it alone.
//!
//! The person's devices write the pass into their space on each box, one file
//! a number, and order its head at the users Worker as any key list. A box
//! goes by the pass the head it last asked for names, so a box that holds an
//! old one, or one nobody ordered, serves nothing by it.

use crate::check::{check, Answer, Ask, Checker, No, Permit};
use crate::level::Level;
use crate::list::{Auth, Change, Entry, Head, KeyList, Refused, Seen, Stale};
use crate::ordered::Order;
use crate::rules::{Grant, Maker, Now, Reach, MAX_LIFE};
use crate::services::{Actions, Place, Tv};
use commonty_accounts_core::access::Thing;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

type Bytes32 = [u8; 32];

/// The most a TV's note holds: it is one file, written over.
pub const NOTE_MOST: u64 = 64 * 1024;
/// The objects a pass names at most: at 16 MiB each, a terabyte of videos.
pub const OBJECTS_MOST: usize = 65_536;
const HEADER_MOST: usize = 16 * 1024;
const MAGIC: &[u8] = b"commonty tv pass v1\0";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Header {
    number: u64,
    account: String,
    id: String,
    shelf: Thing,
    keys: KeyList,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    /// One more with every change.
    pub number: u64,
    /// The account whose device orders it, and the random name it is ordered
    /// under.
    pub account: Bytes32,
    pub id: Bytes32,
    /// What the key reaches.
    pub shelf: Thing,
    /// The TV's key, or none once it is removed. Boxes read this, so the key
    /// has no telling name.
    pub keys: KeyList,
    pub objects: BTreeSet<Bytes32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unreadable;

impl Pass {
    /// Lets the TV with this public key in, for as long as a key may live.
    pub fn new(account: Bytes32, id: Bytes32, shelf: Thing, key: &str, public: &Bytes32, now: u64) -> Result<Pass, Refused> {
        let grant = Grant {
            name: "tv".into(),
            reach: vec![Reach { service: Tv::SERVICE.id.into(), thing: shelf, parts: vec!["*".into()], level: None }],
            actions: vec![Tv::Note.def().id.into(), Tv::Play.def().id.into()],
            level: Level::All,
            no_asking: true,
            made: now,
            ends: now.saturating_add(MAX_LIFE),
            from: vec![],
            max_bytes: NOTE_MOST,
        };
        let mut keys = KeyList::default();
        let auth = Auth::Proof { public: hex(public) };
        keys.apply(&Change::Make { id: key.into(), entry: Entry { grant, auth } }, now)?;
        Ok(Pass { number: 1, account, id, shelf, keys, objects: BTreeSet::new() })
    }

    /// The next pass, reaching just these objects.
    pub fn with_objects(&self, objects: BTreeSet<Bytes32>) -> Result<Pass, Refused> {
        if objects.len() > OBJECTS_MOST {
            return Err(Refused::Full);
        }
        Ok(Pass { number: self.number.checked_add(1).ok_or(Refused::Exhausted)?, objects, ..self.clone() })
    }

    /// The next pass, letting nothing in: the TV is removed.
    pub fn removed(&self, now: u64) -> Result<Pass, Refused> {
        let mut next = self.with_objects(BTreeSet::new())?;
        for id in self.keys.keys.keys() {
            next.keys.apply(&Change::Cancel { id: id.clone() }, now)?;
        }
        Ok(next)
    }

    pub fn encode(&self) -> Vec<u8> {
        let header = Header {
            number: self.number,
            account: hex(&self.account),
            id: hex(&self.id),
            shelf: self.shelf,
            keys: self.keys.clone(),
        };
        let header = serde_json::to_vec(&header).expect("a pass's header");
        let mut out = Vec::with_capacity(MAGIC.len() + 4 + header.len() + self.objects.len() * 32);
        out.extend(MAGIC);
        out.extend((header.len() as u32).to_be_bytes());
        out.extend(header);
        // a set is in order: one pass, one encoding
        for o in &self.objects {
            out.extend(o);
        }
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Pass, Unreadable> {
        let rest = bytes.strip_prefix(MAGIC).ok_or(Unreadable)?;
        let (n, rest) = rest.split_first_chunk::<4>().ok_or(Unreadable)?;
        let n = u32::from_be_bytes(*n) as usize;
        if n > HEADER_MOST {
            return Err(Unreadable);
        }
        let (header, objects) = rest.split_at_checked(n).ok_or(Unreadable)?;
        if objects.len() % 32 != 0 || objects.len() / 32 > OBJECTS_MOST {
            return Err(Unreadable);
        }
        let h: Header = serde_json::from_slice(header).map_err(|_| Unreadable)?;
        let pass = Pass {
            number: h.number,
            account: unhex(&h.account)?,
            id: unhex(&h.id)?,
            shelf: h.shelf,
            keys: h.keys,
            objects: objects.chunks_exact(32).map(|o| o.try_into().expect("32 bytes")).collect(),
        };
        // out of order, repeated or otherwise not as written
        if pass.encode() != bytes {
            return Err(Unreadable);
        }
        Ok(pass)
    }

    /// What is ordered at the users Worker.
    pub fn order(&self) -> Order {
        Order { number: self.number, digest: Sha256::digest(self.encode()).into(), public: false }
    }

    /// The id of the TV's key, if this public key's.
    fn key_of(&self, public: &Bytes32) -> Option<&str> {
        let public = hex(public);
        let held = |e: &Entry| matches!(&e.auth, Auth::Proof { public: p } if *p == public);
        self.keys.keys.iter().find(|(_, e)| held(e)).map(|(id, _)| id.as_str())
    }
}

/// What a TV asks a box for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wants<'a> {
    /// A file of its shelf, by its name there.
    File(&'a str),
    /// A stored object: its pieces and stripe record.
    Object(Bytes32),
    /// To write its note, of this many bytes.
    Note(u64),
}

/// A pass as a box holds it, and the Worker's last word on it.
#[derive(Debug)]
pub struct Held {
    pass: Pass,
    order: Order,
    seen: Seen,
    asked: u64,
}

impl Held {
    /// `pass` under the head the Worker named in answer to a question sent at
    /// `asked`. `before` is what the box went by: a head never goes back.
    pub fn new(pass: Pass, named: &Order, asked: u64, before: Option<&Held>) -> Result<Held, Stale> {
        let order = pass.order();
        if order != *named {
            return Err(Stale::Changed);
        }
        if before.is_some_and(|b| went_back(&b.order, named)) {
            return Err(Stale::Back);
        }
        let mut seen = Seen::default();
        seen.answer(pass.keys.head(), asked)?;
        Ok(Held { pass, order, seen, asked })
    }

    /// The Worker named the same head again.
    pub fn renew(&mut self, named: &Order, asked: u64) -> Result<(), Stale> {
        if went_back(&self.order, named) {
            return Err(Stale::Back);
        }
        if self.order != *named {
            return Err(Stale::Changed);
        }
        self.asked = self.asked.max(asked);
        let head: Head = self.pass.keys.head();
        self.seen.answer(head, asked)
    }

    pub fn pass(&self) -> &Pass {
        &self.pass
    }

    pub fn asked(&self) -> u64 {
        self.asked
    }

    /// Whether the TV that signed with `public` may have this now.
    pub fn may(&self, public: &Bytes32, wants: Wants, maker: Maker, time: u64) -> Result<Permit<Tv>, No> {
        let key = self.pass.key_of(public).ok_or(No::Unknown)?;
        self.may_as(key, wants, maker, time)
    }

    /// The same for a key's id, which the caller has authenticated.
    pub fn may_as(&self, key: &str, wants: Wants, maker: Maker, time: u64) -> Result<Permit<Tv>, No> {
        let object;
        let (action, part, adds) = match wants {
            Wants::File(name) => (Tv::Play, name, 0),
            Wants::Object(o) => {
                if !self.pass.objects.contains(&o) {
                    return Err(No::Refused(crate::rules::Refused::Reach));
                }
                object = format!("pieces/{}", hex(&o));
                (Tv::Play, object.as_str(), 0)
            }
            Wants::Note(bytes) if bytes > NOTE_MOST => return Err(No::Refused(crate::rules::Refused::Full)),
            Wants::Note(bytes) => (Tv::Note, "", bytes),
        };
        let checker = Checker { place: Place::AnyBox, list: &self.pass.keys, seen: &self.seen, space: None };
        // the note is one file written over: nothing else of it is ever stored
        let ask = Ask { key, action, thing: self.pass.shelf, part, adds, frees: 0 };
        match check(&checker, &ask, &Now { time, addr: None, maker, stored: 0 })? {
            Answer::Go(permit) => Ok(permit),
            // a box asks nobody
            Answer::Ask(_) => Err(No::Refused(crate::rules::Refused::Level)),
        }
    }
}

fn went_back(held: &Order, named: &Order) -> bool {
    named.number < held.number || (named.number == held.number && named.digest != held.digest)
}

fn hex(b: &Bytes32) -> String {
    b.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Result<Bytes32, Unreadable> {
    let mut out = [0; 32];
    if s.len() != 64 || !s.bytes().all(|c| matches!(c, b'0'..=b'9' | b'a'..=b'f')) {
        return Err(Unreadable);
    }
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(&s[2 * i..2 * i + 2], 16).map_err(|_| Unreadable)?;
    }
    Ok(out)
}

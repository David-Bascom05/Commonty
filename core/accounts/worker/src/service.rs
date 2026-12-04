// The Durable Object's logic, without Cloudflare: check a signed request, run
// it through accounts-core, extend the hash chain. `prepare` changes nothing,
// so the object writes the record to storage first and `commit`s after.

use crate::wire::{chain, parse, request, signed_bytes, to_entry, Hash, Kind, Malformed, Record};
use commonty_accounts_core::log::{apply, check, new_names, Entry, Key, Names, Refused};
use ed25519_dalek::{Signature, VerifyingKey};
use serde::Serialize;

#[derive(Debug, PartialEq, Eq)]
pub enum Failure {
    Malformed(Malformed),
    BadSignature,
    Refused(Refused),
    // the stored log does not replay: never expected, the object refuses to serve
    Corrupt(u64),
}

impl Failure {
    pub fn status(&self) -> u16 {
        match self {
            Failure::Malformed(_) => 400,
            Failure::BadSignature => 403,
            Failure::Refused(_) => 409,
            Failure::Corrupt(_) => 500,
        }
    }

    pub fn message(&self) -> String {
        match self {
            Failure::Malformed(m) => format!("malformed: {m:?}"),
            Failure::BadSignature => "bad signature".into(),
            Failure::Refused(r) => format!("refused: {r:?}"),
            Failure::Corrupt(i) => format!("stored log does not replay at {i}"),
        }
    }
}

pub fn verify(owner: &Key, e: &Entry, signature: &[u8; 64]) -> bool {
    let Ok(key) = VerifyingKey::from_bytes(&e.signer) else {
        return false;
    };
    key.verify_strict(&signed_bytes(owner, e), &Signature::from_bytes(signature))
        .is_ok()
}

pub struct Prepared {
    pub record: Record,
    entry: Entry,
    head: Hash,
}

pub struct Service {
    owner: Key,
    names: Names,
    records: Vec<Record>,
    head: Hash,
}

#[derive(Serialize)]
pub struct Page<'a> {
    pub count: u64,
    pub head: String,
    pub entries: &'a [Record],
}

impl Service {
    pub fn new(owner: Key) -> Service {
        Service {
            owner,
            names: new_names(owner),
            records: Vec::new(),
            head: [0; 32],
        }
    }

    pub fn names(&self) -> &Names {
        &self.names
    }

    pub fn head(&self) -> Hash {
        self.head
    }

    pub fn len(&self) -> u64 {
        self.records.len() as u64
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    // `now`: the Worker's clock in seconds; the log's time never goes back
    pub fn prepare(&self, kind: Kind, body: &[u8], now: u64) -> Result<Prepared, Failure> {
        let at = now.max(self.names.now);
        let (_, p) = parse(kind, body, at).map_err(Failure::Malformed)?;
        if !verify(&self.owner, &p.entry, &p.signature) {
            return Err(Failure::BadSignature);
        }
        check(&self.names, &p.entry).map_err(Failure::Refused)?;
        let index = self.len();
        let head = chain(
            &self.head,
            index,
            at,
            &signed_bytes(&self.owner, &p.entry),
            &p.signature,
        );
        Ok(Prepared {
            record: Record {
                index,
                at,
                signed: request(&p.entry, &p.signature),
                hash: hex::encode(head),
            },
            entry: p.entry,
            head,
        })
    }

    // the record is stored: take it in
    pub fn commit(&mut self, p: Prepared) -> Result<(), Failure> {
        if p.record.index != self.len() {
            return Err(Failure::Corrupt(p.record.index));
        }
        apply(&mut self.names, &p.entry).map_err(Failure::Refused)?;
        self.records.push(p.record);
        self.head = p.head;
        Ok(())
    }

    pub fn submit(&mut self, kind: Kind, body: &[u8], now: u64) -> Result<Record, Failure> {
        let p = self.prepare(kind, body, now)?;
        let r = p.record.clone();
        self.commit(p)?;
        Ok(r)
    }

    // Rebuilds the state from stored records, in index order. Signatures were
    // checked when each was taken in and are not checked again (CPU); the
    // rules and the chain are.
    pub fn restore(owner: Key, records: Vec<Record>) -> Result<Service, Failure> {
        let mut s = Service::new(owner);
        for r in records {
            let i = r.index;
            let kind = Kind::from_path(&r.signed.action).ok_or(Failure::Corrupt(i))?;
            let p = to_entry(kind, &r.signed, r.at).map_err(|_| Failure::Corrupt(i))?;
            let head = chain(
                &s.head,
                i,
                r.at,
                &signed_bytes(&owner, &p.entry),
                &p.signature,
            );
            if i != s.len() || hex::encode(head) != r.hash {
                return Err(Failure::Corrupt(i));
            }
            apply(&mut s.names, &p.entry).map_err(|_| Failure::Corrupt(i))?;
            s.records.push(r);
            s.head = head;
        }
        Ok(s)
    }

    pub fn page(&self, from: u64, limit: u64) -> Page<'_> {
        let start = (from.min(self.len())) as usize;
        let end = (start as u64).saturating_add(limit).min(self.len()) as usize;
        Page {
            count: self.len(),
            head: hex::encode(self.head),
            entries: &self.records[start..end],
        }
    }
}

// a client's check of a log page sequence: the chain from zero, every
// signature, every rule; returns the state it builds
pub fn check_log(owner: Key, records: &[Record]) -> Result<Names, Failure> {
    let mut names = new_names(owner);
    let mut head = [0u8; 32];
    for (i, r) in records.iter().enumerate() {
        let i = i as u64;
        let kind = Kind::from_path(&r.signed.action).ok_or(Failure::Corrupt(i))?;
        let p = to_entry(kind, &r.signed, r.at).map_err(Failure::Malformed)?;
        if !verify(&owner, &p.entry, &p.signature) {
            return Err(Failure::BadSignature);
        }
        head = chain(
            &head,
            i,
            r.at,
            &signed_bytes(&owner, &p.entry),
            &p.signature,
        );
        if r.index != i || hex::encode(head) != r.hash {
            return Err(Failure::Corrupt(i));
        }
        apply(&mut names, &p.entry).map_err(Failure::Refused)?;
    }
    Ok(names)
}

pub const PAGE: u64 = 500;

#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    Submit(Kind),
    Log { from: u64, limit: u64 },
    NotFound,
    Method,
}

pub fn route(method: &str, path: &str, query: Option<&str>) -> Route {
    let Some(rest) = path.strip_prefix("/v1/") else {
        return Route::NotFound;
    };
    if rest == "log" {
        if method != "GET" {
            return Route::Method;
        }
        let mut from = 0;
        let mut limit = PAGE;
        for pair in query.unwrap_or("").split('&') {
            match pair.split_once('=') {
                Some(("from", v)) => from = v.parse().unwrap_or(0),
                Some(("limit", v)) => limit = v.parse().unwrap_or(PAGE).min(PAGE),
                _ => {}
            }
        }
        return Route::Log { from, limit };
    }
    match Kind::from_path(rest) {
        Some(k) if method == "POST" => Route::Submit(k),
        Some(_) => Route::Method,
        None => Route::NotFound,
    }
}

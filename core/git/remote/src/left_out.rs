//! Asked before anything is moved or deleted: whether this device passes over
//! any record of the repository. What stays and what goes is worked out from
//! the records that count here. One that does not count now, signed by a device
//! that has left the account, or that no box gives back, may name files nothing
//! else names: while there is one, nothing is cleared.
use crate::area::Area;
use crate::record::{hex, id_of, newest_meta, unhex32, Key, Meta, RunRecord, TipRecord};
use crate::repo::area;
use crate::signed::{self, Record};
use crate::storage::Storage;
use commonty_git_core::tips::Id;
use commonty_storage::keys::Signers;
use std::collections::BTreeMap;

#[derive(Default)]
struct Out {
    // by a device that has left: what each is
    left: Vec<String>,
    // not given back, or not what its name says
    unread: Vec<String>,
}

impl Out {
    // a directory's records, each under its hash
    fn read(&mut self, a: &mut dyn Area, dir: &str) -> Vec<(Id, Vec<u8>)> {
        let names: Vec<(String, Id)> = a.names(dir).into_iter().filter_map(|n| unhex32(&n).map(|id| (format!("{dir}/{n}"), id))).collect();
        let bytes = a.get_many(&names.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>());
        let mut out = Vec::new();
        for ((name, id), b) in names.into_iter().zip(bytes) {
            match b {
                Ok(b) if id_of(&b) == id => out.push((id, b)),
                _ => self.unread.push(name[..name.len() - 52].into()),
            }
        }
        out
    }

    // bytes that are what their name says and no record this version reads:
    // where they look like one, a later version's; else nothing, as anyone who
    // runs a box can put there
    fn odd(&mut self, dir: &str, id: &Id, like_one: bool) {
        if like_one {
            self.unread.push(format!("{dir}/{}", &hex(id)[..12]));
        }
    }

    // releases and the like: one a newer record that counts took the place of
    // names nothing that is kept
    fn signed<R: Record>(&mut self, a: &mut dyn Area, at: &At, what: &dyn Fn(&R) -> String) {
        let mut counts: BTreeMap<String, u64> = BTreeMap::new();
        let mut others = Vec::new();
        for (id, b) in self.read(a, R::DIR) {
            match signed::by_its_signer::<R>(&b, &at.owner, at.repo) {
                Err(signed::Not::Read) => self.odd(R::DIR, &id, signed::is_signed(&b)),
                Err(signed::Not::Signed) => {}
                Ok((r, k)) if at.signers.accepts(&k) => {
                    let seq = counts.entry(r.name()).or_default();
                    *seq = r.seq().max(*seq);
                }
                Ok((r, k)) if (at.once)(&k) => others.push(r),
                Ok(_) => {}
            }
        }
        self.left.extend(others.into_iter().filter(|r| counts.get(&r.name()).is_none_or(|s| *s <= r.seq())).map(|r| what(&r)));
    }
}

struct At<'a> {
    owner: Key,
    repo: &'a str,
    signers: Signers,
    // whether the key was ever one of the account's
    once: &'a dyn Fn(&Key) -> bool,
}

impl At<'_> {
    // one that does not count, signed by a device the account once had
    fn left(&self, signer: &Key, valid: &dyn Fn(&Signers) -> bool) -> bool {
        !self.signers.accepts(signer) && (self.once)(signer) && valid(&Signers { owner: self.owner, root: None, devices: vec![*signer] })
    }
}

/// Refuses, with nothing changed, while a record in the repository's place
/// does not count here. `doing`: what is refused, as "Going private".
/// `without`: whether to go on without those no box gives back, where that
/// may be chosen
pub fn none(c: &mut dyn Storage, repo: &str, public: bool, doing: &str, without: Option<bool>) -> Result<(), String> {
    let mut out = Out::default();
    let mut older = Vec::new();
    let mut counts: BTreeMap<String, u64> = BTreeMap::new();
    let current = crate::repo::locate(c, repo).0.map_or(0, |(_, m)| m.seq);
    {
        let (owner, signers) = (c.owner(), c.signers());
        let known = c.signers_ever();
        let once = |k: &Key| known.as_ref().is_none_or(|s| s.accepts(k));
        let at = At { owner, repo, signers, once: &once };
        let mut a = area(c, repo, public);
        let a = a.as_mut();
        let mut metas = Vec::new();
        for (id, b) in out.read(a, "meta") {
            match Meta::decode(&b) {
                None => out.odd("meta", &id, later(&b, b"CGM", &[b"CGM1", b"CGM2", b"CGM3"])),
                Some(m) if at.left(&m.signer, &|s| m.valid(&at.owner, repo, s)) => metas.push((id, m)),
                Some(_) => {}
            }
        }
        if newest_meta(metas).is_some_and(|(_, m)| m.seq >= current) {
            out.left.push("its settings".into());
        }
        for (id, b) in out.read(a, "tips") {
            match TipRecord::decode(&b) {
                None => out.odd("tips", &id, later(&b, b"CGT", &[b"CGT1", b"CGT2"])),
                Some(t) if at.left(&t.signer, &|s| t.valid(&at.owner, repo, s)) => older.push(t),
                Some(t) if t.valid(&at.owner, repo, &at.signers) => {
                    let seq = counts.entry(t.refname.clone()).or_default();
                    *seq = t.seq.max(*seq);
                }
                Some(_) => {}
            }
        }
        let mut runs: BTreeMap<String, u64> = BTreeMap::new();
        let mut others = Vec::new();
        for (id, b) in out.read(a, "ci") {
            match RunRecord::decode(&b) {
                None => out.odd("ci", &id, later(&b, b"CGR", &[b"CGR1"])),
                Some(r) if at.left(&r.signer, &|s| r.valid(&at.owner, repo, s)) => others.push(r),
                Some(r) if r.valid(&at.owner, repo, &at.signers) => {
                    let seq = runs.entry(r.run.clone()).or_default();
                    *seq = r.seq.max(*seq);
                }
                Some(_) => {}
            }
        }
        out.left.extend(others.into_iter().filter(|r| runs.get(&r.run).is_none_or(|s| *s <= r.seq)).map(|r| format!("run {}", r.run)));
        out.signed::<crate::releases::Release>(a, &at, &|r| format!("release {}", r.tag));
        out.signed::<crate::packages::Package>(a, &at, &|p| format!("package {} {}", p.name, p.version));
        out.signed::<crate::caches::Cache>(a, &at, &|k| format!("cache {}", k.key));
        out.signed::<crate::actions::ActionLock>(a, &at, &|_| "its actions".into());
        out.read(a, "checks");
    }
    // an older push of a branch whose newest one holds its commits is held
    let (held, lost): (Vec<_>, Vec<_>) = older.into_iter().partition(|t| counts.get(&t.refname).is_some_and(|s| *s > t.seq));
    let apart = crate::repo::not_reached(c, repo, public, held.iter().filter_map(|t| t.target.clone()).collect())?;
    let lost = lost.into_iter().chain(held.into_iter().filter(|t| t.target.as_ref().is_some_and(|o| apart.contains(o))));
    out.left.extend(lost.map(|t| match t.refname.strip_prefix("refs/tags/") {
        Some(tag) => format!("tag {tag}"),
        None => format!("branch {}", t.refname.strip_prefix("refs/heads/").unwrap_or(&t.refname)),
    }));
    if !out.left.is_empty() {
        return Err(format!(
            "{doing} was stopped and nothing was changed: this repository holds {}, stored by a device that is no longer in the account, and their files would be lost.",
            some(out.left)
        ));
    }
    if !out.unread.is_empty() && without != Some(true) {
        let or = if without.is_some() { ", or go on without what is missing" } else { "" };
        return Err(format!(
            "{doing} was stopped and nothing was changed: {} of this repository's records cannot be read now ({}). Try again when every box is back{or}.",
            out.unread.len(),
            some(out.unread)
        ));
    }
    Ok(())
}

// of the kind `kind`, in a form that is none of those this version writes
fn later(b: &[u8], kind: &[u8; 3], known: &[&[u8; 4]]) -> bool {
    b.starts_with(kind) && !known.iter().any(|k| b.starts_with(*k))
}

// the first few by name, and how many more
fn some(mut all: Vec<String>) -> String {
    all.sort();
    all.dedup();
    let more = all.len().saturating_sub(3);
    all.truncate(3);
    match more {
        0 => all.join(", "),
        n => format!("{} and {n} more", all.join(", ")),
    }
}

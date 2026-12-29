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
use commonty_storage::left::Waiting;
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

#[derive(Default)]
struct Out {
    // by a device that has left: what each is
    left: Vec<String>,
    // not given back, or not what its name says
    unread: Vec<String>,
    // boxes that did not say what they hold
    silent: usize,
    held: Held,
}

/// What was read, by name ("tips/<id>"). What is moved, and which files stay,
/// is worked out from these same bytes, so a box that stops answering in
/// between leaves nothing out
#[derive(Default)]
pub struct Held {
    records: BTreeMap<String, Vec<u8>>,
    // those no box gave back, gone on without
    pub(crate) without: BTreeSet<String>,
    packs: Vec<String>,
}

impl Held {
    /// The place `a` with what was read of it
    pub fn over<'a>(&'a self, a: Box<dyn Area + 'a>) -> Over<'a> {
        Over { held: self, a, missed: Vec::new() }
    }

    /// Every object something of the repository names, but for the records
    /// `gone` picks by directory and name
    pub fn named(&self, c: &mut dyn Storage, repo: &str, public: bool, gone: &dyn Fn(&str, &str) -> bool) -> Result<BTreeSet<String>, String> {
        let (owner, signers) = (c.owner(), c.signers());
        let tmp = c.dir().join("git-lfs-tmp");
        let mut out = BTreeSet::new();
        {
            let mut a = self.over(area(c, repo, public));
            for (run, r) in crate::ci::newest(&mut a, &owner, repo, &signers) {
                if !r.deleted && !gone("ci", &run) {
                    out.extend(r.outputs.into_iter().map(|o| o.oid));
                }
            }
            fn of<R: Record>(a: &mut Over, owner: &Key, repo: &str, signers: &Signers, gone: &dyn Fn(&str, &str) -> bool, out: &mut BTreeSet<String>) {
                for (name, r) in signed::newest::<R>(a, owner, repo, signers) {
                    if !gone(R::DIR, &name) {
                        out.extend(r.objects().into_iter().map(|(oid, _)| oid));
                    }
                }
            }
            of::<crate::releases::Release>(&mut a, &owner, repo, &signers, gone, &mut out);
            of::<crate::packages::Package>(&mut a, &owner, repo, &signers, gone, &mut out);
            of::<crate::caches::Cache>(&mut a, &owner, repo, &signers, gone, &mut out);
            let l = crate::repo::Loaded::load(&mut a, &owner, repo, &signers);
            a.whole()?;
            out.extend(crate::repo::objects_in(&mut a, &l, &tmp)?);
        }
        Ok(out)
    }
}

/// A place of the repository, its records as they were read before; one that
/// came since is read there
pub struct Over<'a> {
    held: &'a Held,
    a: Box<dyn Area + 'a>,
    missed: Vec<String>,
}

impl Over<'_> {
    /// Refuses where something that came since could not be read
    pub fn whole(&self) -> Result<(), String> {
        match self.missed.len() {
            0 => Ok(()),
            n => Err(format!("stopped before anything was cleared: {n} of this repository's records came meanwhile and cannot be read now ({})", some(self.missed.clone()))),
        }
    }

    pub fn all_packs(&mut self) -> Result<Vec<(String, Vec<u8>)>, String> {
        self.packs().into_iter().map(|p| self.a.get_pack(&p).map(|b| (p, b))).collect()
    }
}

impl Area for Over<'_> {
    fn names(&mut self, dir: &str) -> Vec<String> {
        self.names_and_silent(dir).0
    }
    fn names_and_silent(&mut self, dir: &str) -> (Vec<String>, usize) {
        let under = format!("{dir}/");
        let (names, silent) = self.a.names_and_silent(dir);
        let mut all: BTreeSet<String> = names.into_iter().filter(|n| !self.held.without.contains(&format!("{under}{n}"))).collect();
        all.extend(self.held.records.range(under.clone()..).map_while(|(n, _)| n.strip_prefix(&under)).map(str::to_string));
        (all.into_iter().collect(), silent)
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        if let Some(b) = self.held.records.get(name) {
            return Ok(b.clone());
        }
        let b = self.a.get(name);
        if b.is_err() && !self.missed.iter().any(|m| m == name) {
            self.missed.push(name.to_string());
        }
        b
    }
    // one listed before and not now is still asked for, and its absence stops
    fn packs(&mut self) -> Vec<String> {
        let mut all: BTreeSet<String> = self.a.packs().into_iter().collect();
        all.extend(self.held.packs.iter().cloned());
        all.into_iter().collect()
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> { self.a.get_pack(id) }
    fn pack_in_order(&mut self, id: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> { self.a.pack_in_order(id, each) }
    fn pack_start<'b>(&'b self, id: &str) -> Result<Box<dyn Read + 'b>, String> { self.a.pack_start(id) }
    fn pack_sizes(&mut self) -> BTreeMap<String, (u64, u64)> { self.a.pack_sizes() }
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String> { self.a.put_all(pack, records) }
    fn delete(&mut self, name: &str) -> Result<(), String> { self.a.delete(name) }
    fn done(&mut self) -> Result<(), String> { self.a.done() }
    fn lfs_objects(&mut self) -> Vec<String> { self.a.lfs_objects() }
    fn lfs_put(&mut self, oid: &str, file: &Path) -> Result<(), String> { self.a.lfs_put(oid, file) }
    fn lfs_get(&mut self, oid: &str, size: u64, dest: &Path) -> Result<u64, String> { self.a.lfs_get(oid, size, dest) }
    fn lfs_delete(&mut self, oid: &str) -> Result<(), String> { self.a.lfs_delete(oid) }
}

impl Out {
    // a directory's records, each under its hash
    fn read(&mut self, a: &mut dyn Area, dir: &str) -> Vec<(Id, Vec<u8>)> {
        let (names, silent) = a.names_and_silent(dir);
        self.silent = self.silent.max(silent);
        let names: Vec<(String, Id)> = names.into_iter().filter_map(|n| unhex32(&n).map(|id| (format!("{dir}/{n}"), id))).collect();
        let bytes = a.get_many(&names.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>());
        let mut out = Vec::new();
        for ((name, id), b) in names.into_iter().zip(bytes) {
            match b {
                Ok(b) if id_of(&b) == id => {
                    self.held.records.insert(name, b.clone());
                    out.push((id, b));
                }
                _ => {
                    self.unread.push(name[..name.len() - 52].into());
                    self.held.without.insert(name);
                }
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
                Ok((r, k)) if at.signers.counts(&k, || id) => {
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
    fn left(&self, signer: &Key, id: &Id, valid: &dyn Fn(&Signers) -> bool) -> bool {
        !self.signers.counts(signer, || *id) && (self.once)(signer) && valid(&Signers { owner: self.owner, root: None, devices: vec![*signer], left: Default::default() })
    }
}

/// Refuses, with nothing changed, while a record in the repository's place
/// does not count here. `doing`: what is refused, as "Going private".
/// `without`: whether to go on without those no box gives back, where that
/// may be chosen. Gives what was read
pub fn none(c: &mut dyn Storage, repo: &str, public: bool, doing: &str, without: Option<bool>) -> Result<Held, String> {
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
                Some(m) if at.left(&m.signer, &id, &|s| m.valid(&at.owner, repo, s)) => metas.push((id, m)),
                Some(_) => {}
            }
        }
        if newest_meta(metas).is_some_and(|(_, m)| m.seq >= current) {
            out.left.push("its settings".into());
        }
        for (id, b) in out.read(a, "tips") {
            match TipRecord::decode(&b) {
                None => out.odd("tips", &id, later(&b, b"CGT", &[b"CGT1", b"CGT2"])),
                Some(t) if at.left(&t.signer, &id, &|s| t.valid(&at.owner, repo, s)) => older.push(t),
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
                Some(r) if at.left(&r.signer, &id, &|s| r.valid(&at.owner, repo, s)) => others.push(r),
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
        let (_, silent) = a.names_and_silent("packs");
        out.silent = out.silent.max(silent);
        out.held.packs = a.packs();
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
    if (!out.unread.is_empty() || out.silent > 0) && without != Some(true) {
        let mut why = Vec::new();
        if out.silent > 0 {
            why.push(format!("{} of your boxes {} not answer and may hold what no other box has", out.silent, if out.silent == 1 { "does" } else { "do" }));
        }
        if !out.unread.is_empty() {
            why.push(format!("{} of this repository's records cannot be read now ({})", out.unread.len(), some(out.unread)));
        }
        let or = if without.is_some() { format!(", {}", crate::talk::WITHOUT) } else { String::new() };
        return Err(format!("{doing} was stopped and nothing was changed: {}. Try again when every box is back{or}.", why.join(", and ")));
    }
    Ok(out.held)
}

/// What stands against clearing the public copy of a private repository
#[derive(Default)]
pub(crate) struct Unmoved {
    /// each thing only that copy has
    pub only: Vec<String>,
    /// the boxes that said all they hold of it: the rest are left as they are
    pub heard: BTreeSet<u64>,
    /// comments the private side takes along first
    pub comments: Vec<(String, Vec<u8>)>,
}

// The newest of one name of a kind: its number, and every record that has it,
// by what it says: whether a device that left signed it, whether it says deleted
#[derive(Default)]
struct Top {
    seq: u64,
    said: BTreeMap<Vec<u8>, (bool, bool)>,
}

impl Top {
    fn take(&mut self, seq: u64, says: Vec<u8>, gone: bool, deleted: bool) {
        if seq > self.seq {
            *self = Top { seq, said: BTreeMap::new() };
        }
        if seq == self.seq {
            // one a device listed now signed too is no other's alone
            let had = self.said.entry(says).or_insert((gone, deleted));
            had.0 &= gone;
        }
    }
}

// a place's records, and those listed that nobody here can read
struct Here {
    metas: Vec<Meta>,
    tips: Vec<TipRecord>,
    named: [(&'static str, BTreeMap<String, Top>); 3],
    talk: BTreeMap<String, Vec<u8>>,
    unread: BTreeSet<String>,
}

/// What the public copy of a private repository has that the private side has
/// not: of a device that has left the account, of a later version, unreadable
/// here, or a comment. That copy is not cleared then. What was moved is there
/// under the same hash, or signed anew saying the same. Caches and pinned
/// actions are made again and hold nothing back. `without`: what the owner
/// went on without
pub(crate) fn only_in_the_clear(c: &mut dyn Storage, repo: &str, without: &BTreeSet<String>) -> Result<Unmoved, String> {
    let (owner, signers, known) = (c.owner(), c.signers(), c.signers_ever());
    let gone = |k: &Key| !signers.accepts(k) && known.as_ref().is_none_or(|s| s.accepts(k));
    let by = |k: &Key| Signers { owner, root: None, devices: vec![*k], left: Default::default() };
    let knows = |k: &Key| signers.accepts(k) || gone(k);
    let mut out = Unmoved::default();
    let base = crate::area::Public::of(c, repo).base().to_string();
    let removing = crate::repo::not_removed(c, repo);
    let mut stores = Vec::new();
    for b in c.boxes().iter().filter(|b| !removing.contains(&b.place)) {
        let Some(s) = c.store(b.place) else { continue };
        let mut one = crate::area::Public::at(vec![s.clone()], &base);
        if DIRS.iter().chain(&["packs", "lfs"]).all(|d| one.names_and_silent(d).1 == 0) {
            out.heard.insert(b.place);
            stores.push(s.clone());
        }
    }
    fn newest<R: Record>(a: &mut dyn Area, unread: &mut BTreeSet<String>, owner: &Key, repo: &str, gone: &dyn Fn(&Key) -> bool, knows: &dyn Fn(&Key) -> bool, deleted: &dyn Fn(&R) -> bool) -> BTreeMap<String, Top> {
        let mut out: BTreeMap<String, Top> = BTreeMap::new();
        for (name, b) in all(a, R::DIR, unread) {
            match signed::by_its_signer::<R>(&b, owner, repo) {
                Err(signed::Not::Read) if signed::is_signed(&b) => { unread.insert(name); }
                Ok((r, k)) if knows(&k) => out.entry(r.name()).or_default().take(r.seq(), serde_json::to_vec(&r.renamed(repo)).unwrap_or_default(), gone(&k), deleted(&r)),
                _ => {}
            }
        }
        out
    }
    let read = |a: &mut dyn Area| {
        let mut unread = BTreeSet::new();
        let (mut metas, mut tips) = (Vec::new(), Vec::new());
        for (name, b) in all(a, "meta", &mut unread) {
            match Meta::decode(&b) {
                None if later(&b, b"CGM", &[b"CGM1", b"CGM2", b"CGM3"]) => { unread.insert(name); }
                Some(m) if knows(&m.signer) && m.valid(&owner, repo, &by(&m.signer)) => metas.push(m),
                _ => {}
            }
        }
        for (name, b) in all(a, "tips", &mut unread) {
            match TipRecord::decode(&b) {
                None if later(&b, b"CGT", &[b"CGT1", b"CGT2"]) => { unread.insert(name); }
                Some(t) if knows(&t.signer) && t.valid(&owner, repo, &by(&t.signer)) => tips.push(t),
                _ => {}
            }
        }
        let mut runs: BTreeMap<String, Top> = BTreeMap::new();
        for (name, b) in all(a, "ci", &mut unread) {
            match RunRecord::decode(&b) {
                None if later(&b, b"CGR", &[b"CGR1"]) => { unread.insert(name); }
                Some(r) if knows(&r.signer) && r.valid(&owner, repo, &by(&r.signer)) => {
                    let says = RunRecord { signer: [0; 32], sig: [0; 64], ..r.clone() }.encode();
                    runs.entry(r.run.clone()).or_default().take(r.seq, says, gone(&r.signer), r.deleted);
                }
                _ => {}
            }
        }
        let named = [
            ("run", runs),
            ("release", newest::<crate::releases::Release>(a, &mut unread, &owner, repo, &gone, &knows, &|r| r.deleted)),
            ("package", newest::<crate::packages::Package>(a, &mut unread, &owner, repo, &gone, &knows, &|p| p.deleted)),
        ];
        let talk = all(a, crate::talk::DIR, &mut unread).into_iter().collect();
        Here { metas, tips, named, talk, unread }
    };
    let public = read(&mut crate::area::Public::at(stores, &base));
    let of_gone = public.metas.iter().any(|m| gone(&m.signer)) || public.tips.iter().any(|t| gone(&t.signer)) || public.named.iter().any(|(_, n)| n.values().any(|v| v.said.values().any(|s| s.0)));
    if !of_gone && public.talk.is_empty() && public.unread.is_empty() {
        return Ok(out);
    }
    let private = read(&mut crate::area::Private::new(c, repo));
    // what was moved keeps its name
    let mut own = crate::area::Private::new(c, repo);
    let mut has = |name: &str| name.split_once('/').is_some_and(|(d, n)| own.names(d).iter().any(|o| o == n));
    out.only.extend(public.unread.iter().filter(|n| !without.contains(*n) && !has(n)).map(|n| n[..n.len().min(24)].to_string()));
    if public.metas.iter().any(|m| gone(&m.signer) && m.rid.is_some() && private.metas.iter().all(|p| p.rid != m.rid)) {
        out.only.push("another repository of this name".into());
    }
    let here: BTreeSet<Id> = private.tips.iter().map(|t| id_of(&t.encode())).collect();
    let mut apart = BTreeMap::new();
    for t in public.tips.iter().filter(|t| gone(&t.signer) && !here.contains(&id_of(&t.encode()))) {
        if let Some(o) = &t.target {
            apart.insert(o.clone(), t.refname.clone());
        }
    }
    if !apart.is_empty() {
        for o in crate::repo::not_reached(c, repo, false, apart.keys().cloned().collect())? {
            out.only.push(apart[&o].clone());
        }
    }
    for ((kind, there), (_, here)) in public.named.iter().zip(&private.named) {
        out.only.extend(there.iter().filter(|(name, v)| {
            v.said.iter().any(|(says, (gone, deleted))| *gone && !*deleted && here.get(*name).is_none_or(|h| h.seq < v.seq || h.seq == v.seq && !h.said.contains_key(says)))
        }).map(|(n, _)| format!("{kind} {n}")));
    }
    // comments: one that counts goes along, one that does not yet waits
    let rid = crate::repo::locate(c, repo).0.and_then(|(_, m)| m.rid);
    for (name, b) in public.talk.into_iter().filter(|(n, _)| !private.talk.contains_key(n)) {
        let opens = |s: &Signers| rid.is_some_and(|rid| crate::talk::open(&b, &rid, &owner, &|_| s.clone()).is_ok());
        let Some((header, _, _)) = commonty_git_core::collab::split_batch(&b) else {
            if b.first().is_some_and(|v| *v > commonty_git_core::collab::VERSION) && !without.contains(&name) {
                out.only.push("comments of a later version".into());
            }
            continue;
        };
        if opens(&signers) {
            out.comments.push((name, b));
        } else if header.author.is_some_and(|a| a != owner) || known.as_ref().is_some_and(&opens) {
            out.only.push("comments".into());
        }
    }
    Ok(out)
}

// every record of a folder that is what its name says; the others' names go
// to `unread`
fn all(a: &mut dyn Area, dir: &str, unread: &mut BTreeSet<String>) -> Vec<(String, Vec<u8>)> {
    let names: Vec<(String, Id)> = a.names(dir).into_iter().filter_map(|n| unhex32(&n).map(|id| (format!("{dir}/{n}"), id))).collect();
    let got = a.get_many(&names.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>());
    let mut out = Vec::new();
    for ((name, id), b) in names.into_iter().zip(got) {
        match b {
            Ok(b) if id_of(&b) == id => out.push((name, b)),
            _ => { unread.insert(name); }
        }
    }
    out
}

/// Whether another repository of this name, made by a device that has left the
/// account, is stored beside the one that has it now
pub(crate) fn an_earlier_one(c: &mut dyn Storage, repo: &str) -> Which {
    let (owner, signers, known) = (c.owner(), c.signers(), c.signers_ever());
    let Some(known) = known else { return Which::One };
    let mut metas = Metas { gone: crate::repo::deleted_at(c, repo), ..Default::default() };
    for public in [false, true] {
        let mut unread = BTreeSet::new();
        for (_, b) in all(area(c, repo, public).as_mut(), "meta", &mut unread) {
            metas.note(&owner, repo, &b, &signers, &|k| known.accepts(k));
        }
        metas.unread |= !unread.is_empty();
    }
    metas.which()
}

/// The same of one box's own files, `names`, before they are removed with a
/// deleted repository, whose own settings may be on no box any more: what a
/// device that left made and nothing that counts is of the same is not
/// removed, nor anything while some settings cannot be read
pub(crate) fn earlier_here(c: &dyn Storage, store: &dyn commonty_storage::boxes::PieceStore, names: &[String]) -> bool {
    let (owner, signers, known) = (c.owner(), c.signers(), c.signers_ever());
    let Some(known) = known else { return false };
    let mut metas = Metas::default();
    for n in names {
        let Some((repo, "meta", id)) = in_the_clear(n) else { continue };
        match store.get(n).ok().filter(|b| id_of(b) == id) {
            Some(b) => metas.note(&owner, repo, &b, &signers, &|k| known.accepts(k)),
            None => metas.unread = true,
        }
    }
    metas.now.is_empty() && !metas.theirs.is_empty() || metas.which() != Which::One
}

/// One name's own records: of devices that left, those that count, and whether
/// some are listed that cannot be read
#[derive(Default)]
struct Metas {
    theirs: Vec<Meta>,
    now: Vec<Meta>,
    unread: bool,
    // the number of the name's last delete: what is numbered up to it is not
    // of a repository made since
    gone: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Which {
    One,
    Another,
    // what cannot be read may say either: nothing is joined or deleted
    Open,
}

impl Metas {
    // one its signer did not sign, or of another repository than the folder's,
    // says nothing
    fn note(&mut self, owner: &Key, folder: &str, b: &[u8], now: &Signers, left: &dyn Fn(&Key) -> bool) {
        match Meta::decode(b) {
            None => self.unread |= later(b, b"CGM", &[b"CGM1", b"CGM2", b"CGM3"]),
            Some(m) if m.valid(owner, folder, now) => {
                if m.seq > self.gone { self.now.push(m) }
            }
            Some(m) if left(&m.signer) && m.valid(owner, folder, &Signers { owner: *owner, root: None, devices: vec![m.signer], left: Default::default() }) => self.theirs.push(m),
            Some(_) => {}
        }
    }

    /// Those of devices that left that are of another repository than the one
    /// that has the name now. Each is looked at by itself: by its id, and one
    /// without an id by its number, those first whose device has one that is
    /// of it. In doubt it is another's
    fn others(&self) -> Vec<&Meta> {
        let mut of: Vec<&Meta> = self.now.iter().collect();
        if of.is_empty() {
            // of those that left, the one made last
            of.extend(self.theirs.iter().filter(|m| m.seq > self.gone).max_by_key(|m| (m.time, m.seq)));
        }
        let mut rest: Vec<&Meta> = self.theirs.iter().filter(|t| !of.iter().any(|m| std::ptr::eq(*m, *t))).collect();
        let by_id = |t: &Meta, of: &[&Meta]| t.rid.is_some() && of.iter().any(|m| m.rid == t.rid);
        let apart = |t: &Meta, of: &[&Meta]| t.seq <= self.gone || apart(t, of);
        while let Some(i) = rest.iter().position(|t| by_id(t, &of))
            .or_else(|| rest.iter().position(|t| of.iter().any(|m| m.signer == t.signer) && !apart(t, &of)))
            .or_else(|| rest.iter().position(|t| !apart(t, &of)))
        {
            of.push(rest.remove(i));
        }
        rest
    }

    /// Whether a repository has the name since its last delete
    fn there(&self) -> bool {
        !self.now.is_empty() || self.theirs.iter().any(|m| m.seq > self.gone)
    }

    fn which(&self) -> Which {
        if !self.others().is_empty() {
            return Which::Another;
        }
        if self.unread { Which::Open } else { Which::One }
    }

    /// The same of what one device that left made in the folder, which its own
    /// settings decide. One that has none there may have pushed to either
    fn which_of(&self, device: &Key) -> Which {
        let others = self.others();
        let mut its = self.theirs.iter().filter(|m| m.signer == *device).peekable();
        if its.peek().is_none() || others.iter().any(|m| m.signer == *device) {
            return self.which();
        }
        // known by its id, whatever else is listed
        if self.unread && !its.any(|m| m.rid.is_some() && self.now.iter().any(|n| n.rid == m.rid)) { Which::Open } else { Which::One }
    }
}

// Whether settings are no part of the row `of`: another id, or, as one
// repository's are numbered on, each later than the last, its number twice or
// out of order
fn apart(t: &Meta, of: &[&Meta]) -> bool {
    let says = |m: &Meta| Meta { signer: [0; 32], sig: [0; 64], ..m.clone() }.encode();
    (t.rid.is_some() && of.iter().any(|m| m.rid.is_some() && m.rid != t.rid))
        || of.iter().any(|n| n.seq == t.seq && says(n) != says(t) || n.seq < t.seq && n.time > t.time)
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

/// Whether a record in this folder says `device` signed it. Whether it did is
/// asked where one is read, whatever counts
fn signer_named(dir: &str, device: &Key, bytes: &[u8]) -> bool {
    let named = match dir {
        "meta" => Meta::decode(bytes).map(|m| m.signer),
        "tips" => TipRecord::decode(bytes).map(|t| t.signer),
        "ci" => RunRecord::decode(bytes).map(|r| r.signer),
        "checks" => crate::checks::signer_named(bytes),
        crate::talk::DIR => return commonty_git_core::collab::split_batch(bytes).is_some_and(|(h, _, _)| h.device == device[..4]),
        crate::secrets::DIR | crate::secrets::OF_ENVIRONMENTS => crate::secrets::signer_named(bytes),
        crate::environments::DIR => crate::environments::signer_named(bytes),
        crate::images::ENTRIES => crate::images::signer_named(bytes),
        d if [crate::releases::Release::DIR, crate::packages::Package::DIR, crate::caches::Cache::DIR, crate::actions::ActionLock::DIR].contains(&d) => signed::signer_named(bytes),
        _ => None,
    };
    named.as_ref() == Some(device)
}

/// Why a name is not given again: what is there does not count yet
pub(crate) fn waits(what: &str) -> String {
    format!("there is {what} already, made by a device that has left the account. Nothing was changed: it is looked at behind the next sync, and is back then")
}

/// Whether a repository of this name is stored that only a device that has
/// left the account vouches for. A stranger's record is none
pub(crate) fn made_by_one_that_left(c: &mut dyn Storage, repo: &str) -> bool {
    let (owner, signers, known) = (c.owner(), c.signers(), c.signers_ever());
    let Some(known) = known else { return false };
    let once = |k: &Key| known.accepts(k);
    let at = At { owner, repo, signers, once: &once };
    [false, true].into_iter().any(|public| {
        let mut a = area(c, repo, public);
        a.names("meta").into_iter().any(|n| {
            let m = a.get(&format!("meta/{n}")).ok().and_then(|b| Some((id_of(&b), Meta::decode(&b)?)));
            m.is_some_and(|(id, m)| at.left(&m.signer, &id, &|s| m.valid(&at.owner, repo, s)))
        })
    })
}

/// One record a device signed: where it is held
#[derive(Default)]
struct Found {
    // in personal storage: in the account's own list
    ours: bool,
    // the homes of the boxes that gave it back
    homes: BTreeSet<String>,
    what: String,
    // the repository's folder
    repo: String,
    // held where the repository that has the name now is
    here: bool,
}

// a box's home, and what it stores
type OnBox = (String, std::sync::Arc<dyn commonty_storage::boxes::PieceStore>);

/// Which records of a device that left count from now on, and which only the
/// person can say
pub struct Judged {
    pub waited: Waiting,
    pub stay: BTreeSet<Id>,
    /// each with what it is
    pub ask: BTreeMap<Id, String>,
    /// repositories whose name another one has now: stored, and not joined
    pub earlier: BTreeSet<String>,
    /// whether everything the boxes list was looked at
    pub whole: bool,
}

/// What the devices that left had signed of this account's repositories and
/// images, as storage and the boxes have it (storage.md, What a device that
/// left had signed). Read beside the app's work, on a copy: it changes nothing.
/// `had`: whether this device held a public record before. While a box does not
/// answer, or a record listed cannot be read, what is known already is said
/// now and the rest in a later line
pub fn judge(c: &dyn Storage, waiting: &[Waiting], had: &dyn Fn(&Id) -> bool) -> Vec<Judged> {
    let said = c.signers();
    let mut whole = true;
    let mut found: Vec<BTreeMap<Id, Found>> = waiting.iter().map(|_| BTreeMap::new()).collect();
    // each repository's own records: of devices that left, and those that count
    let mut metas: BTreeMap<String, Metas> = BTreeMap::new();
    let mut unread: BTreeSet<String> = BTreeSet::new();
    let owner = c.owner();
    // a box that has not removed a deleted repository has nothing of one made
    // since under its name
    let deleted: BTreeMap<String, BTreeSet<u64>> = crate::repo::being_removed(c).into_iter().map(|k| { let on = crate::repo::not_removed(c, &k); (k, on) }).collect();
    let fresh = |repo: &str| Metas { gone: crate::repo::deleted_at(c, repo), ..Default::default() };
    let mut note = |dir: &str, repo: &str, b: &[u8], home: Option<&BTreeSet<String>>, here: bool| {
        if dir == "meta" && here {
            metas.entry(repo.to_string()).or_insert_with(|| fresh(repo)).note(&owner, repo, b, &said, &|k| waiting.iter().any(|w| w.device == *k));
        }
        for (w, all) in waiting.iter().zip(&mut found) {
            if signer_named(dir, &w.device, b) {
                let f = all.entry(id_of(b)).or_default();
                f.what = format!("{repo}: {}", what(dir, b));
                f.repo = repo.to_string();
                f.ours |= home.is_none();
                f.here |= here;
                f.homes.extend(home.into_iter().flatten().cloned());
            }
        }
    };
    for l in c.list() {
        if l.path.starts_with(crate::images::ENTRIES) {
            match c.get(&l.name) {
                Ok(b) => note(crate::images::ENTRIES, "images", &b, None, true),
                Err(_) => whole = false,
            }
            continue;
        }
        let mut parts = l.path.strip_prefix("git/").unwrap_or_default().splitn(3, '/');
        let (Some(repo), Some(dir), Some(_)) = (parts.next(), parts.next(), parts.next()) else { continue };
        if repo != "pub" && DIRS.contains(&dir) {
            match c.get(&l.name) {
                Ok(b) => note(dir, repo, &b, None, true),
                Err(_) => {
                    whole = false;
                    if dir == "meta" { unread.insert(repo.to_string()); }
                }
            }
        }
    }
    // public: named by their hashes, and each box's own bytes looked at
    let mut at: BTreeMap<String, Vec<(u64, OnBox)>> = BTreeMap::new();
    for b in c.boxes().iter().filter(|b| !c.removed(b.place)) {
        let Some((s, names)) = c.store(b.place).and_then(|s| Some((s, [s.list("git/pub/").ok()?, s.list("git/talk/").ok()?].concat()))) else {
            whole = false;
            continue;
        };
        for n in names {
            if in_the_clear(&n).is_some() {
                at.entry(n).or_default().push((b.place, (b.home.clone(), s.clone())));
            }
        }
    }
    for (n, held) in at {
        let Some((repo, dir, id)) = in_the_clear(&n) else { continue };
        let mut homes = BTreeSet::new();
        let mut bytes = None;
        let old = |place: &u64| deleted.get(repo).is_some_and(|on| on.contains(place));
        let here = held.iter().any(|(place, _)| !old(place));
        for (home, s) in held.into_iter().filter(|(place, _)| !here || !old(place)).map(|(_, b)| b) {
            if let Some(b) = s.get(&n).ok().filter(|b| id_of(b) == id) {
                homes.insert(home);
                bytes = Some(b);
            }
        }
        match bytes {
            Some(b) => note(dir, repo, &b, Some(&homes), here),
            None => {
                whole = false;
                if dir == "meta" && here { unread.insert(repo.to_string()); }
            }
        }
    }
    for r in unread {
        metas.entry(r.clone()).or_insert_with(|| fresh(&r)).unread = true;
    }
    whole &= metas.values().all(|m| !m.unread);
    // of the deleted one, or of one before it: held only where that is still
    // to be removed, or under a name nothing has now
    let earlier = |f: &Found| !f.here || deleted.contains_key(&f.repo) && !metas.get(&f.repo).is_some_and(Metas::there);
    waiting.iter().zip(found).map(|(w, all)| {
        let mut j = Judged { waited: w.clone(), stay: BTreeSet::new(), ask: BTreeMap::new(), earlier: BTreeSet::new(), whole };
        for (id, f) in all {
            let of = match earlier(&f) {
                true => Some(Which::Another),
                false => metas.get(&f.repo).map(|m| m.which_of(&w.device)),
            }.filter(|_| !said.left.has(&w.device, &id));
            if of == Some(Which::Another) {
                j.earlier.insert(f.repo);
            } else if of == Some(Which::Open) {
                // looked at again
            } else if f.ours || said.left.has(&w.device, &id) || w.named.contains(&id) || f.homes.len() > 1 || had(&id) {
                j.stay.insert(id);
            } else {
                j.ask.insert(id, f.what);
            }
        }
        j
    }).collect()
}

/// The lines for what was judged to stay. A device with nothing left to look
/// at or to ask about is through
pub fn write_down(c: &mut commonty_storage::client::Client, judged: &[Judged]) -> Result<(), String> {
    for j in judged {
        c.keep_left(j.waited.device, &j.stay).map_err(|e| e.to_string())?;
        if j.whole && j.ask.is_empty() && j.earlier.is_empty() {
            c.left_done(&j.waited, "git").map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

// A record's file on a box: its repository, its kind and its hash. This
// account's own, or a comment or star of its members on someone else's
fn in_the_clear(name: &str) -> Option<(&str, &str, Id)> {
    let parts: Vec<&str> = name.split('/').collect();
    let (repo, dir, id) = match parts[..] {
        ["git", "pub", repo, dir, id] if DIRS.contains(&dir) => (repo, dir, id),
        ["git", "talk", _, repo, crate::talk::DIR, id] => (repo, crate::talk::DIR, id),
        _ => return None,
    };
    Some((repo, dir, unhex32(id)?))
}

fn what(dir: &str, b: &[u8]) -> String {
    let named = |k: &str| {
        let body: Option<serde_json::Value> = serde_json::from_slice::<serde_json::Value>(b).ok().and_then(|e| serde_json::from_str(e["body"].as_str()?).ok());
        body.and_then(|b| Some(b[k].as_str()?.to_string())).unwrap_or_default()
    };
    match dir {
        "meta" => "its settings".into(),
        "tips" => TipRecord::decode(b).map_or_else(String::new, |t| match t.refname.strip_prefix("refs/tags/") {
            Some(tag) => format!("tag {tag}"),
            None => format!("branch {}", t.refname.strip_prefix("refs/heads/").unwrap_or(&t.refname)),
        }),
        "ci" => RunRecord::decode(b).map_or_else(String::new, |r| format!("run {}", r.run)),
        "releases" => format!("release {}", named("tag")),
        "packages" => format!("package {} {}", named("name"), named("version")),
        "caches" => format!("cache {}", named("key")),
        crate::talk::DIR => "comments".into(),
        d => d.into(),
    }
}

const DIRS: [&str; 12] = [
    "meta", "tips", "ci", "checks", crate::talk::DIR, crate::secrets::DIR, crate::secrets::OF_ENVIRONMENTS, crate::environments::DIR,
    crate::releases::Release::DIR, crate::packages::Package::DIR, crate::caches::Cache::DIR, crate::actions::ActionLock::DIR,
];

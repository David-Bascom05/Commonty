// Where a repository's records and packs are kept. A private repository is
// files in the owner's storage, encrypted on the device like any other file
// (git/<repo>/...). A public one is published unencrypted, on purpose, to
// every box the device reaches (git/pub/<repo>/... in the owner's space),
// where boxes serve it (git.md). Git LFS objects sit beside them, named by
// the SHA-256 of their bytes (lfs/<oid>), and are checked against it on the
// way in and the way out.

use commonty_storage::boxes::PieceStore;
use crate::storage::Storage;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::Arc;

// a part of a public pack: one box request carries one (wire::MOST_FRAME)
pub const PART: usize = 16 << 20;

pub trait Area {
    // the names in a directory of the repository ("tips", "meta", "packs")
    fn names(&mut self, dir: &str) -> Vec<String>;
    // the same, and how many boxes did not say what they hold: for what is
    // cleared after it is read
    fn names_and_silent(&mut self, dir: &str) -> (Vec<String>, usize) {
        (self.names(dir), 0)
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String>;
    // several names' bytes, in their order; a public area asks its boxes
    // side by side
    fn get_many(&mut self, names: &[String]) -> Vec<Result<Vec<u8>, String>> {
        names.iter().map(|n| self.get(n)).collect()
    }
    // a pack's whole bytes
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String>;
    // several packs' whole bytes, in their order; side by side as get_many
    fn get_packs(&mut self, ids: &[String]) -> Vec<Result<Vec<u8>, String>> {
        ids.iter().map(|id| self.get_pack(id)).collect()
    }
    // a pack's whole bytes from its start, a piece at a time as they come;
    // after an error what was given is worth nothing
    fn pack_in_order(&mut self, id: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String>;
    // a pack from its start, read as far as asked: for what is
    // looked at before the whole pack is here. Its objects say themselves
    // whether they are the ones asked for; the pack is checked when whole
    fn pack_start<'b>(&'b self, id: &str) -> Result<Box<dyn Read + 'b>, String>;
    // the packs' sizes and when each was written, as far as they are known
    fn pack_sizes(&mut self) -> BTreeMap<String, (u64, u64)>;
    // the packs kept whole
    fn packs(&mut self) -> Vec<String>;
    // Written in order: packs before the records that need them. Anything
    // that fails stops the rest where it failed, so no place ever holds a
    // record whose objects it lacks.
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String>;
    fn delete(&mut self, name: &str) -> Result<(), String>;
    // finished: uploaded where it can be
    fn done(&mut self) -> Result<(), String>;
    // The Git LFS objects held, by oid. Storage's list is the device's own;
    // a public one is what boxes list, which a box can make up: never a
    // reason to skip writing an object (the box checks before serving)
    fn lfs_objects(&mut self) -> Vec<String>;
    // A file's bytes stored as the object `oid`; refused unless they hash to it
    fn lfs_put(&mut self, oid: &str, file: &Path) -> Result<(), String>;
    // The object, `size` bytes (its pointer's), written to `dest` and
    // checked against its oid; never more than `size` bytes read
    fn lfs_get(&mut self, oid: &str, size: u64, dest: &Path) -> Result<u64, String>;
    fn lfs_delete(&mut self, oid: &str) -> Result<(), String>;
}

// each item's answer, in order, at most `most` asked at once
pub(crate) fn side_by_side<I: Sync, T: Send>(items: &[I], most: usize, f: impl Fn(&I) -> T + Sync) -> Vec<T> {
    let mut out = Vec::with_capacity(items.len());
    let way = commonty_storage::boxes::carried();
    let way = &way;
    for chunk in items.chunks(most.max(1)) {
        std::thread::scope(|sc| {
            let f = &f;
            let asks: Vec<_> = chunk.iter().map(|i| sc.spawn(move || commonty_storage::boxes::carry_on(way, || f(i)))).collect();
            out.extend(asks.into_iter().map(|a| a.join().unwrap_or_else(|p| std::panic::resume_unwind(p))));
        });
    }
    out
}

pub fn sha256_hex(b: &[u8]) -> String {
    crate::record::hex(&Sha256::digest(b))
}

// a file's SHA-256 and size
pub fn sha256_file(file: &Path) -> Result<(String, u64), String> {
    let mut f = std::fs::File::open(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut n = 0u64;
    loop {
        let got = f.read(&mut buf).map_err(|e| e.to_string())?;
        if got == 0 {
            break;
        }
        h.update(&buf[..got]);
        n += got as u64;
    }
    Ok((crate::record::hex(&h.finalize()), n))
}

// a file that is the object it claims to be, and not over the limit
pub fn check_object(oid: &str, file: &Path) -> Result<u64, String> {
    if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
        return Err(format!("{oid}: not a Git LFS object id"));
    }
    let (h, n) = sha256_file(file)?;
    if h != oid {
        return Err(format!("{oid}: the file's bytes hash to {h}"));
    }
    if n > commonty_git_core::lfs::MOST_OBJECT {
        return Err(format!(
            "{oid} is {} MB: the most a large file may be is {} GB",
            n / 1_000_000,
            commonty_git_core::lfs::MOST_OBJECT / 1_000_000_000
        ));
    }
    Ok(n)
}

// reads through, hashing what passes
struct Hashing<R> {
    inner: R,
    h: Sha256,
    n: u64,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let got = self.inner.read(buf)?;
        self.h.update(&buf[..got]);
        self.n += got as u64;
        Ok(got)
    }
}

// a reader's bytes into a new file at `dest`, checked against `oid` and
// `size`: a source that gives more is cut off there
fn copy_checked(oid: &str, size: u64, src: &mut dyn Read, dest: &Path) -> Result<u64, String> {
    let mut f = std::fs::File::create(dest).map_err(|e| format!("{}: {e}", dest.display()))?;
    let mut r = Hashing { inner: src.take(size + 1), h: Sha256::new(), n: 0 };
    std::io::copy(&mut r, &mut f).map_err(|e| e.to_string())?;
    f.flush().map_err(|e| e.to_string())?;
    if r.n != size {
        return Err(format!("{oid}: {} bytes stored, not the {size} its pointer says: refused", r.n));
    }
    let h = crate::record::hex(&r.h.finalize());
    if h != oid {
        return Err(format!("{oid}: the bytes stored hash to {h}, not to its name: refused"));
    }
    Ok(r.n)
}

pub struct Private<'a> {
    pub c: &'a mut dyn Storage,
    base: String,
}

impl<'a> Private<'a> {
    pub fn new(c: &'a mut dyn Storage, repo: &str) -> Private<'a> {
        Private {
            c,
            base: format!("git/{}/", commonty_git_core::name::repo_key(repo)),
        }
    }
}

impl Private<'_> {
    // the object's bytes from a reader, kept only if they hash to its oid
    pub fn lfs_put_reader(&mut self, oid: &str, r: impl Read) -> Result<(), String> {
        let name = format!("{}lfs/{oid}", self.base);
        let mut r = Hashing { inner: r, h: Sha256::new(), n: 0 };
        self.c.put_reader(&name, &mut r).map_err(|e| e.to_string())?;
        if crate::record::hex(&r.h.finalize()) != oid {
            let _ = self.c.delete(&name);
            return Err(format!("{oid}: the bytes changed on their way to storage"));
        }
        Ok(())
    }
}

impl Area for Private<'_> {
    fn names(&mut self, dir: &str) -> Vec<String> {
        let under = format!("{}{dir}/", self.base);
        self.c
            .list()
            .into_iter()
            .filter(|l| !l.conflict)
            .filter_map(|l| l.path.strip_prefix(&under).map(str::to_string))
            .filter(|n| !n.contains('/'))
            .collect()
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.c
            .get(&format!("{}{name}", self.base))
            .map_err(|e| e.to_string())
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> {
        self.get(&format!("packs/{id}.pack"))
    }
    fn get_many(&mut self, names: &[String]) -> Vec<Result<Vec<u8>, String>> {
        self.c.get_many(&names.iter().map(|n| format!("{}{n}", self.base)).collect::<Vec<_>>())
    }
    fn get_packs(&mut self, ids: &[String]) -> Vec<Result<Vec<u8>, String>> {
        self.get_many(&ids.iter().map(|id| format!("packs/{id}.pack")).collect::<Vec<_>>())
    }
    fn pack_in_order(&mut self, id: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> {
        self.c.get_in_order(&format!("{}packs/{id}.pack", self.base), each)
    }
    fn pack_start<'b>(&'b self, id: &str) -> Result<Box<dyn Read + 'b>, String> {
        self.c.reader(&format!("{}packs/{id}.pack", self.base))
    }
    fn pack_sizes(&mut self) -> BTreeMap<String, (u64, u64)> {
        let under = format!("{}packs/", self.base);
        self.c.list().into_iter().filter(|l| !l.conflict)
            .filter_map(|l| Some((l.path.strip_prefix(&under)?.strip_suffix(".pack")?.to_string(), (l.size, l.time)))).collect()
    }
    fn packs(&mut self) -> Vec<String> {
        self.names("packs")
            .into_iter()
            .filter_map(|n| n.strip_suffix(".pack").map(str::to_string))
            .collect()
    }
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        if let Some((id, bytes)) = pack {
            check_pack(bytes, id)?;
            self.c
                .put(&format!("{}packs/{id}.pack", self.base), bytes)
                .map_err(|e| e.to_string())?;
        }
        for (name, bytes) in records {
            self.c
                .put(&format!("{}{name}", self.base), bytes)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        self.c
            .delete(&format!("{}{name}", self.base))
            .map_err(|e| e.to_string())
    }
    fn done(&mut self) -> Result<(), String> {
        // saved on the device already; uploaded now if a box answers, else
        // at the next sync
        self.c.sync().map(|_| ()).map_err(|e| e.to_string())
    }
    fn lfs_objects(&mut self) -> Vec<String> {
        self.names("lfs")
            .into_iter()
            .filter(|n| commonty_git_core::lfs::oid_ok(n.as_bytes()))
            .collect()
    }
    fn lfs_put(&mut self, oid: &str, file: &Path) -> Result<(), String> {
        check_object(oid, file)?;
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        self.lfs_put_reader(oid, f)
    }
    fn lfs_get(&mut self, oid: &str, size: u64, dest: &Path) -> Result<u64, String> {
        if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
            return Err(format!("{oid}: not a Git LFS object id"));
        }
        let mut r = self
            .c
            .reader(&format!("{}lfs/{oid}", self.base))
            .map_err(|e| e.to_string())?;
        copy_checked(oid, size, &mut r, dest)
    }
    fn lfs_delete(&mut self, oid: &str) -> Result<(), String> {
        self.delete(&format!("lfs/{oid}"))
    }
}

pub const NO_BOX: &str = "no box that serves public repositories took it: try again when one answers";

// Which of the stores (by their boxes' names) the controller places public
// Git on, `known` every box this device knows, reached now or not. Names it
// gives that match no box this device knows say nothing; none matching, the
// controller's answer is not used
pub fn placed_of(names: &[String], known: &[String], placed: Option<&[String]>) -> Option<Vec<bool>> {
    let placed = placed?;
    if !known.iter().any(|k| placed.contains(k)) {
        return None;
    }
    Some(names.iter().map(|n| placed.contains(n)).collect())
}

pub struct Public {
    pub stores: Vec<Arc<dyn PieceStore>>,
    base: String,
    // stores a write did not reach
    pub missed: usize,
    // the owner's boxes this device has no way to now
    unreached: usize,
    // each store's box's name: a write must reach a box the controller
    // places public Git on now, so the site serves it; the others catch up
    // through repair (repo::repair_public)
    pub names: Vec<String>,
    // every box this device knows, reached now or not
    pub known: Vec<String>,
    // whose space it is, for where the controller places public Git
    pub owner: Option<[u8; 32]>,
}

fn hash_hex(b: &[u8]) -> String {
    crate::record::hex(blake3::hash(b).as_bytes())
}

// A name that says what its bytes hash to: records ("tips/<id>",
// "meta/<id>"), pack parts ("packs/<pack>.<parts>.<i>.<part hash>") and
// Git LFS object parts ("lfs/<oid>.<parts>.<i>.<part hash>"). Bytes a box
// changed are found, and the next box is asked.
pub fn checks_out(name: &str, bytes: &[u8]) -> bool {
    let leaf = name.rsplit('/').next().unwrap_or("");
    let want = if name.starts_with("packs/") || name.starts_with("lfs/") {
        match part_name(leaf) {
            Some(p) => p.hash,
            None => return false,
        }
    } else {
        leaf.to_string()
    };
    want.len() == 64 && hash_hex(bytes) == want
}

impl Public {
    pub fn new(stores: Vec<Arc<dyn PieceStore>>, repo: &str) -> Public {
        Public {
            stores,
            base: format!("git/pub/{}/", commonty_git_core::name::repo_key(repo)),
            missed: 0, unreached: 0,
            names: Vec::new(),
            known: Vec::new(),
            owner: None,
        }
    }

    // files under another base in the device's own space: a member's batches
    // for someone else's public repository (talk.rs)
    pub fn at(stores: Vec<Arc<dyn PieceStore>>, base: &str) -> Public {
        Public { stores, base: base.to_string(), missed: 0, unreached: 0, names: Vec::new(), known: Vec::new(), owner: None }
    }

    // "git/pub/<repo>/", where its files are in an owner's space
    pub fn base(&self) -> &str {
        &self.base
    }

    pub fn of(c: &dyn Storage, repo: &str) -> Public {
        // a box still holding a deleted repository of this name is left out
        let removing = crate::repo::not_removed(c, repo);
        let (stores, names): (Vec<_>, Vec<_>) = c.boxes()
            .iter()
            .filter(|b| !removing.contains(&b.place))
            .filter_map(|b| c.store(b.place).cloned().map(|s| (s, b.name.clone())))
            .unzip();
        let mut p = Public::new(stores, repo);
        p.names = names;
        p.unreached = c.boxes().iter().filter(|b| !removing.contains(&b.place) && c.store(b.place).is_none()).count();
        p.known = c.boxes().iter().map(|b| b.name.clone()).collect();
        p.owner = Some(c.owner());
        p
    }

    // a write reached a box that serves the site, or, when the controller
    // cannot say which do, any box
    fn took(&self, ok: &[bool]) -> bool {
        let placed = if self.names.len() == self.stores.len() { placed_of(&self.names, &self.known, self.owner.and_then(|o| crate::order::placed(&o)).as_deref()) } else { None };
        match &placed {
            Some(placed) => ok.iter().zip(placed).any(|(o, p)| *o && *p),
            None => ok.iter().any(|o| *o),
        }
    }

    // every box's names in `dir`, the boxes asked side by side
    fn listed_all(&self, dir: &str) -> Vec<Vec<String>> {
        side_by_side(&self.stores, 16, |s| self.listed(s.as_ref(), dir))
    }

    // the first box's bytes that hash to the name; a box that withholds or
    // changes them costs a lookup at the next
    fn get_any(&self, name: &str) -> Result<Vec<u8>, String> {
        let full = format!("{}{name}", self.base);
        let mut last = "no box holds it".to_string();
        for s in &self.stores {
            match s.get(&full) {
                Ok(b) if checks_out(name, &b) => return Ok(b),
                Ok(_) => last = format!("{name}: a box answered with other bytes"),
                Err(e) => last = e.to_string(),
            }
        }
        Err(last)
    }

    // a pack whole from the sets of parts boxes list, each set's parts
    // asked side by side
    fn pack_of(&self, id: &str, sets: &BTreeMap<(String, u32), BTreeMap<u32, BTreeSet<String>>>) -> Result<Vec<u8>, String> {
        'sets: for ((p, total), have) in sets {
            if p != id {
                continue;
            }
            let have: Vec<_> = have.iter().collect();
            let got = side_by_side(&have, 4, |(i, hashes)| hashes.iter().find_map(|h| self.get_any(&format!("packs/{id}.{total}.{i}.{h}")).ok()));
            let mut out = Vec::new();
            for b in got {
                match b {
                    Some(b) => out.extend(b),
                    None => continue 'sets,
                }
            }
            // the pack's name is its hash: the whole is checked too
            if hash_hex(&out) == id {
                return Ok(out);
            }
        }
        Err(format!("no box holds pack {id} whole"))
    }

    fn listed(&self, s: &dyn PieceStore, dir: &str) -> Vec<String> {
        self.said(s, dir).unwrap_or_default()
    }

    // none from a box that does not answer
    fn said(&self, s: &dyn PieceStore, dir: &str) -> Option<Vec<String>> {
        let under = format!("{}{dir}/", self.base);
        let all = s.list(&under).ok()?;
        Some(all.into_iter().filter_map(|n| n.strip_prefix(&under).map(str::to_string)).filter(|n| !n.contains('/')).collect())
    }

    // every pack's (or, in "lfs", object's) parts as boxes list them: by
    // (id, number of parts), each part's possible hashes; a box may list a
    // set of its own making, so every complete set is a candidate and the
    // whole's hash decides
    pub fn parts(&self, dir: &str) -> BTreeMap<(String, u32), BTreeMap<u32, BTreeSet<String>>> {
        let mut out: BTreeMap<(String, u32), BTreeMap<u32, BTreeSet<String>>> = BTreeMap::new();
        for listed in self.listed_all(dir) {
            for n in listed {
                if let Some(p) = part_name(&n) {
                    out.entry((p.id, p.total))
                        .or_default()
                        .entry(p.index)
                        .or_default()
                        .insert(p.hash);
                }
            }
        }
        out.retain(|(_, total), have| have.len() as u32 == *total);
        out
    }
}

impl Public {
    // A pack's set of `total` parts, read with bounds: every part but the
    // last exactly PART bytes and the last at most PART, each read no more
    // than one byte past that and checked against the hash its name carries,
    // never more than `most` bytes in all; the whole against the pack's
    // name. A box that sends more than it listed is passed over.
    pub fn get_pack_set(&self, id: &str, total: u32, most: u64) -> Result<Vec<u8>, String> {
        let have = self.parts("packs").remove(&(id.to_string(), total)).ok_or_else(|| format!("no box lists pack {id} whole"))?;
        let mut out: Vec<u8> = Vec::new();
        for i in 0..total {
            let last = i + 1 == total;
            let hashes = have.get(&i).ok_or_else(|| format!("pack {id}: part {i} not listed"))?;
            let mut got = None;
            'found: for h in hashes.iter().take(MOST_LISTED) {
                let name = format!("{}packs/{id}.{total}.{i}.{h}", self.base);
                for s in &self.stores {
                    let Ok(b) = s.get_range(&name, 0, PART as u64 + 1) else { continue };
                    if b.is_empty() || b.len() > PART || (!last && b.len() != PART) || hash_hex(&b) != *h {
                        continue;
                    }
                    got = Some(b);
                    break 'found;
                }
            }
            let b = got.ok_or_else(|| format!("no box gives part {i} of pack {id}"))?;
            if out.len() as u64 + b.len() as u64 > most {
                return Err(format!("pack {id} is larger than {most} bytes"));
            }
            out.extend(b);
        }
        if hash_hex(&out) != id {
            return Err(format!("pack {id}: its parts are not the pack"));
        }
        Ok(out)
    }

    // what the boxes list of one object's set of `total` parts, whole
    fn parts_any(&self, dir: &str, oid: &str, total: u64) -> Option<BTreeMap<u32, BTreeSet<String>>> {
        self.parts(dir)
            .into_iter()
            .find(|((p, t), _)| p == oid && *t as u64 == total)
            .map(|(_, have)| have)
    }

    // An object's bytes from a reader, `size` long, in parts of PART, each
    // sent to every box before the next is read; refused, and what was sent
    // taken back, unless they hash to its oid. Nothing is skipped for what
    // a box lists: the bytes every box took are the bytes checked here.
    pub fn lfs_put_reader(&mut self, oid: &str, size: u64, r: impl Read) -> Result<(), String> {
        self.lfs_put_while(oid, size, r, &mut || true)
    }

    // As lfs_put_reader, asking `still` before the first part and every
    // CHECK_EVERY parts after whether to go on writing in the clear; when
    // it says no, the parts written so far are taken back
    pub fn lfs_put_while(
        &mut self,
        oid: &str,
        size: u64,
        mut r: impl Read,
        still: &mut dyn FnMut() -> bool,
    ) -> Result<(), String> {
        let total = parts_for(size);
        let mut h = Sha256::new();
        let mut n = 0u64;
        let mut ok = vec![true; self.stores.len()];
        let mut buf = vec![0u8; PART];
        for i in 0..total {
            if i % CHECK_EVERY == 0 && !still() {
                self.lfs_delete(oid)?;
                return Err("the repository went private while this ran: nothing more was written in the clear".into());
            }
            let mut filled = 0;
            while filled < PART {
                let got = r.read(&mut buf[filled..]).map_err(|e| e.to_string())?;
                if got == 0 {
                    break;
                }
                filled += got;
            }
            let chunk = &buf[..filled];
            h.update(chunk);
            n += filled as u64;
            let full = format!("{}lfs/{oid}.{total}.{i}.{}", self.base, hash_hex(chunk));
            for (s, ok) in self.stores.iter().zip(ok.iter_mut()) {
                // sent whatever a box lists: a box that claims a part it
                // lacks, or holds other bytes under its name, is written over
                if *ok && s.put(&full, chunk).is_err() {
                    *ok = false;
                }
            }
        }
        // nothing left over: the reader was `size` long
        let more = r.read(&mut buf[..1]).map_err(|e| e.to_string())?;
        // nothing is taken back: what was written matches its own name, and
        // a part of the same name a box held before may be the object's
        if crate::record::hex(&h.finalize()) != oid || parts_for(n) != total || more != 0 {
            return Err(format!("{oid}: the bytes changed on their way to the boxes"));
        }
        self.missed = ok.iter().filter(|o| !**o).count();
        if !self.took(&ok) {
            return Err(NO_BOX.into());
        }
        Ok(())
    }

    // Whether the object is on the boxes whole: read back, every byte, and
    // checked against its name
    pub fn lfs_whole(&self, oid: &str, size: u64) -> Result<(), String> {
        self.lfs_try(oid, size, |r| {
            let mut r = Hashing { inner: r, h: Sha256::new(), n: 0 };
            std::io::copy(&mut r, &mut std::io::sink()).map_err(|e| e.to_string())?;
            if r.n == size && crate::record::hex(&r.h.finalize()) == oid { Ok(()) } else { Err(format!("{oid}: the boxes hold other bytes")) }
        })
    }

    // whether a box lists a whole set of the object's parts, as many as its
    // size needs (what it lists, not read: a box checks before it serves)
    pub fn lfs_on_a_box(&self, oid: &str, size: u64) -> bool {
        let total = crate::area::parts_for(size);
        self.stores.iter().any(|s| {
                let one = Public { base: self.base.clone(), ..Public::new(vec![s.clone()], "") };
                one.parts("lfs").keys().any(|(p, t)| p == oid && *t as u64 == total)
            })
    }

    // The object's parts as the boxes list them, one way of putting them
    // together at a time, handed to `f` until it takes one (the whole's hash
    // is `f`'s to check). Each box's listing on its own first, so one box's
    // made-up parts crowd out no other's, those that list one hash per part
    // before the rest; then every box's together. A part is read at exactly
    // its length (PART, the last the rest of `size`), checked against the
    // hash its name carries; only sets of as many parts as `size` needs.
    pub fn lfs_try<T>(
        &self,
        oid: &str,
        size: u64,
        mut f: impl FnMut(PartsReader) -> Result<T, String>,
    ) -> Result<T, String> {
        let total = parts_for(size);
        let list = |stores: &[Arc<dyn PieceStore>]| {
            let one = Public { base: self.base.clone(), ..Public::new(stores.to_vec(), "") };
            one.parts_any("lfs", oid, total)
        };
        let plain = |h: &BTreeMap<u32, BTreeSet<String>>| h.values().all(|x| x.len() == 1);
        let mut groups: Vec<Vec<Arc<dyn PieceStore>>> = self.stores.iter().map(|s| vec![s.clone()]).collect();
        let mut listed: Vec<Option<BTreeMap<u32, BTreeSet<String>>>> = groups.iter().map(|g| list(g)).collect();
        // every box's together, for parts spread over them: only boxes that
        // list one hash a part, so a box listing many cannot spoil the rest
        let clean: Vec<Arc<dyn PieceStore>> = self
            .stores
            .iter()
            .zip(&listed)
            .filter(|(_, l)| l.as_ref().is_none_or(plain))
            .map(|(s, _)| s.clone())
            .collect();
        if clean.len() > 1 {
            listed.push(list(&clean));
            groups.push(clean);
        }
        let mut order: Vec<usize> = (0..groups.len()).filter(|&g| listed[g].as_ref().is_some_and(plain)).collect();
        order.extend((0..groups.len()).filter(|&g| listed[g].as_ref().is_some_and(|h| !plain(h))));
        let mut checked: BTreeMap<String, bool> = BTreeMap::new();
        let mut last = format!("no box holds {oid} whole");
        for g in order {
            let (Some(have), stores) = (&listed[g], &groups[g]) else { continue };
            let prefix = format!("{}lfs/{oid}.{total}.", self.base);
            let mut ok = |i: u32, h: &str| {
                let name = format!("{prefix}{i}.{h}");
                if let Some(r) = checked.get(&name) {
                    return *r;
                }
                let len = part_len(size, i as u64);
                let r = stores
                    .iter()
                    .any(|s| get_part(s.as_ref(), &name, len).is_some_and(|b| hash_hex(&b) == h));
                // only a part found good is remembered: another box of a
                // later group may hold the part one box spoiled
                if r {
                    checked.insert(name, true);
                }
                r
            };
            let cs = match combos(have, &mut ok) {
                Ok(cs) => cs,
                Err(e) => {
                    eprintln!("commonty: {oid}: {e}");
                    continue;
                }
            };
            for parts in cs {
                let r = PartsReader {
                    stores: stores.clone(),
                    prefix: prefix.clone(),
                    parts,
                    size,
                    next: 0,
                    cur: Vec::new(),
                    pos: 0,
                };
                match f(r) {
                    Ok(t) => return Ok(t),
                    Err(e) => last = e,
                }
            }
        }
        Err(last)
    }
}

// The choices of an object's parts to try, one hash per part. Where a part
// has more than one listed hash, each is read first and kept only if its
// bytes hash to the BLAKE3 its name carries (`ok`); the choices are made
// from what is left, and the whole's hash decides which is the object.
// The work is bounded, and past a bound the set is refused, loudly, never
// cut short: at most MOST_LISTED hashes listed for one part, MOST_CHECKS
// parts read to check them, MOST_COMBOS choices.
pub const MOST_COMBOS: usize = 4;
pub const MOST_LISTED: usize = 32;
pub const MOST_CHECKS: usize = 64;

pub fn combos(
    have: &BTreeMap<u32, BTreeSet<String>>,
    ok: &mut dyn FnMut(u32, &str) -> bool,
) -> Result<Vec<Vec<String>>, String> {
    if have.values().any(|h| h.len() > MOST_LISTED) {
        return Err(format!("more than {MOST_LISTED} hashes listed for one part: parts made up, refused"));
    }
    let mut checks = 0;
    let mut out: Vec<Vec<String>> = vec![vec![]];
    for (i, hashes) in have {
        let good: Vec<&String> = if hashes.len() == 1 {
            // one choice: checked as it is read
            hashes.iter().collect()
        } else {
            checks += hashes.len();
            if checks > MOST_CHECKS {
                return Err(format!("more than {MOST_CHECKS} parts to check: parts made up, refused"));
            }
            hashes.iter().filter(|h| ok(*i, h)).collect()
        };
        if good.is_empty() {
            return Ok(vec![]);
        }
        if out.len().saturating_mul(good.len()) > MOST_COMBOS {
            return Err(format!(
                "more than {MOST_COMBOS} ways to put the parts together: parts made up, refused"
            ));
        }
        out = out
            .iter()
            .flat_map(|p| {
                good.iter().map(move |h| {
                    let mut p = p.clone();
                    p.push((*h).clone());
                    p
                })
            })
            .collect();
    }
    Ok(out)
}

// the length of part `i` of an object of `size` bytes
pub fn part_len(size: u64, i: u64) -> u64 {
    let total = parts_for(size);
    if i + 1 < total {
        PART as u64
    } else {
        size - (total - 1) * PART as u64
    }
}

// a part's bytes from one box, exactly `len` of them: an answer of any
// other length is not the part, and no more than one byte past it is read
pub fn get_part(s: &dyn PieceStore, name: &str, len: u64) -> Option<Vec<u8>> {
    let b = s.get_range(name, 0, len + 1).ok()?;
    (b.len() as u64 == len).then_some(b)
}

// parts written in the clear between looks at whether the repository is
// still public (16 parts, 256 MB)
pub const CHECK_EVERY: u64 = 16;

// how many parts an object of `size` bytes is kept in
pub fn parts_for(size: u64) -> u64 {
    size.div_ceil(PART as u64).max(1)
}

pub struct PartsReader {
    stores: Vec<Arc<dyn PieceStore>>,
    prefix: String,
    // each part's hash, in order
    parts: Vec<String>,
    size: u64,
    next: usize,
    cur: Vec<u8>,
    pos: usize,
}

impl Read for PartsReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.pos == self.cur.len() {
            if self.next == self.parts.len() {
                return Ok(0);
            }
            let i = self.next;
            let h = &self.parts[i];
            let name = format!("{}{i}.{h}", self.prefix);
            let found = self
                .stores
                .iter()
                .find_map(|s| get_part(s.as_ref(), &name, part_len(self.size, i as u64)).filter(|b| hash_hex(b) == *h));
            self.cur = found.ok_or_else(|| std::io::Error::other(format!("no box holds part {i} at its length and as its name says: refused")))?;
            self.pos = 0;
            self.next += 1;
        }
        let n = buf.len().min(self.cur.len() - self.pos);
        buf[..n].copy_from_slice(&self.cur[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

pub struct PartName {
    pub id: String,
    pub total: u32,
    pub index: u32,
    pub hash: String,
}

// "<pack>.<parts>.<i>.<part hash>"
pub fn part_name(n: &str) -> Option<PartName> {
    let mut p = n.split('.');
    let id = p.next()?;
    let total: u32 = p.next()?.parse().ok()?;
    let index: u32 = p.next()?.parse().ok()?;
    let hash = p.next()?;
    let hexy = |s: &str| s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
    if p.next().is_some() || !hexy(id) || !hexy(hash) || index >= total || total == 0 {
        return None;
    }
    Some(PartName {
        id: id.to_string(),
        total,
        index,
        hash: hash.to_string(),
    })
}

// A public pack's parts read one after another by ranges, from the first box
// that gives each: not checked against the parts' names (Area::pack_start)
struct Parts<'a> {
    stores: &'a [Arc<dyn PieceStore>],
    names: Vec<Vec<String>>,
    part: usize,
    at: u64,
}

impl Read for Parts<'_> {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        while let Some(names) = self.names.get(self.part).filter(|_| !out.is_empty()) {
            let want = (out.len() as u64).min(PART as u64 - self.at);
            let mut last = None;
            let got = names.iter().flat_map(|n| self.stores.iter().map(move |s| (s, n))).find_map(|(s, n)| s.get_range(n, self.at, want).map_err(|e| last = Some(e)).ok());
            let got = match (got, last) {
                (Some(b), _) => b,
                // its end, where a store says so with an error
                (None, _) if self.at > 0 && self.part + 1 == self.names.len() => vec![],
                (None, e) => return Err(e.unwrap_or_else(|| std::io::Error::other("no box holds it"))),
            };
            if got.len() as u64 > want {
                return Err(std::io::Error::other("a box gave more than was asked"));
            }
            self.at += got.len() as u64;
            if self.at == PART as u64 || got.is_empty() {
                self.part += 1;
                self.at = 0;
            }
            if !got.is_empty() {
                out[..got.len()].copy_from_slice(&got);
                return Ok(got.len());
            }
        }
        Ok(0)
    }
}

impl Area for Public {
    fn names(&mut self, dir: &str) -> Vec<String> {
        self.names_and_silent(dir).0
    }
    fn names_and_silent(&mut self, dir: &str) -> (Vec<String>, usize) {
        let said = side_by_side(&self.stores, 16, |s| self.said(s.as_ref(), dir));
        let silent = self.unreached + said.iter().filter(|s| s.is_none()).count();
        let all: BTreeSet<String> = said.into_iter().flatten().flatten().collect();
        (all.into_iter().collect(), silent)
    }
    fn get(&mut self, name: &str) -> Result<Vec<u8>, String> {
        self.get_any(name)
    }
    fn get_many(&mut self, names: &[String]) -> Vec<Result<Vec<u8>, String>> {
        let me = &*self;
        side_by_side(names, 16, |n| me.get_any(n))
    }
    fn get_pack(&mut self, id: &str) -> Result<Vec<u8>, String> {
        self.pack_of(id, &self.parts("packs"))
    }
    // the boxes' lists read once for them all, the packs asked side by side
    fn get_packs(&mut self, ids: &[String]) -> Vec<Result<Vec<u8>, String>> {
        let sets = self.parts("packs");
        let me = &*self;
        side_by_side(ids, 4, |id| me.pack_of(id, &sets))
    }
    // only while the boxes list one set of its parts: which of two is the
    // pack is known once each is whole (`pack_of`)
    fn pack_in_order(&mut self, id: &str, each: &mut dyn FnMut(Vec<u8>)) -> Result<(), String> {
        let sets: Vec<_> = self.parts("packs").into_iter().filter(|((p, _), _)| p == id).collect();
        let [((_, total), parts)] = &sets[..] else { return Err(format!("pack {id} is not listed once")) };
        let (parts, mut hash): (Vec<_>, _) = (parts.iter().collect(), blake3::Hasher::new());
        for four in parts.chunks(4) {
            for got in side_by_side(four, 4, |(i, hashes)| hashes.iter().find_map(|h| self.get_any(&format!("packs/{id}.{total}.{i}.{h}")).ok())) {
                let got = got.ok_or_else(|| format!("no box holds pack {id} whole"))?;
                hash.update(&got);
                each(got);
            }
        }
        if hash.finalize().to_hex().as_str() == id { Ok(()) } else { Err(format!("pack {id} is not what its name says")) }
    }
    fn pack_start<'b>(&'b self, id: &str) -> Result<Box<dyn Read + 'b>, String> {
        let sets = self.parts("packs");
        let ((_, total), parts) = sets.into_iter().find(|((p, _), _)| p == id).ok_or_else(|| format!("no box holds pack {id} whole"))?;
        let names = parts.into_iter().map(|(i, hashes)| hashes.into_iter().map(|h| format!("{}packs/{id}.{total}.{i}.{h}", self.base)).collect()).collect();
        Ok(Box::new(Parts { stores: &self.stores, names, part: 0, at: 0 }))
    }
    // a part's size is not listed: each is taken for a full one
    fn pack_sizes(&mut self) -> BTreeMap<String, (u64, u64)> {
        self.parts("packs").into_keys().map(|(id, total)| (id, (u64::from(total) * PART as u64, 0))).collect()
    }
    fn packs(&mut self) -> Vec<String> {
        self.parts("packs")
            .into_keys()
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn put_all(&mut self, pack: Option<(&str, &[u8])>, records: &[(String, Vec<u8>)]) -> Result<(), String> {
        let mut parts = Vec::new();
        if let Some((id, bytes)) = pack {
            check_pack(bytes, id)?;
            let total = bytes.len().div_ceil(PART).max(1) as u32;
            for (i, chunk) in bytes.chunks(PART).enumerate() {
                parts.push((format!("packs/{id}.{total}.{i}.{}", hash_hex(chunk)), chunk.to_vec()));
            }
        }
        let mut took = Vec::new();
        self.missed = 0;
        for s in &self.stores {
            let mut ok = true;
            for (name, bytes) in parts.iter().chain(records) {
                let full = format!("{}{name}", self.base);
                // a part the box already holds is not sent again
                if name.starts_with("packs/") && s.exists(&full).unwrap_or(false) {
                    continue;
                }
                if s.put(&full, bytes).is_err() {
                    ok = false;
                    break;
                }
            }
            if !ok {
                self.missed += 1;
            }
            took.push(ok);
        }
        if !self.took(&took) {
            return Err(NO_BOX.into());
        }
        Ok(())
    }
    fn delete(&mut self, name: &str) -> Result<(), String> {
        let full = format!("{}{name}", self.base);
        for s in &self.stores {
            let _ = s.delete(&full);
        }
        Ok(())
    }
    fn done(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn lfs_objects(&mut self) -> Vec<String> {
        self.parts("lfs")
            .into_keys()
            .map(|(id, _)| id)
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    fn lfs_put(&mut self, oid: &str, file: &Path) -> Result<(), String> {
        let size = check_object(oid, file)?;
        let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
        self.lfs_put_reader(oid, size, f)
    }
    fn lfs_get(&mut self, oid: &str, size: u64, dest: &Path) -> Result<u64, String> {
        if !commonty_git_core::lfs::oid_ok(oid.as_bytes()) {
            return Err(format!("{oid}: not a Git LFS object id"));
        }
        self.lfs_try(oid, size, |mut r| copy_checked(oid, size, &mut r, dest))
    }
    fn lfs_delete(&mut self, oid: &str) -> Result<(), String> {
        for s in &self.stores {
            for n in self.listed(s.as_ref(), "lfs") {
                if part_name(&n).is_some_and(|p| p.id == oid) {
                    let _ = s.delete(&format!("{}lfs/{n}", self.base));
                }
            }
        }
        Ok(())
    }
}

// a pack is stored only under its own hash
pub fn check_pack(bytes: &[u8], id: &str) -> Result<(), String> {
    if hash_hex(bytes) != id {
        return Err("the pack changed on its way to storage".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_storage::boxes::MemStore;

    fn two() -> (Arc<MemStore>, Arc<MemStore>, Public) {
        let (bad, good) = (Arc::new(MemStore::new(1 << 30)), Arc::new(MemStore::new(1 << 30)));
        let p = Public::new(vec![bad.clone() as Arc<dyn PieceStore>, good.clone()], "demo");
        (bad, good, p)
    }

    #[test]
    fn a_box_that_changes_or_withholds_is_passed_over() {
        let (bad, _good, mut p) = two();
        let pack: Vec<u8> = (0..(PART + 1000)).map(|i| (i * 31 % 251) as u8).collect();
        let id = hash_hex(&pack);
        let rec = b"a record".to_vec();
        let rid = hash_hex(&rec);
        p.put_all(Some((&id, &pack[..])), &[(format!("tips/{rid}"), rec.clone())]).unwrap();
        // the first box changes the record and one part, and makes up a set of parts
        let base = "git/pub/demo/";
        bad.put(&format!("{base}tips/{rid}"), b"another record").unwrap();
        let names = bad.list(&format!("{base}packs/")).unwrap();
        bad.put(&names[0], b"garbage").unwrap();
        let fake = vec![9u8; 10];
        bad.put(&format!("{base}packs/{id}.1.0.{}", hash_hex(&fake)), &fake).unwrap();
        assert_eq!(p.get(&format!("tips/{rid}")).unwrap(), rec);
        assert_eq!(p.packs(), vec![id.clone()]);
        assert_eq!(p.get_pack(&id).unwrap(), pack);
        // it withholds instead
        bad.wipe();
        assert_eq!(p.get(&format!("tips/{rid}")).unwrap(), rec);
        assert_eq!(p.get_pack(&id).unwrap(), pack);
        // bytes that are not the pack named are not sent
        assert!(p.put_all(Some((&id, &b"not that pack"[..])), &[]).is_err());
    }
}

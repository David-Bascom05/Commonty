// One repository of the owner's, on this device: where it lives (storage, or
// published on the boxes), its records checked and folded, and a push.

use crate::area::{Area, Private, Public};
use crate::gitcli::Git;
use crate::record::{hex, id_of, newest_meta, unhex32, Key, Meta, TipRecord};
use commonty_git_core::name::{is_branch, ref_ok, repo_ok};
use commonty_git_core::tips::{self, Id, Mark, Tip};
use commonty_git_core::visibility::{self, Head, Newest, Refused};
use crate::storage::Storage;
use commonty_storage::boxes::PieceStore;
use commonty_storage::kept;
use commonty_storage::keys::Signers;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;

// a file larger than this is refused at push (git.md, Decided)
pub const MOST_FILE: u64 = 100 * 1000 * 1000;

pub fn now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

// "commonty://owner/repo", "commonty::owner/repo" (git passes "owner/repo")
pub fn parse_url(url: &str) -> Result<(String, String), String> {
    let rest = url
        .strip_prefix("commonty://")
        .or_else(|| url.strip_prefix("commonty::"))
        .unwrap_or(url);
    let rest = rest.trim_end_matches('/');
    let rest = match rest.len().checked_sub(4) {
        Some(n) if rest.is_char_boundary(n) && rest[n..].eq_ignore_ascii_case(".git") => &rest[..n],
        _ => rest,
    };
    let (owner, repo) = rest
        .split_once('/')
        .ok_or_else(|| format!("{url}: an address is commonty://<owner>/<repo>"))?;
    if !crate::record::username_shape(owner) || !repo_ok(repo.as_bytes()) {
        return Err(format!(
            "{url}: an address is commonty://<owner>/<repo>, the repository 1 to 100 of A-Z a-z 0-9 . _ -"
        ));
    }
    Ok((owner.to_string(), repo.to_string()))
}

// a record's name, its id, and its bytes or why there are none
type Bytes = Result<Vec<u8>, String>;
type Got = (String, Id, Bytes);

// everything checked out of an area
#[derive(Default, Clone)]
pub struct Loaded {
    pub meta: Option<(Id, Meta)>,
    pub refs: BTreeMap<String, Vec<(Id, TipRecord)>>,
    // records that did not check out (another owner's, unsigned, revoked)
    pub refused: Vec<String>,
}

impl Loaded {
    pub fn load(area: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers) -> Loaded {
        Loaded::load_seen(area, owner, repo, signers, None)
    }

    // As load; a record kept in `seen` (with_kept's folder) from before is
    // read there, not asked of a box again (its name is its hash), and the
    // rest are asked side by side
    pub fn load_seen(area: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers, seen: Option<&Path>) -> Loaded {
        Loaded::load_some(area, owner, repo, signers, seen, true)
    }

    // the repository records only (where it lives, locate), or with its tips
    fn load_some(area: &mut dyn Area, owner: &Key, repo: &str, signers: &Signers, seen: Option<&Path>, tips: bool) -> Loaded {
        let mut l = Loaded::default();
        let got = |area: &mut dyn Area, sub: &str| -> Vec<Got> {
            let names: Vec<(String, Id)> = area.names(sub).into_iter().filter_map(|n| unhex32(&n).map(|id| (n, id))).collect();
            let mut out: Vec<(String, Id, Option<Bytes>)> = names
                .into_iter()
                .map(|(n, id)| {
                    let here = seen.and_then(|d| std::fs::read(d.join("records").join(sub).join(&n)).ok()).filter(|b| id_of(b) == id);
                    (n, id, here.map(Ok))
                })
                .collect();
            let ask: Vec<String> = out.iter().filter(|(_, _, b)| b.is_none()).map(|(n, _, _)| format!("{sub}/{n}")).collect();
            let mut asked = area.get_many(&ask).into_iter();
            for (_, _, b) in out.iter_mut().filter(|(_, _, b)| b.is_none()) {
                *b = asked.next();
            }
            out.into_iter().map(|(n, id, b)| (n, id, b.unwrap_or_else(|| Err("not read".into())))).collect()
        };
        let mut metas = Vec::new();
        for (n, id, b) in got(area, "meta") {
            match b {
                Ok(b) if id_of(&b) == id => match Meta::decode(&b) {
                    Some(m) if m.valid(owner, repo, signers) => metas.push((id, m)),
                    Some(m) => l.refused.push(format!("meta/{n}: not valid here (signer {})", &hex(&m.signer)[..8])),
                    None => l.refused.push(format!("meta/{n}: not a repository record")),
                },
                Ok(_) => l.refused.push(format!("meta/{n}: bytes that are not its name")),
                Err(e) => l.refused.push(format!("meta/{n}: {e}")),
            }
        }
        l.meta = newest_meta(metas);
        if !tips {
            return l;
        }
        for (n, id, b) in got(area, "tips") {
            match b {
                Ok(b) if id_of(&b) == id => match TipRecord::decode(&b) {
                    Some(r) if r.valid(owner, repo, signers) => {
                        l.refs.entry(r.refname.clone()).or_default().push((id, r))
                    }
                    Some(r) => l.refused.push(format!("tips/{n}: not valid here (signer {})", &hex(&r.signer)[..8])),
                    None => l.refused.push(format!("tips/{n}: not a tip record")),
                },
                Ok(_) => l.refused.push(format!("tips/{n}: bytes that are not its name")),
                Err(e) => l.refused.push(format!("tips/{n}: {e}")),
            }
        }
        l
    }

    // Every record that ever checked out here is kept in `dir` (the
    // repository's own folder for this remote): offline, the device still
    // knows the tips it saw, and a box that lost a record cannot take this
    // device back. Kept records are checked again, against the account now.
    pub fn with_kept(mut self, dir: &Path, owner: &Key, repo: &str, signers: &Signers) -> Loaded {
        let tips = dir.join("records").join("tips");
        let metas = dir.join("records").join("meta");
        let _ = std::fs::create_dir_all(&tips);
        let _ = std::fs::create_dir_all(&metas);
        let have: std::collections::BTreeSet<Id> = self.refs.values().flatten().map(|(id, _)| *id).collect();
        for e in std::fs::read_dir(&tips).into_iter().flatten().flatten() {
            let Some(id) = unhex32(&e.file_name().to_string_lossy()) else { continue };
            if have.contains(&id) {
                continue;
            }
            let Ok(b) = std::fs::read(e.path()) else { continue };
            if id_of(&b) != id {
                continue;
            }
            if let Some(r) = TipRecord::decode(&b).filter(|r| r.valid(owner, repo, signers)) {
                self.refs.entry(r.refname.clone()).or_default().push((id, r));
            }
        }
        let mut metas_all: Vec<(Id, Meta)> = self.meta.take().into_iter().collect();
        for e in std::fs::read_dir(&metas).into_iter().flatten().flatten() {
            let Some(id) = unhex32(&e.file_name().to_string_lossy()) else { continue };
            let Ok(b) = std::fs::read(e.path()) else { continue };
            if id_of(&b) != id {
                continue;
            }
            if let Some(m) = Meta::decode(&b).filter(|m| m.valid(owner, repo, signers)) {
                metas_all.push((id, m));
            }
        }
        self.meta = newest_meta(metas_all);
        self.keep(dir);
        self
    }

    // what checked out, kept for next time
    pub fn keep(&self, dir: &Path) {
        let base = dir.join("records");
        let put = |sub: &str, id: &Id, bytes: &[u8]| {
            let d = base.join(sub);
            let name = hex(id);
            if !d.join(&name).exists() {
                let _ = std::fs::create_dir_all(&d);
                let _ = commonty_storage::boxes::atomic_write(&d, &name, bytes, None);
            }
        };
        for (id, t) in self.refs.values().flatten() {
            put("tips", id, &t.encode());
        }
        if let Some((id, m)) = &self.meta {
            put("meta", id, &m.encode());
        }
    }

    fn tips(&self, r: &str) -> Vec<Tip> {
        self.refs
            .get(r)
            .map(|v| v.iter().map(|(id, t)| t.tip(*id)).collect())
            .unwrap_or_default()
    }

    // the ref's tip record, a deleted ref's included
    pub fn head(&self, r: &str) -> Option<&(Id, TipRecord)> {
        let v = self.refs.get(r)?;
        tips::winner(&self.tips(r)).map(|i| &v[i])
    }

    pub fn target(&self, r: &str) -> Option<String> {
        self.head(r).and_then(|(_, t)| t.target.clone())
    }

    pub fn conflicts(&self, r: &str) -> Vec<&(Id, TipRecord)> {
        let Some(v) = self.refs.get(r) else { return vec![] };
        tips::conflicts(&self.tips(r)).into_iter().map(|i| &v[i]).collect()
    }

    pub fn next_seq(&self, r: &str) -> u64 {
        tips::next_seq(&self.tips(r)).unwrap_or(u64::MAX)
    }

    // the name a conflicting record is shown under, beside its ref
    pub fn conflict_name(r: &str, id: &Id) -> String {
        format!("{r}-conflict-{}", &hex(id)[..8])
    }

    // what git sees: every live ref, and each conflict beside its ref
    pub fn listing(&self) -> Vec<(String, String)> {
        let mut out = Vec::new();
        for r in self.refs.keys() {
            if let Some(t) = self.target(r) {
                out.push((r.clone(), t));
            }
            for (id, c) in self.conflicts(r) {
                if let Some(t) = &c.target {
                    out.push((Loaded::conflict_name(r, id), t.clone()));
                }
            }
        }
        out
    }

    // a conflict's shown name back to its ref and record
    pub fn conflict_of(&self, name: &str) -> Option<(String, Id)> {
        let (base, short) = name.rsplit_once("-conflict-")?;
        self.conflicts(base)
            .into_iter()
            .find(|(id, _)| hex(id).starts_with(short) && short.len() == 8)
            .map(|(id, _)| (base.to_string(), *id))
    }

    pub fn default_branch(&self) -> Option<String> {
        let want = self.meta.as_ref().map(|(_, m)| format!("refs/heads/{}", m.default_branch));
        want.filter(|w| self.target(w).is_some()).or_else(|| {
            ["refs/heads/main", "refs/heads/master"]
                .iter()
                .map(|s| s.to_string())
                .find(|w| self.target(w).is_some())
                .or_else(|| self.refs.keys().find(|r| is_branch(r.as_bytes()) && self.target(r).is_some()).cloned())
        })
    }

    // each ref's tip as a mark, to remember what was seen
    pub fn marks(&self) -> BTreeMap<String, Mark> {
        self.refs
            .keys()
            .filter_map(|r| self.head(r).map(|(id, t)| (r.clone(), Mark { seq: t.seq, id: *id })))
            .collect()
    }

    // the refs whose tip is behind a mark seen before, or gone
    pub fn behind(&self, seen: &BTreeMap<String, Mark>) -> Vec<String> {
        let now = self.marks();
        seen.iter()
            .filter(|(r, m)| now.get(*r).is_none_or(|n| !tips::not_behind(m, n)))
            .map(|(r, _)| r.clone())
            .collect()
    }
}

// what a device saw of each ref, kept in a file: "<seq> <id> <ref>" a line.
// Kept twice; damaged in both it is an error, never nothing seen
pub fn read_marks(file: &Path) -> Result<BTreeMap<String, Mark>, String> {
    let line = |l: &str| {
        let mut p = l.splitn(3, ' ');
        let seq = p.next()?.parse().ok()?;
        let id = unhex32(p.next()?)?;
        Some((p.next()?.to_string(), Mark { seq, id }))
    };
    let marks = kept::read_twice(file, |b| std::str::from_utf8(b).ok()?.lines().map(line).collect::<Option<BTreeMap<_, _>>>());
    marks.map(Option::unwrap_or_default).map_err(|e| kept_error("what this device saw of the repository", file, &e))
}

// said with the file's name: whoever uses git here can move it away
pub(crate) fn kept_error(what: &str, file: &Path, e: &std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::InvalidData {
        let f = file.display();
        return format!("{what} is damaged, so an old answer could not be told from a new one. To begin again from what your boxes say now, move {f} and {f}.twin away.");
    }
    format!("{what} cannot be read now: {e}")
}

pub fn write_marks(file: &Path, marks: &BTreeMap<String, Mark>) -> Result<(), String> {
    let text: String = marks.iter().map(|(r, m)| format!("{} {} {r}\n", m.seq, hex(&m.id))).collect();
    kept::write_twice(file, text.as_bytes()).map_err(|e| e.to_string())
}

// The newest repository record of the two places, and which it names.
// The repository's newest record, and whether what it holds is at the
// public place
pub fn locate(c: &mut dyn Storage, repo: &str) -> (Option<(Id, Meta)>, bool) {
    locate_seen(c, repo, None)
}

// As locate, records kept in `seen` read there (Loaded::load_seen)
pub fn locate_seen(c: &mut dyn Storage, repo: &str, seen: Option<&Path>) -> (Option<(Id, Meta)>, bool) {
    let owner = c.owner();
    let signers = c.signers();
    let private = Loaded::load_some(&mut Private::new(c, repo), &owner, repo, &signers, seen, false).meta;
    let public = Loaded::load_some(&mut Public::of(c, repo), &owner, repo, &signers, seen, false).meta;
    // a record from before the repository was deleted, on a box that has
    // not removed it yet, is not the repository
    let gone = deleted_at(c, repo);
    let own = private.as_ref().map(|(id, _)| *id);
    let newest = newest_meta(private.into_iter().chain(public).collect()).filter(|(_, m)| m.seq > gone);
    // going private, its record is on the boxes first and in storage last:
    // until it is there, what it holds is still at the public place
    let public = newest.as_ref().is_some_and(|(id, m)| m.public || own != Some(*id));
    (newest, public)
}

pub fn area<'a>(c: &'a mut dyn Storage, repo: &str, public: bool) -> Box<dyn Area + 'a> {
    if public {
        Box::new(Public::of(c, repo))
    } else {
        Box::new(Private::new(c, repo))
    }
}

// Writing in the clear happens only on a view of the repository known to be
// current. Every record of a repository is ordered by the users Worker
// before it is written anywhere (`Fresh::record`), and a device writes in the
// clear only when the record the Worker says is current, read with a fresh
// nonce, says public and is the newest record the device holds: a device
// that missed the repository going private writes nothing in the clear, and
// one box away stops nothing (git.md, Public and private). A repository with
// no ordered record yet (made before records were ordered) is written in the
// clear only on a whole view, every box this device knows answering, as
// before; that first write orders its record.
pub struct Fresh {
    pub synced: bool,
    // the newest repository record's number this device has seen
    pub seen_meta: u64,
    order: Option<std::sync::Arc<dyn crate::order::Order>>,
    // what the Worker answered in this run, by repository
    views: std::sync::Mutex<BTreeMap<[u8; 32], View>>,
}

// the Worker's current record of a repository, and whether every repository
// of the account is ordered
type View = (Option<Head>, bool);

pub const EVERY_BOX: &str = "a public repository with no ordered record is pushed only with every box answering: try again when they do";

/// Whether a change was refused for what this device had not heard yet: a
/// sync, and the change made again, may do it
pub fn wants_newer(e: &str) -> bool {
    [Refused::Unordered, Refused::NotCurrent].into_iter().any(|r| refused(r) == e)
}

pub const NOT_ALL_PRIVATE: &str = "not all of the repository is private yet, so nothing was written: open it in the app, or make it private again, and it goes on";

fn refused(r: Refused) -> String {
    match r {
        Refused::Private => "the repository is private now: nothing was published".into(),
        Refused::NotCurrent | Refused::Behind => "this device has not seen the repository's newest record: sync and try again; nothing was published".into(),
        Refused::Older => "the boxes answered with an older record of this repository than this device has seen: nothing was published".into(),
        Refused::Unordered => EVERY_BOX.into(),
    }
}

impl Fresh {
    // sync, and say how it went
    pub fn sync(c: &mut dyn Storage, seen_meta: u64) -> Fresh {
        let synced = match c.sync() {
            Ok(_) => reached_all(c),
            Err(e) => {
                eprintln!("commonty: not synced ({e}); using what this device has");
                false
            }
        };
        Fresh::with(synced, seen_meta, crate::order::get(&c.owner()))
    }

    pub fn with(synced: bool, seen_meta: u64, order: Option<std::sync::Arc<dyn crate::order::Order>>) -> Fresh {
        Fresh { synced, seen_meta, order, views: Default::default() }
    }

    // every box this device knows answered the sync
    pub fn whole(&self, c: &dyn Storage) -> bool {
        self.synced && reached_all(c)
    }

    // the Worker's current record of the repository, asked once a run
    fn view(&self, o: &dyn crate::order::Order, repo: &[u8; 32]) -> Result<(Option<Head>, bool), String> {
        if let Some(v) = self.views.lock().unwrap_or_else(|e| e.into_inner()).get(repo) {
            return Ok(*v);
        }
        let v = crate::order::asked(repo).unwrap_or_else(|| o.current(repo)).map_err(|e| format!("the users service did not say which record is current ({e}): nothing was written"))?;
        self.views.lock().unwrap_or_else(|e| e.into_inner()).insert(*repo, v);
        Ok(v)
    }

    fn ordered(&self, o: &dyn crate::order::Order, repo: &[u8; 32], m: &Meta, migrated: bool) -> Result<Head, String> {
        let h = o
            .order(repo, m.seq, &id_of(&m.encode()), m.public)
            .map_err(|e| format!("the users service did not order the repository's record ({e}): nothing was written"))?;
        // what another change asked before is older now
        crate::order::asked(repo);
        self.views.lock().unwrap_or_else(|e| e.into_inner()).insert(*repo, (Some(h), migrated));
        Ok(h)
    }

    // Writing in the clear, `m` the newest record this device holds
    pub fn may_publish(&self, c: &dyn Storage, m: Option<&Meta>) -> Result<(), String> {
        // going private: what it holds is still at the public place
        if m.is_some_and(|m| !m.public) {
            return Err(NOT_ALL_PRIVATE.into());
        }
        let Some(o) = self.order.clone() else {
            let seq = m.map_or(0, |m| m.seq);
            if !self.whole(c) {
                return Err(EVERY_BOX.into());
            }
            if seq < self.seen_meta {
                return Err(refused(Refused::Older));
            }
            return Ok(());
        };
        let m = m.ok_or("no such repository")?;
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        let (head, migrated) = self.view(o.as_ref(), &repo)?;
        let newest = Newest { seq: m.seq, id: id_of(&m.encode()), public: m.public };
        visibility::may_publish(head.as_ref(), Some(&newest), self.seen_meta, self.whole(c)).map_err(refused)?;
        // a repository made before ordering: its record ordered now, from
        // the whole view this write had
        if head.is_none() {
            self.ordered(o.as_ref(), &repo, m, migrated)?;
        }
        Ok(())
    }

    // No repository of this name found: an error when the users service has
    // ordered one and a box that may hold it did not answer. With every box
    // heard it is what a making that failed half way left, made again
    fn none_unseen(&self, c: &dyn Storage, repo: &str) -> Result<(), String> {
        let Some(o) = self.order.clone() else { return Ok(()) };
        let (head, _) = self.view(o.as_ref(), &crate::order::repo_hash(&c.owner(), repo))?;
        if head.is_none_or(|h| h.seq <= deleted_at(c, repo)) || all_answer(c) {
            return Ok(());
        }
        Err(format!("{repo} is there already, on a box that does not answer now"))
    }

    // the newest record number of the repository this device has seen
    pub fn seen(&self) -> u64 {
        self.seen_meta
    }

    // Whether the users service ordered `m` as the repository's current
    // record in this run: its answer to the order, not this device's belief
    pub fn ordered_newest(&self, m: &Meta) -> bool {
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        let id = id_of(&m.encode());
        self.views
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&repo)
            .is_some_and(|(h, _)| h.is_some_and(|h| h.seq == m.seq && h.meta == id && h.public == m.public))
    }

    // Whether a record newer than `m` is current: the users service says
    // so, or, for a repository it does not order, every box answered and
    // this device holds a newer one (`held`)
    fn superseded(&self, c: &dyn Storage, m: &Meta, held: u64) -> bool {
        match self.order.clone() {
            Some(o) => self.view(o.as_ref(), &crate::order::repo_hash(&m.owner, &m.repo)).is_ok_and(|(h, _)| h.is_some_and(|h| h.seq > m.seq)),
            None => self.whole(c) && held > m.seq,
        }
    }

    // Purging the public copy, `m` the private record it is purged for: only
    // while that record is the current one, so a device with an old view
    // never purges a copy the repository made public again since
    pub fn may_purge(&self, c: &dyn Storage, m: &Meta) -> Result<(), String> {
        if m.public {
            return Err("the repository is public: nothing is purged".into());
        }
        let Some(o) = self.order.clone() else {
            if !self.whole(c) {
                return Err(EVERY_BOX.into());
            }
            if m.seq < self.seen_meta {
                return Err(refused(Refused::Older));
            }
            return Ok(());
        };
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        match self.view(o.as_ref(), &repo)? {
            (Some(h), _) if !h.public && h.seq == m.seq => Ok(()),
            (Some(_), _) => Err("the repository's current record is not the private one this device holds: nothing is purged".into()),
            (None, _) if self.whole(c) && m.seq >= self.seen_meta => Ok(()),
            (None, _) => Err(EVERY_BOX.into()),
        }
    }

    // A new record of a repository, `m` unsigned and numbered one past the
    // record it follows: numbered past the ordered one too, signed, and
    // ordered before it is written anywhere. Going private is ordered before
    // anything moves, so every device that asks after sees it.
    pub fn record(&self, c: &dyn Storage, mut m: Meta) -> Result<Meta, String> {
        let signer = c.device_key();
        m.seq = m.seq.max(self.seen_meta + 1);
        let Some(o) = self.order.clone() else {
            if m.public && !self.whole(c) {
                return Err(EVERY_BOX.into());
            }
            return Ok(m.sign(signer.as_ref()));
        };
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        let (head, migrated) = self.view(o.as_ref(), &repo)?;
        if let Some(h) = head {
            m.seq = m.seq.max(h.seq + 1);
        }
        let m = m.sign(signer.as_ref());
        if head.is_none() && !visibility::order_first(migrated, self.whole(c)) {
            // as before ordering: a record saying private stays unordered
            if m.public {
                return Err(EVERY_BOX.into());
            }
            return Ok(m);
        }
        self.ordered(o.as_ref(), &repo, &m, migrated)?;
        Ok(m)
    }

    // Still public, asked again with a fresh nonce (a long upload asks
    // every few hundred MB): the ordered record says public, or there is
    // none and the boxes say so
    pub fn still_public(&self, m: &Meta) -> bool {
        let Some(o) = self.order.clone() else { return true };
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        match o.current(&repo) {
            Ok((Some(h), _)) => h.public && h.meta == id_of(&m.encode()),
            Ok((None, _)) => true,
            Err(_) => false,
        }
    }
}

// a view just synced, every box of the account attached and answering
pub fn reached_all(c: &dyn Storage) -> bool {
    c.current() && c.boxes().iter().any(|b| !c.removed(b.place)) && all_answer(c)
}

fn all_answer(c: &dyn Storage) -> bool {
    c.boxes()
        .iter()
        .filter(|b| !c.removed(b.place))
        .all(|b| c.store(b.place).is_some_and(|s| s.free().is_ok()))
}

// Repair: a box that was away when a public repository was written catches
// up when this device next looks (git.md, Writing in the clear). Only what
// this device's checked view of the repository references is carried, never
// whatever a box lists: the newest repository record, the tip records that
// check out (signed for this repository by a device of the owner), and the
// packs whose every object the signed tips reach in the device's own copy
// (`bare`), each pack read whole, checked against its name and cut into
// parts here. A file some box made up, or a pack a force-push left behind,
// is not carried. Only while this device may write the repository in the
// clear, and at most REPAIR_BYTES a pass (a pack's size is known from its
// parts before it is read; one larger than a pass is not carried); the rest
// the next time. Boxes never talk to each
// other: the device carries it. The owner's issues, comments and rules are
// carried; large files, releases and the like not yet. How many files were written
pub const REPAIR_BYTES: u64 = 256 << 20;

pub fn repair_public(c: &mut dyn Storage, repo: &str, fresh: &Fresh, bare: &Path) -> Result<usize, String> {
    let (meta, public) = locate(c, repo);
    let Some((meta_id, m)) = meta.filter(|_| public) else { return Ok(0) };
    let owner = c.owner();
    let signers = c.signers();
    let mut p = Public::of(c, repo);
    let base = p.base().to_string();
    // what each box that answers holds of it
    let held: Vec<Option<BTreeSet<String>>> = p
        .stores
        .iter()
        .map(|s| s.list(&base).ok().map(|v| v.into_iter().filter_map(|n| n.strip_prefix(&base).map(str::to_string)).collect()))
        .collect();
    let lacking = |name: &str| held.iter().any(|h| h.as_ref().is_some_and(|h| !h.contains(name)));
    // the records, as checked
    let l = Loaded::load(&mut p, &owner, repo, &signers);
    let mut records: Vec<(String, Vec<u8>)> = vec![(format!("meta/{}", hex(&meta_id)), m.encode())];
    // before the tips that name rules among them
    if let Some(rid) = m.rid {
        for n in p.names(crate::talk::DIR).into_iter().map(|n| format!("{}/{n}", crate::talk::DIR)).filter(|n| lacking(n)) {
            if let Some(b) = p.get(&n).ok().filter(|b| own_batch(b, &rid, &owner, &signers)) {
                records.push((n, b));
            }
        }
        records.extend(former_names(&mut p));
    }
    for (id, t) in l.refs.values().flatten() {
        records.push((format!("tips/{}", hex(id)), t.encode()));
    }
    records.retain(|(n, _)| lacking(n));
    let packs: Vec<(String, u32)> = p
        .parts("packs")
        .into_keys()
        .filter(|(id, total)| (0..*total).any(|i| held.iter().any(|h| h.as_ref().is_some_and(|h| !h.iter().any(|n| n.starts_with(&format!("packs/{id}.{total}.{i}.")))))))
        .collect();
    if records.is_empty() && packs.is_empty() {
        return Ok(0);
    }
    fresh.may_publish(c, Some(&m))?;
    let reachable = reachable(bare, &l)?;
    let stores = p.stores.clone();
    let mut written = 0;
    let mut put = |name: &str, bytes: &[u8]| {
        for (s, h) in stores.iter().zip(&held) {
            if h.as_ref().is_some_and(|h| !h.contains(name)) && s.put(&format!("{base}{name}"), bytes).is_ok() {
                written += 1;
            }
        }
    };
    for (name, bytes) in &records {
        put(name, bytes);
    }
    let mut spent = 0u64;
    for (id, total) in packs {
        // what a box lists is not read past the budget: a pack larger than
        // a whole pass is not carried (a box can list a set of any size)
        let most = total as u64 * crate::area::PART as u64;
        if most > REPAIR_BYTES {
            continue;
        }
        if spent + most > REPAIR_BYTES {
            break;
        }
        let Ok(bytes) = p.get_pack_set(&id, total, most.min(REPAIR_BYTES - spent)) else { continue };
        spent += bytes.len() as u64;
        if !pack_reached(c, &bytes, &reachable)? {
            continue;
        }
        for (i, chunk) in bytes.chunks(crate::area::PART).enumerate() {
            put(&format!("packs/{id}.{total}.{i}.{}", hex(blake3::hash(chunk).as_bytes())), chunk);
        }
    }
    Ok(written)
}

// every object the signed tips reach, in the device's own copy
fn reachable(bare: &Path, l: &Loaded) -> Result<BTreeSet<String>, String> {
    let git = Git::at(bare);
    let tips: Vec<String> = l.refs.values().flatten().filter_map(|(_, t)| t.target.clone()).filter(|t| git.has(t)).collect();
    if tips.is_empty() {
        return Ok(BTreeSet::new());
    }
    let o = git.cmd().arg("rev-list").arg("--objects").args(&tips).output().map_err(|e| e.to_string())?;
    if !o.status.success() {
        return Err(String::from_utf8_lossy(&o.stderr).into_owned());
    }
    Ok(String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.split(' ').next()).map(str::to_string).collect())
}

// whether every object of a pack is one the signed tips reach
fn pack_reached(c: &dyn Storage, bytes: &[u8], reachable: &BTreeSet<String>) -> Result<bool, String> {
    let dir = c.dir().join("git-repair-tmp").join(format!("pack-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let r = (|| {
        let git = Git::at(&dir);
        let o = git.cmd().args(["init", "-q", "--bare"]).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).into_owned());
        }
        if git.index_pack(bytes).is_err() {
            return Ok(false);
        }
        let o = git
            .cmd()
            .args(["cat-file", "--batch-all-objects", "--batch-check=%(objectname)"])
            .output()
            .map_err(|e| e.to_string())?;
        let ids: Vec<String> = String::from_utf8_lossy(&o.stdout).lines().map(str::to_string).collect();
        Ok(o.status.success() && !ids.is_empty() && ids.iter().all(|i| reachable.contains(i)))
    })();
    let _ = std::fs::remove_dir_all(&dir);
    r
}

// Every repository of the account ordered, once, from a whole view: each
// one's newest record ordered where the users service has none, then the
// account said to be ordered, so a new repository's first record is
// ordered from any view after (commonty_git_core::visibility::order_first)
pub fn migrate(c: &mut dyn Storage, fresh: &Fresh) -> Result<(), String> {
    if !fresh.whole(c) {
        return Err(EVERY_BOX.into());
    }
    let Some(o) = crate::order::get(&c.owner()) else { return Ok(()) };
    for m in list(c) {
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        if o.current(&repo)?.0.is_none() {
            o.order(&repo, m.seq, &id_of(&m.encode()), m.public)?;
        }
    }
    o.migrated()
}

pub struct Update {
    pub src: Option<String>,
    pub dst: String,
    pub force: bool,
}

// per ref: its name and Ok, or why not
pub type Answers = Vec<(String, Result<(), String>)>;

// One push: each ref checked against the records as they are now, one pack
// of what the records do not reach yet, then a record per ref. Answers per
// ref, git's way: Ok, or why not.
#[allow(clippy::too_many_arguments)]
pub fn push(
    c: &mut dyn Storage,
    git: &Git,
    repo: &str,
    username: &str,
    updates: &[Update],
    listed: &BTreeMap<String, String>,
    fresh: &Fresh,
    kept: &Path,
    allow: &dyn Fn(&str, Option<u64>) -> bool,
) -> (Answers, Loaded) {
    push_with(c, git, repo, username, updates, listed, fresh, kept, allow, None)
}

// What merging a pull request pushes: its number, the method, other
// members' records of the repository as the site served them (their
// reviews), and the number counter's key (without it no pull request's
// opening counts), so the move is judged with the pull request's facts
pub type Merging<'a> = (u64, commonty_git_core::collab::Method, &'a [(Vec<u8>, Signers)], Option<&'a crate::record::Key>);

#[allow(clippy::too_many_arguments)]
pub fn push_with(
    c: &mut dyn Storage,
    git: &Git,
    repo: &str,
    username: &str,
    updates: &[Update],
    listed: &BTreeMap<String, String>,
    fresh: &Fresh,
    kept: &Path,
    allow: &dyn Fn(&str, Option<u64>) -> bool,
    merging: Option<Merging>,
) -> (Answers, Loaded) {
    let owner = c.owner();
    let signers = c.signers();
    let signer = c.device_key();
    let (meta, public) = locate(c, repo);
    let mut l = Loaded::load(area(c, repo, public).as_mut(), &owner, repo, &signers).with_kept(kept, &owner, repo, &signers);
    let meta = meta.or_else(|| l.meta.clone());
    // public as this device last knew it, if the boxes cannot say now
    let public = public || l.meta.as_ref().is_some_and(|(_, m)| m.public);
    if public {
        if let Err(e) = fresh.may_publish(c, meta.as_ref().map(|(_, m)| m)) {
            return (updates.iter().map(|u| (u.dst.clone(), Err(e.clone()))).collect(), l);
        }
    }
    let mut answers = Vec::new();
    let mut records: Vec<(String, TipRecord)> = Vec::new();
    let mut want = Vec::new();
    let time = now();
    for u in updates {
        let r = check(git, &l, u, &owner, repo, time).and_then(|rec| match &rec {
            // a force-push goes only as the person allowed it, for the
            // commits it replaces now; a ref deleted only as allowed
            Some(t) if t.force => {
                let n = replaced(git, &l, u)?;
                if allow(&u.dst, Some(n)) {
                    Ok(rec)
                } else {
                    Err("a force-push that was not allowed".into())
                }
            }
            Some(_) if u.src.is_none() => {
                if allow(&u.dst, None) {
                    Ok(rec)
                } else {
                    Err("a delete that was not allowed".into())
                }
            }
            _ => Ok(rec),
        });
        match r {
            Ok(Some(rec)) => {
                if let Some(t) = &rec.target {
                    want.push(t.clone());
                }
                answers.push((u.dst.clone(), Ok(())));
                records.push((u.dst.clone(), rec));
            }
            Ok(None) => answers.push((u.dst.clone(), Ok(()))),
            Err(e) => answers.push((u.dst.clone(), Err(e))),
        }
    }
    // a ref changed since git listed it is refused, as git does
    for (dst, a) in answers.iter_mut() {
        let u = updates.iter().find(|u| &u.dst == dst);
        let now = l.target(dst);
        let then = listed.get(dst.as_str()).cloned();
        if a.is_ok() && !u.is_some_and(|u| u.force) && now != then && l.conflict_of(dst).is_none() {
            *a = Err("fetch first".into());
            records.retain(|(d, _)| d != dst);
        }
    }
    // branch protection: each move judged by the repository's rulesets (only
    // its owner writes them, so their own records hold them all), refused as
    // git shows a protected branch, and what was passed over said in the tip
    if let Some(rid) = meta.as_ref().and_then(|(_, m)| m.rid) {
        let served: &[(Vec<u8>, Signers)] = merging.map(|m| m.2).unwrap_or(&[]);
        let (recs, unread) = crate::talk::load_told(area(c, repo, public).as_mut(), &owner, &rid, &signers, served, merging.and_then(|m| m.3));
        let gone = aside(c);
        let unread: Vec<String> = unread.into_iter().filter(|id| !gone.contains(id)).collect();
        // any of them may be a rule
        if !unread.is_empty() {
            let e = format!("nothing was pushed: the repository's rules cannot all be read now ({}). Try again when all your boxes answer, or leave them out in the repository's settings in the app.", crate::talk::few(&unread));
            return (updates.iter().map(|u| (u.dst.clone(), Err(e.clone()))).collect(), l);
        }
        let acc = crate::talk::access(&owner, public);
        let fold = commonty_git_core::collab::fold(&acc, &recs);
        let rules = crate::protect::rules_of(&acc, &recs, &fold);
        if !rules.current.is_empty() || merging.is_some() {
            let default_branch = meta.as_ref().map(|(_, m)| m.default_branch.clone()).unwrap_or_else(|| "main".into());
            let sets = rules.by(&rules.named()).unwrap_or_default();
            let username = meta.as_ref().map(|(_, m)| m.username.clone()).unwrap_or_default();
            let held = crate::checks::Held::from_area(area(c, repo, public).as_mut(), &signers, format!("{username}/{repo}"));
            for (dst, a) in answers.iter_mut() {
                let Some((_, rec)) = records.iter_mut().find(|(d, _)| d == dst) else { continue };
                if a.is_err() {
                    continue;
                }
                let old = l.target(dst);
                let pull = match merging {
                    Some((n, method, _, _)) => match crate::protect::pull_of(&l, git, &rules, &fold, &acc, n, &owner, old.as_deref(), rec.target.as_deref(), &default_branch, &held) {
                        Some(mut p) => {
                            p.method = method;
                            Some(p)
                        }
                        None => {
                            *a = Err(format!("#{n} is not an open pull request with a revision"));
                            continue;
                        }
                    },
                    None => None,
                };
                let judged = crate::protect::judge(git, &sets, dst, &default_branch, old.as_deref(), rec.target.as_deref(), rec.force, owner, commonty_git_core::collab::Rung::Owner, pull, &|_| None);
                match judged {
                    Ok(j) => {
                        if !rules.current.is_empty() || merging.is_some() {
                            rec.protection = crate::protect::protection(&rules, merging.map(|m| m.0).unwrap_or(0), j.bypassed)
                        }
                    }
                    // git's helper answers one line a ref
                    Err(e) => *a = Err(e.split('\n').map(str::trim).collect::<Vec<_>>().join("; ")),
                }
            }
            records.retain(|(d, _)| answers.iter().any(|(x, a)| x == d && a.is_ok()));
        }
    }
    let have: Vec<String> = l
        .refs
        .values()
        .flatten()
        .filter_map(|(_, t)| t.target.clone())
        .filter(|t| git.has(t))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    // no file over the limit, named; every Git LFS object a new pointer
    // names already stored here (git-lfs sends them before the push)
    let mut stored: Option<BTreeSet<String>> = None;
    for (dst, a) in answers.iter_mut() {
        let Some((_, rec)) = records.iter().find(|(d, _)| d == dst) else { continue };
        let Some(t) = &rec.target else { continue };
        let blobs = match git.blobs(std::slice::from_ref(t), &have) {
            Ok(b) => b,
            Err(e) => {
                *a = Err(e);
                continue;
            }
        };
        if let Some((_, s, p)) = blobs.iter().find(|(_, s, _)| *s > MOST_FILE) {
            *a = Err(format!(
                "{p} is {} MB: the most a file may be is {} MB (larger files go in Git LFS: git lfs track)",
                s / 1_000_000,
                MOST_FILE / 1_000_000
            ));
            continue;
        }
        let pointers = match git.pointers(&blobs) {
            Ok(p) => p,
            Err(e) => {
                *a = Err(e);
                continue;
            }
        };
        if pointers.is_empty() {
            continue;
        }
        // a check that git-lfs ran, not what keeps bytes honest (a box
        // serves an object only once its bytes hash to the oid): storage's
        // own list for a private repository; for a public one, a set of as
        // many parts as the pointer's size needs on a box (one box keeping
        // nothing it is sent blocks no push)
        let missing = if public {
            let p = Public::of(c, repo);
            pointers.iter().find(|(_, o, n)| !p.lfs_on_a_box(o, *n)).cloned()
        } else {
            let have_objects = stored.get_or_insert_with(|| area(c, repo, false).lfs_objects().into_iter().collect());
            pointers.iter().find(|(_, o, _)| !have_objects.contains(o)).cloned()
        };
        if let Some((p, oid, _)) = missing {
            *a = Err(format!(
                "{p} is a Git LFS file whose object {} is not stored: push with git-lfs installed",
                &oid[..12]
            ));
        }
    }
    let ok: Vec<String> = answers.iter().filter(|(_, a)| a.is_ok()).map(|(d, _)| d.clone()).collect();
    records.retain(|(d, _)| ok.contains(d));
    want.retain(|w| records.iter().any(|(_, r)| r.target.as_deref() == Some(w)));
    if records.is_empty() {
        return (answers, l);
    }
    let fail = |answers: &mut Vec<(String, Result<(), String>)>, e: String| {
        for (_, a) in answers.iter_mut() {
            if a.is_ok() {
                *a = Err(e.clone());
            }
        }
    };
    // the pack, in memory, named by its hash
    let pack = match git.pack(&want, &have) {
        Ok((_, 0)) => None,
        Ok((bytes, _)) => Some((hex(blake3::hash(&bytes).as_bytes()), bytes)),
        Err(e) => {
            fail(&mut answers, e);
            return (answers, l);
        }
    };
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    // a new repository's own record comes with its first push
    if meta.is_none() {
        let mut m = Meta::new(owner, repo, username);
        m.seq = match made_again(c, repo) {
            Ok(seq) => seq,
            Err(e) => {
                fail(&mut answers, e);
                return (answers, l);
            }
        };
        m.time = time;
        m.default_branch = records
            .iter()
            .map(|(d, _)| d.clone())
            .find(|d| d == "refs/heads/main")
            .or_else(|| records.iter().map(|(d, _)| d.clone()).find(|d| is_branch(d.as_bytes())))
            .and_then(|d| d.strip_prefix("refs/heads/").map(str::to_string))
            .unwrap_or_else(|| "main".into());
        let b = match fresh.record(c, m) {
            Ok(m) => m.encode(),
            Err(e) => {
                fail(&mut answers, e);
                return (answers, l);
            }
        };
        out.push((format!("meta/{}", hex(&id_of(&b))), b));
    }
    let mut signed = Vec::new();
    for (_, rec) in &records {
        let rec = rec.clone().sign(signer.as_ref());
        let b = rec.encode();
        let id = id_of(&b);
        out.push((format!("tips/{}", hex(&id)), b));
        signed.push((id, rec));
    }
    let mut a = area(c, repo, public);
    // an organisation's or sharing person's repository: the access record as
    // this device last checked it (`access/` in its folder, one change a
    // file, written by the app) goes beside the tips, so boxes judge every
    // tip by who may push its ref (git box, access.rs)
    let there: BTreeSet<String> = a.names("access").into_iter().collect();
    for e in std::fs::read_dir(kept.join("access")).into_iter().flatten().flatten() {
        let Ok(b) = std::fs::read(e.path()) else { continue };
        let name = hex(&id_of(&b));
        if !there.contains(&name) {
            out.push((format!("access/{name}"), b));
        }
    }
    let have_pack = pack.as_ref().is_some_and(|(p, _)| a.packs().contains(p));
    let pack_arg = pack.as_ref().filter(|_| !have_pack).map(|(p, b)| (p.as_str(), b.as_slice()));
    let r = a.put_all(pack_arg, &out).and_then(|_| a.done());
    drop(a);
    if let Err(e) = r {
        fail(&mut answers, e);
        return (answers, l);
    }
    for (id, rec) in signed {
        l.refs.entry(rec.refname.clone()).or_default().push((id, rec));
    }
    l.keep(kept);
    crate::app::moved(&owner, repo);
    (answers, l)
}

// How many commits a forced update takes out of its ref: those its tip
// reaches that the new one does not. A device without them cannot say,
// and refuses the force
fn replaced(git: &Git, l: &Loaded, u: &Update) -> Result<u64, String> {
    let Some(old) = l.target(&u.dst) else { return Ok(0) };
    if !git.has(&old) {
        return Err("fetch first: this device does not have the commits a force-push would replace".into());
    }
    git.count(&old, u.src.as_deref())
}

// The forced updates of a push and the commits each replaces (None: a ref
// deleted), before anything is written: what the person is asked about
pub fn forced(c: &mut dyn Storage, git: &Git, repo: &str, updates: &[Update], kept: &Path) -> Result<Vec<(String, Option<u64>)>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (_, public) = locate(c, repo);
    let l = Loaded::load(area(c, repo, public).as_mut(), &owner, repo, &signers).with_kept(kept, &owner, repo, &signers);
    let mut out = Vec::new();
    for u in updates {
        if let Ok(Some(rec)) = check(git, &l, u, &owner, repo, now()) {
            if rec.force {
                out.push((u.dst.clone(), Some(replaced(git, &l, u)?)));
            } else if u.src.is_none() {
                out.push((u.dst.clone(), None));
            }
        }
    }
    Ok(out)
}

// one ref's update as a record to sign, None when nothing changes
fn check(git: &Git, l: &Loaded, u: &Update, owner: &Key, repo: &str, time: u64) -> Result<Option<TipRecord>, String> {
    // deleting a conflict branch settles it; it cannot be pushed to
    if let Some((base, id)) = l.conflict_of(&u.dst) {
        if u.src.is_some() {
            return Err(format!("this is a conflict copy of {base}: merge it into {base}, or delete it"));
        }
        let (prev, head) = l.head(&base).ok_or("no such branch")?;
        return Ok(Some(record(owner, repo, &base, l.next_seq(&base), Some(*prev), vec![id], head.target.clone(), false, time)));
    }
    if !ref_ok(u.dst.as_bytes()) {
        return Err("Commonty keeps branches and tags only (refs/heads/, refs/tags/), named as git allows".into());
    }
    let cur = l.target(&u.dst);
    let prev = l.head(&u.dst).map(|(id, _)| *id);
    let tag = u.dst.starts_with("refs/tags/");
    let mut forced = false;
    match (&cur, &u.src) {
        (None, None) => return Ok(None),
        (Some(c), Some(n)) if c == n => return Ok(None),
        (Some(c), Some(n)) if !u.force => {
            if tag {
                return Err("already exists".into());
            }
            if !git.has(c) {
                return Err("fetch first".into());
            }
            if !git.is_ancestor(c, n)? {
                return Err("non-fast-forward".into());
            }
        }
        // a tag moved is always a force, asked about like one
        (Some(c), Some(n)) => forced = tag || !(git.has(c) && git.is_ancestor(c, n)?),
        _ => {}
    }
    if let Some(n) = &u.src {
        let kind = git.kind(n).unwrap_or_default();
        let fits = if tag { kind == "commit" || kind == "tag" } else { kind == "commit" };
        if !fits {
            return Err(format!("a {} cannot point at a {kind}", if tag { "tag" } else { "branch" }));
        }
    }
    // conflicts this push takes in: their commits are in it, it deletes the
    // branch, or it is forced
    let settles = l
        .conflicts(&u.dst)
        .into_iter()
        .filter(|(_, c)| match (&u.src, &c.target) {
            (None, _) | (_, None) => true,
            // a force settles every conflict only when it really replaces
            // commits, which the person is asked about; a forced
            // fast-forward settles only those it contains
            _ if forced => true,
            (Some(n), Some(t)) => git.has(t) && git.is_ancestor(t, n).unwrap_or(false),
        })
        .map(|(id, _)| *id)
        .take(crate::record::MOST_SETTLES)
        .collect();
    Ok(Some(record(owner, repo, &u.dst, l.next_seq(&u.dst), prev, settles, u.src.clone(), forced, time)))
}

#[allow(clippy::too_many_arguments)]
fn record(
    owner: &Key,
    repo: &str,
    r: &str,
    seq: u64,
    prev: Option<Id>,
    settles: Vec<Id>,
    target: Option<String>,
    force: bool,
    time: u64,
) -> TipRecord {
    TipRecord {
        owner: *owner,
        repo: repo.to_string(),
        refname: r.to_string(),
        seq,
        prev,
        settles,
        target,
        force,
        time,
        protection: Default::default(),
        signer: [0; 32],
        sig: [0; 64],
    }
}

// Every record and pack of a repository from one place to the other, then
// a newer repository record there saying which it is (going public, going
// private). The old place is emptied after; a public copy left on a box
// that was away is cleaned on a later run.
//
// Going private, a Git LFS object no box gives back whole stops it, naming
// the objects,
// unless `lose_missing`: then it goes private without them, and they are
// gone. A copy left in the clear is never the way out.
pub fn move_to(c: &mut dyn Storage, repo: &str, public: bool, fresh: &Fresh) -> Result<Meta, String> {
    move_to_with(c, repo, public, fresh, false)
}

pub fn move_to_with(
    c: &mut dyn Storage,
    repo: &str,
    public: bool,
    fresh: &Fresh,
    lose_missing: bool,
) -> Result<Meta, String> {
    let (meta, was_public) = locate(c, repo);
    let (_, m) = meta.ok_or("no such repository: push to it first")?;
    if was_public == public && m.public == public {
        if !public {
            clean_public(c, repo, &m, fresh)?;
        }
        return Ok(m);
    }
    // read whole before anything is ordered or written; going private waits
    // for nothing (`talk_to_private`)
    let talk = if was_public { Vec::new() } else { talk_for_move(c, repo, false)? };
    // the new record, ordered before anything moves: once going private is
    // ordered, no device that asks the users service publishes again
    let begun = was_public && !public && !m.public;
    let next = if begun {
        m
    } else {
        let mut next = m;
        next.public = public;
        next.seq += 1;
        next.time = now();
        fresh.record(c, next)?
    };
    let proof = if begun { fresh.may_purge(c, &next).is_ok() } else { fresh.ordered_newest(&next) };
    if was_public {
        // the boxes stop serving it before anything is carried
        let b = next.encode();
        let mut a = area(c, repo, true);
        a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
        a.done()?;
        // public again before it had all gone private: it is all there
        if public {
            return Ok(next);
        }
    }
    let r = carry(c, repo, was_public, talk, next, lose_missing, proof, fresh.seen_meta);
    if was_public {
        return r.map_err(|e| format!("{e}\nNo box shows it to anyone any more, but not all of it is private yet: nothing of it was deleted, and it goes on at your next look"));
    }
    r
}

// What a repository holds, from one place to the other, then its record
// `next` there
#[allow(clippy::too_many_arguments)]
fn carry(
    c: &mut dyn Storage,
    repo: &str,
    was_public: bool,
    talk: Vec<(String, Vec<u8>)>,
    next: Meta,
    lose_missing: bool,
    proof: bool,
    seen: u64,
) -> Result<Meta, String> {
    let owner = c.owner();
    let signers = c.signers();
    let public = !was_public;
    let key = c.device_key();
    // what the old place holds, checked
    let mut from = area(c, repo, was_public);
    let l = Loaded::load(from.as_mut(), &owner, repo, &signers);
    let mut packs = Vec::new();
    let mut unread = Vec::new();
    for p in from.packs() {
        match from.get_pack(&p) {
            Ok(b) => packs.push((p, b)),
            // a box can list any: passed over only while every signed tip
            // is whole without it (`named_lfs`)
            Err(e) if was_public => unread.push(format!("{} ({e})", &p[..p.len().min(12)])),
            Err(e) => return Err(e),
        }
    }
    if packs.is_empty() && !unread.is_empty() && !targets(&l).is_empty() {
        return Err(format!("the repository's packs cannot be read now: {}", crate::talk::few(&unread)));
    }
    // before the tips that name rules among them
    let mut tips = if was_public { talk_to_private(from.as_mut(), repo) } else { talk };
    for v in l.refs.values() {
        for (id, t) in v {
            tips.push((format!("tips/{}", hex(id)), t.encode()));
        }
    }
    // going private, CI runs go with it, their logs and artifacts encrypted
    // like the rest; going public they stay private where they are (their
    // artifacts were made for the repository's readers then)
    let (mut runs, mut run_objects) = if was_public && !public {
        crate::ci::for_move(from.as_mut(), &owner, repo, &signers)
    } else {
        (Vec::new(), BTreeMap::new())
    };
    // releases and caches go with it both ways: a release is the repository's
    // to publish, a cache its builds'
    {
        let (r, ro) = crate::signed::for_move::<crate::releases::Release>(from.as_mut(), &owner, repo, &signers, repo, key.as_ref())?;
        let (k, ko) = crate::signed::for_move::<crate::caches::Cache>(from.as_mut(), &owner, repo, &signers, repo, key.as_ref())?;
        let (a, _) = crate::signed::for_move::<crate::actions::ActionLock>(from.as_mut(), &owner, repo, &signers, repo, key.as_ref())?;
        // packages too: they are read by the repository's readers
        let (p, po) = crate::signed::for_move::<crate::packages::Package>(from.as_mut(), &owner, repo, &signers, repo, key.as_ref())?;
        runs.extend(r);
        runs.extend(k);
        runs.extend(a);
        runs.extend(p);
        run_objects.extend(ro);
        run_objects.extend(po);
        // check records as they are (each names its repository and commit,
        // and is the runner's signature)
        runs.extend(checks_for_move(from.as_mut()));
        run_objects.extend(ko);
    }
    tips.extend(runs);
    drop(from);
    // Git LFS objects first, one at a time, never whole in memory
    let mut named = named_lfs(c, &packs, &targets(&l))?;
    for (oid, size) in run_objects {
        named.entry(oid).or_insert(size);
    }
    let r = finish_move(c, repo, was_public, public, &named, &packs, &tips, next, lose_missing, proof, seen);
    // going public failed part way: nothing of it stays in the clear
    if r.is_err() && public && !was_public {
        let mut p = Public::of(c, repo);
        for oid in named.keys() {
            let _ = p.lfs_delete(oid);
        }
    }
    r
}

// Records that do not read and that the owner let go, by the names listed.
// Kept in storage only the account writes, so no box lets one go
const ASIDE: &str = "git/.aside/";

fn aside(c: &dyn Storage) -> BTreeSet<String> {
    c.list().into_iter().filter_map(|l| l.path.strip_prefix(ASIDE).map(str::to_string)).collect()
}

/// The repository's issues, comments and rules that do not read now, also
/// on a box that still lists its public copy, but for those let go; and
/// whether a box that may have them is away
pub fn unread(c: &mut dyn Storage, repo: &str) -> Result<(Vec<String>, bool), String> {
    let (meta, public) = locate(c, repo);
    meta.ok_or("no such repository")?;
    let gone = aside(c);
    let (held, lost) = crate::talk::told(area(c, repo, public).as_mut());
    let mut out: BTreeSet<String> = lost.into_iter().collect();
    if !public {
        let held: BTreeSet<String> = held.iter().map(|(id, _)| hex(id)).collect();
        let p = Public::of(c, repo);
        let under = format!("{}{}/", p.base(), crate::talk::DIR);
        for s in &p.stores {
            for n in s.list(&under).unwrap_or_default() {
                let Some(id) = n.strip_prefix(&under).filter(|id| unhex32(id).is_some() && !held.contains(*id)) else { continue };
                if !s.get(&n).is_ok_and(|b| hex(&id_of(&b)) == id) {
                    out.insert(id.to_string());
                }
            }
        }
    }
    out.retain(|id| !gone.contains(id));
    Ok((out.into_iter().collect(), !all_answer(c)))
}

/// The owner's word that the repository goes on without these; one that
/// reads after all still counts
pub fn set_aside(c: &mut dyn Storage, repo: &str, ids: &[String]) -> Result<(), String> {
    let (lost, _) = unread(c, repo)?;
    for id in ids.iter().filter(|id| lost.contains(id)) {
        c.put(&format!("{ASIDE}{id}"), b"")?;
    }
    c.sync()
}

// The repository's issues, pull requests, comments and rules, and the names
// it had, as files: moved byte for byte, since a tip names its rules by the
// hash of theirs. An error if one listed does not read
fn talk_for_move(c: &mut dyn Storage, repo: &str, public: bool) -> Result<Vec<(String, Vec<u8>)>, String> {
    let gone = aside(c);
    let mut a = area(c, repo, public);
    let mut out = former_names(a.as_mut());
    out.extend(crate::talk::whole(a.as_mut(), &gone)?);
    Ok(out)
}

// The same going private: what does not read stays on the boxes that list
// it, said by name, and is carried when it reads (`keep_from_box`)
fn talk_to_private(a: &mut dyn Area, repo: &str) -> Vec<(String, Vec<u8>)> {
    let mut out = former_names(a);
    let (held, unread) = crate::talk::told(a);
    for id in unread {
        eprintln!("git {repo}: the record {id} (an issue, a comment or a rule) cannot be read now: it stays on the boxes until it can");
    }
    out.extend(held.into_iter().map(|(id, b)| (format!("{}/{}", crate::talk::DIR, hex(&id)), b)));
    out
}

// check records and who owns their runners, as they are signed
fn checks_for_move(a: &mut dyn Area) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for d in ["checks", "owners"] {
        for n in a.names(d) {
            if let Ok(b) = a.get(&format!("{d}/{n}")) {
                out.push((format!("{d}/{n}"), b));
            }
        }
    }
    out
}

/// The names a repository had before, said by names under this alone: what
/// others wrote is kept under the name they knew, and checks name theirs
pub const NAMES: &str = "names";

pub fn former_keys(a: &mut dyn Area) -> BTreeSet<String> {
    a.names(NAMES).into_iter().filter(|n| repo_ok(n.as_bytes()) && *n == commonty_git_core::name::repo_key(n)).take(64).collect()
}

fn former_names(a: &mut dyn Area) -> Vec<(String, Vec<u8>)> {
    former_keys(a).into_iter().map(|n| (format!("{NAMES}/{n}"), b"1".to_vec())).collect()
}

fn own_batch(b: &[u8], rid: &[u8; 16], owner: &Key, signers: &Signers) -> bool {
    let own = |k: &Key| if k == owner { signers.clone() } else { Signers { owner: [0; 32], root: None, devices: vec![] } };
    crate::talk::open(b, rid, owner, &own).is_ok_and(|o| o.author == *owner)
}

// What became of batches found at a place a repository has left
#[derive(Default)]
struct Adopted {
    // the ids a repository of the owner's holds after, and its name
    held: BTreeMap<String, String>,
    // repositories holding some of them where only the owner reads
    private: BTreeSet<String>,
    // the owner's, by their header, and for no repository seen from here
    homeless: Vec<String>,
    // boxes and repositories that did not say which repositories there are
    unknown: Vec<String>,
    // those that cannot be read now, and why
    unread: BTreeMap<String, String>,
}

impl Adopted {
    fn all_read(&self) -> Result<(), String> {
        if self.unread.is_empty() {
            return Ok(());
        }
        let names: Vec<String> = self.unread.iter().map(|(id, why)| format!("{id} ({why})")).collect();
        Err(format!("of its issues, comments and rules these cannot be read now: {}", crate::talk::few(&names)))
    }
}

type WithId = (Meta, [u8; 16], bool);

// The owner's repositories with an id, and whether each is public; and what
// one may be missing for: a box that does not list its public copies, a
// repository whose record does not read. One deleted or renamed away has none
fn with_ids(c: &mut dyn Storage) -> (Vec<WithId>, Vec<String>) {
    let mut unknown = Vec::new();
    // each repository's records as listed: name, and the box, or in storage;
    // one only a removed box lists may be found there, and holds nothing up
    let mut seen: BTreeMap<String, Vec<(String, Option<u64>)>> = BTreeMap::new();
    let mut removed: BTreeSet<String> = BTreeSet::new();
    let mut add = |path: &str, under: &str, place: Option<u64>| {
        let Some((key, rest)) = path.strip_prefix(under).and_then(|r| r.split_once('/')) else { return };
        let records = seen.entry(key.to_string()).or_default();
        records.extend(rest.strip_prefix("meta/").filter(|n| unhex32(n).is_some()).map(|n| (n.to_string(), place)));
    };
    c.list().iter().filter(|l| !l.path.starts_with("git/pub/")).for_each(|l| add(&l.path, "git/", None));
    for b in c.boxes() {
        match c.store(b.place).map(|s| s.list("git/pub/")) {
            Some(Ok(names)) if c.removed(b.place) => {
                removed.extend(names.iter().filter_map(|n| Some(n.strip_prefix("git/pub/")?.split_once('/')?.0.to_string())));
            }
            Some(Ok(names)) => names.iter().for_each(|n| add(n, "git/pub/", Some(b.place))),
            Some(Err(_)) if !c.removed(b.place) => unknown.push(b.name.clone()),
            _ => {}
        }
    }
    // where one was renamed to, though no box lists it now
    let to = |l: &commonty_storage::client::Listed| Some(l.path.strip_prefix(DELETED)?.split_once("/to-")?.1.split_once('-')?.1.to_string());
    for k in c.list().iter().filter_map(to) {
        seen.entry(k).or_default();
    }
    removed.retain(|k| !seen.contains_key(k));
    seen.extend(removed.iter().map(|k| (k.clone(), Vec::new())));
    let mut known = Vec::new();
    for (key, records) in seen.into_iter().filter(|(k, _)| repo_ok(k.as_bytes()) && *k == commonty_git_core::name::repo_key(k)) {
        let marks = marks(c, &key);
        let gone = number(&marks);
        let (m, public) = locate(c, &key);
        let m = m.map(|(_, m)| m);
        if let Some((m, rid)) = m.clone().and_then(|m| m.rid.map(|rid| (m, rid))) {
            known.push((m, rid, public));
            continue;
        }
        if removed.contains(&key) || (m.is_none() && gone != 0 && !marks.contains(&format!("made-{gone}"))) {
            continue;
        }
        // none has an id yet, unless a record that does not read says it
        let old = not_removed(c, &key);
        let none = records.iter().filter(|(_, at)| at.is_none_or(|p| !old.contains(&p))).all(|(n, at)| {
            let b = area(c, &key, at.is_some()).get(&format!("meta/{n}"));
            b.is_ok_and(|b| hex(&id_of(&b)) == *n && Meta::decode(&b).is_none_or(|m| m.seq <= gone || m.rid.is_none()))
        });
        if m.is_none() || !none {
            unknown.push(key);
        }
    }
    (known, unknown)
}

// Whether those no repository claims are truly for none: only on a whole view,
// every repository's record read. Their repository, or the device that signed
// them, may be known to a box that is away or does not give it
fn homes_known(c: &dyn Storage, r: &Adopted) -> bool {
    r.homeless.is_empty() || (r.unknown.is_empty() && reached_all(c))
}

// Batches found at a place a repository has left, copied to where it is now:
// the repository whose id they are signed for, whatever names it had since.
// Written in the clear only if they were (`from`, the box they are on) and it
// is public, and then there only once a box gives the bytes back: that one
// lists them or took them is only its word. The others are copied when one
// cannot be read
fn adopt(c: &mut dyn Storage, from: Option<(&str, &dyn PieceStore)>, ids: &[String], get: &dyn Fn(&dyn Storage, &str) -> Bytes) -> Result<Adopted, String> {
    let mut r = Adopted::default();
    if ids.is_empty() {
        return Ok(r);
    }
    struct Home {
        m: Meta,
        rid: [u8; 16],
        clear: bool,
        // as the owner's own storage lists them
        held: BTreeSet<String>,
        out: Vec<(String, Vec<u8>)>,
    }
    // on a box, other than in the copy to go
    let given = |c: &dyn Storage, repo: &str, id: &str| {
        let p = Public::of(c, repo);
        let name = format!("{}{}/{id}", p.base(), crate::talk::DIR);
        let same = |s: &Arc<dyn PieceStore>| from.is_some_and(|(key, f)| key == commonty_git_core::name::repo_key(repo) && std::ptr::addr_eq(Arc::as_ptr(s), f));
        p.stores.iter().any(|s| !same(s) && s.get(&name).is_ok_and(|b| hex(&id_of(&b)) == id))
    };
    let mut homes = Vec::new();
    let (known, unknown) = with_ids(c);
    r.unknown = unknown;
    for (m, rid, public) in known {
        let clear = from.is_some() && public;
        let held = if clear { BTreeSet::new() } else { area(c, &m.repo, false).names(crate::talk::DIR).into_iter().collect() };
        homes.push(Home { m, rid, clear, held, out: Vec::new() });
    }
    let (owner, signers) = (c.owner(), c.signers());
    let gone = aside(c);
    for id in ids.iter().filter(|id| unhex32(id).is_some()) {
        let mut home = homes.iter().position(|h| h.held.contains(id));
        if home.is_none() {
            let b = match get(c, id) {
                Ok(b) if hex(&id_of(&b)) == *id => b,
                _ if gone.contains(id) => continue,
                Ok(_) => {
                    r.unread.insert(id.clone(), "other bytes".into());
                    continue;
                }
                Err(e) => {
                    r.unread.insert(id.clone(), e);
                    continue;
                }
            };
            home = homes.iter().position(|h| own_batch(&b, &h.rid, &owner, &signers));
            match home {
                Some(i) if homes[i].clear && given(c, &homes[i].m.repo, id) => {}
                Some(i) => homes[i].out.push((format!("{}/{id}", crate::talk::DIR), b)),
                None => {
                    if commonty_git_core::collab::split_batch(&b).is_some_and(|(h, _, _)| h.author.is_none_or(|a| a == owner)) {
                        r.homeless.push(id.clone());
                    }
                    continue;
                }
            }
        }
        let h = &homes[home.unwrap()];
        r.held.insert(id.clone(), commonty_git_core::name::repo_key(&h.m.repo));
        if !h.clear {
            r.private.insert(h.m.repo.clone());
        }
    }
    for h in homes.iter().filter(|h| !h.out.is_empty()) {
        if h.clear {
            Fresh::with(reached_all(c), h.m.seq, crate::order::get(&owner)).may_publish(c, Some(&h.m))?;
        }
        let mut a = area(c, &h.m.repo, h.clear);
        a.put_all(None, &h.out)?;
        a.done()?;
        drop(a);
        if h.clear {
            let ids = h.out.iter().filter_map(|(n, _)| n.rsplit('/').next());
            r.unread.extend(ids.filter(|id| !given(c, &h.m.repo, id)).map(|id| (id.to_string(), "no box gives its copy back".into())));
        }
    }
    Ok(r)
}

// What only this box holds of a public copy's batches (it was away when the
// repository moved), copied to where the repository is now, on the boxes,
// before the box's copy goes. One no repository claims waits (`homes_known`)
fn keep_from_box(c: &mut dyn Storage, key: &str, store: &dyn PieceStore) -> Result<(), String> {
    let under = format!("git/pub/{key}/{}/", crate::talk::DIR);
    let ids: Vec<String> = store.list(&under).map_err(|e| e.to_string())?.iter().filter_map(|n| n.strip_prefix(&under).map(str::to_string)).collect();
    let r = adopt(c, Some((key, store)), &ids, &|_, id| store.get(&format!("{under}{id}")).map_err(|e| e.to_string()))?;
    r.all_read()?;
    let waits = |c: &dyn Storage| r.private.iter().any(|repo| !c.on_boxes(&format!("git/{}/", commonty_git_core::name::repo_key(repo))));
    if waits(c) {
        c.sync()?;
        if waits(c) {
            return Err("its issues are not on the other boxes yet".into());
        }
    }
    if !homes_known(c, &r) {
        let and = if r.unknown.is_empty() { String::new() } else { format!(" and give what they list, now not {}", crate::talk::few(&r.unknown)) };
        return Err(format!("which repository these issues, comments or rules are of shows once all boxes answer{and}: {}", crate::talk::few(&r.homeless)));
    }
    Ok(())
}

// One box's public copy but for its batches, which wait: its files, and the
// versions it keeps of them and of `more` (name, digest)
fn clear_but_talk(c: &dyn Storage, key: &str, store: &dyn PieceStore, more: &[(String, String)]) -> Result<(), String> {
    let prefix = format!("git/pub/{key}/");
    let mut drops = more.to_vec();
    for name in store.list(&prefix).map_err(|e| e.to_string())? {
        let Some(n) = name.strip_prefix(&prefix).filter(|n| !kept_back(n)) else { continue };
        store.delete(&name).map_err(|e| e.to_string())?;
        drops.extend(version_of(n));
    }
    drops.sort();
    drops.dedup();
    // small enough for a box to finish one after a crash
    for part in drops.chunks(200) {
        let purge = commonty_storage::purge::Purge::sign_history(c.owner(), &prefix, part.to_vec(), c.device_key().as_ref());
        store.put(commonty_storage::purge::NAME, &purge.encode()).map_err(|e| e.to_string())?;
    }
    Ok(())
}

fn kept_back(name: &str) -> bool {
    name.starts_with("meta/") || name.strip_prefix(crate::talk::DIR).is_some_and(|n| n.starts_with('/'))
}

// a file of a public copy with the hash in its name
fn version_of(name: &str) -> Option<(String, String)> {
    let h = name.rsplit(['/', '.']).next()?;
    unhex32(h)?;
    Some((name.to_string(), h.to_string()))
}

// what the boxes list of a public copy, as versions a box keeps
fn versions_of(p: &Public) -> Vec<(String, String)> {
    let base = p.base().to_string();
    let names: BTreeSet<String> = p.stores.iter().flat_map(|s| s.list(&base).unwrap_or_default()).collect();
    names.iter().filter_map(|n| n.strip_prefix(&base)).filter(|n| !kept_back(n)).filter_map(version_of).collect()
}

#[allow(clippy::too_many_arguments)]
fn finish_move(
    c: &mut dyn Storage,
    repo: &str,
    was_public: bool,
    public: bool,
    named: &BTreeMap<String, u64>,
    packs: &[(String, Vec<u8>)],
    tips: &[(String, Vec<u8>)],
    m: Meta,
    lose_missing: bool,
    proof: bool,
    seen: u64,
) -> Result<Meta, String> {
    transfer_lfs(c, named, (repo, was_public), (repo, public), lose_missing)?;
    let mb = m.encode();
    let meta_name = format!("meta/{}", hex(&id_of(&mb)));
    {
        let mut to = area(c, repo, public);
        for (id, bytes) in packs {
            to.put_all(Some((id, bytes)), &[])?;
        }
        let mut all = tips.to_vec();
        all.push((meta_name, mb));
        to.put_all(None, &all)?;
        to.done()?;
    }
    // the old place: a public copy goes, the boxes having the newer record
    // saying private; storage's copy is deleted as a file is
    let versions = if was_public { versions_of(&Public::of(c, repo)) } else { Vec::new() };
    let mut old = area(c, repo, was_public);
    for p in old.names("packs") {
        old.delete(&format!("packs/{p}"))?;
    }
    // a public copy's objects go whole, nothing left in the clear; storage
    // keeps what it holds beyond what was moved (an upload whose push has
    // not come yet)
    if was_public {
        for p in old.names("lfs") {
            old.delete(&format!("lfs/{p}"))?;
        }
    } else {
        for oid in named.keys() {
            old.lfs_delete(oid)?;
        }
    }
    for (name, _) in tips {
        old.delete(name)?;
    }
    old.done()?;
    drop(old);
    // at once only on the users service's word that `m` is the current
    // record; otherwise written down, for retry_purges to confirm
    if was_public && !public {
        purge_public(c, repo, &m, proof, seen, versions);
    }
    Ok(m)
}

// A private repository's public copy a box kept while it was away goes
// now, and every box purges it, retained versions too: a purge a box missed,
// or one cut short, is done now. Going private again runs it; so does the
// app's look at the repository.
pub fn clean_public(c: &mut dyn Storage, repo: &str, m: &Meta, fresh: &Fresh) -> Result<(), String> {
    let b = m.encode();
    let mut p = Public::of(c, repo);
    let versions = versions_of(&p);
    if !p.names(crate::talk::DIR).is_empty() {
        let key = commonty_git_core::name::repo_key(repo);
        let under = format!("{}{}/", p.base(), crate::talk::DIR);
        for s in &p.stores {
            // one box's trouble holds back its own only
            if let Err(e) = keep_from_box(c, &key, s.as_ref()) {
                eprintln!("git {repo}: {e}: they stay on the box that lists them until they can");
                continue;
            }
            for n in s.list(&under).unwrap_or_default() {
                let _ = s.delete(&n);
            }
        }
    }
    let leftover: Vec<String> = ["packs", "lfs", "tips", "ci", "releases", "caches", "checks", "owners", "actions", "packages", NAMES]
        .iter()
        .flat_map(|d| p.names(d).into_iter().map(move |n| format!("{d}/{n}")))
        .collect();
    if !leftover.is_empty() {
        p.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
        for n in leftover {
            p.delete(&n)?;
        }
    }
    drop(p);
    // a device with a stale view purges nothing: only while the users
    // service says this private record is current
    match fresh.may_purge(c, m) {
        Ok(()) => purge_public(c, repo, m, true, fresh.seen_meta, versions),
        Err(e) => eprintln!("git {repo}: the public copy is not purged now: {e}"),
    }
    Ok(())
}

// Public plaintext is outside the boxes' 90-day keep (git.md, Purging the
// public copy). A purge is written down in the device's folder first
// (`git-purges/<repo key>`), then, once the encrypted copy is on the boxes,
// signed and put on every box; a box that took it is noted, and the purge
// stays written down until every box has. Each git request and each look at
// a repository in the app tries what is left (`retry_purges`), so a box away
// purges when it is back. `seq` is the private record's: a box runs no purge
// older than one it ran, and a purge whose record is no longer the newest
// one here (the repository went public again) is dropped.
#[derive(serde::Serialize, serde::Deserialize)]
struct Pending {
    repo: String,
    seq: u64,
    // places of the boxes that took it
    done: BTreeSet<u64>,
    // only the retained versions of a repository still public
    // (`purge_history`)
    #[serde(default)]
    history: bool,
    // a history purge's versions: (name under git/pub/<repo>/, digest); a
    // whole purge's, for a box that waits with some of its files
    #[serde(default)]
    drops: Vec<(String, String)>,
    // places of the boxes that purged all but what waits
    #[serde(default)]
    part: BTreeSet<u64>,
}

fn purges_dir(c: &dyn Storage) -> std::path::PathBuf {
    c.dir().join("git-purges")
}

// where a purge is written down: history purges in a folder of their own
fn pending_at(c: &dyn Storage, p: &Pending) -> std::path::PathBuf {
    let key = commonty_git_core::name::repo_key(&p.repo);
    if !p.history {
        return purges_dir(c).join(key);
    }
    // one file a history purge, named by what it drops
    let mut h = blake3::Hasher::new();
    for (n, d) in &p.drops {
        h.update(&(n.len() as u64).to_le_bytes());
        h.update(n.as_bytes());
        h.update(d.as_bytes());
    }
    purges_dir(c).join("history").join(format!("{key}-{}", &h.finalize().to_hex()[..32]))
}

fn write_pending(c: &dyn Storage, p: &Pending) -> Result<(), String> {
    let at = pending_at(c, p);
    std::fs::create_dir_all(at.parent().unwrap()).map_err(|e| e.to_string())?;
    let tmp = at.with_extension("new");
    std::fs::write(&tmp, serde_json::to_vec(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    commonty_storage::boxes::sync_file(&tmp).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, &at).map_err(|e| e.to_string())
}

// `verified`: the users service said `m` is the current record (or, for a
// repository it does not order, every box answered); otherwise the purge
// is written down and confirmed before it goes. `seen`: the newest record
// number this device has seen of the repository
fn purge_public(c: &mut dyn Storage, repo: &str, m: &Meta, verified: bool, seen: u64, drops: Vec<(String, String)>) {
    if m.public {
        return;
    }
    let at = purges_dir(c).join(commonty_git_core::name::repo_key(repo));
    let held: Option<Pending> = std::fs::read(&at).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if held.as_ref().is_some_and(|h| h.seq > m.seq) {
        return;
    }
    let mut p = match held {
        Some(h) if h.seq == m.seq => h,
        _ => Pending { repo: repo.to_string(), seq: m.seq, done: BTreeSet::new(), history: false, drops: Vec::new(), part: BTreeSet::new() },
    };
    let before = p.drops.len();
    p.drops.extend(drops);
    p.drops.sort();
    p.drops.dedup();
    if p.drops.len() > before {
        p.part.clear();
    }
    if let Err(e) = write_pending(c, &p) {
        eprintln!("git {repo}: the public copy's purge not written down ({e}): going private again purges it");
    }
    try_purge(c, p, verified, seen);
}

// one written-down purge, tried now; `verified`, `seen` as for `purge_public`
fn try_purge(c: &mut dyn Storage, p: Pending, verified: bool, seen: u64) {
    if p.history {
        return try_history(c, p, seen);
    }
    let repo = p.repo.clone();
    let at = pending_at(c, &p);
    let (Some((_, m)), public) = locate(c, &repo) else { return };
    // not all private yet: the public copy is the only one
    if public && !m.public {
        return;
    }
    let fresh = Fresh::with(reached_all(c), seen.max(p.seq), crate::order::get(&c.owner()));
    if m.seq != p.seq || m.public {
        // dropped only when a newer record is confirmed current; otherwise
        // it stays written down
        let mut gone = Meta::new(m.owner, &repo, &m.username);
        gone.seq = p.seq;
        if fresh.superseded(c, &gone, m.seq) {
            let _ = std::fs::remove_file(&at);
        }
        return;
    }
    if !verified {
        if let Err(e) = fresh.may_purge(c, &m) {
            eprintln!("git {repo}: the public copy's purge waits: {e}");
            return;
        }
    }
    let private = format!("git/{}/", commonty_git_core::name::repo_key(&repo));
    if !c.on_boxes(&private) {
        if let Err(e) = c.sync() {
            eprintln!("git {repo}: not synced: {e}");
        }
        if !c.on_boxes(&private) {
            eprintln!("git {repo}: the private copy is not on the boxes yet: the public copy is purged when it is");
            return;
        }
    }
    let prefix = format!("git/pub/{}/", commonty_git_core::name::repo_key(&repo));
    let purge = commonty_storage::purge::Purge::sign(c.owner(), &prefix, p.seq, c.device_key().as_ref()).encode();
    send(c, p, &purge);
}

// A public repository's files deleted while it stays public (a CI run's
// outputs, a release's assets, a cache, a package): public plaintext is
// outside the 90-day keep, so the retained versions of exactly those files
// go too, on every box; nothing else is named, and a live file keeps its
// bytes. `drops`: (name under git/pub/<repo>/, digest), from
// `lfs_versions` before the files were deleted. Written down until every
// box took it, like a whole purge.
pub fn purge_history(c: &mut dyn Storage, repo: &str, drops: Vec<(String, String)>, seen: u64) {
    for part in drops.chunks(commonty_storage::purge::MOST_DROPS) {
        let p = Pending { repo: repo.to_string(), seq: 0, done: BTreeSet::new(), history: true, drops: part.to_vec(), part: BTreeSet::new() };
        if let Err(e) = write_pending(c, &p) {
            eprintln!("git {repo}: the purge of deleted public files not written down ({e})");
        }
        try_history(c, p, seen);
    }
}

/// The versions of a Git LFS object's parts in a public repository, as
/// `purge_history` names them: each part is named by its own hash
pub fn lfs_versions(a: &mut dyn Area, oid: &str) -> Vec<(String, String)> {
    a.names("lfs")
        .into_iter()
        .filter(|n| n.starts_with(&format!("{oid}.")))
        .filter_map(|n| {
            let h = n.rsplit('.').next()?.to_string();
            (h.len() == 64).then(|| (format!("lfs/{n}"), h))
        })
        .collect()
}

fn try_history(c: &mut dyn Storage, p: Pending, seen: u64) {
    match locate(c, &p.repo).0 {
        Some((_, m)) if m.public => {},
        // private since, confirmed current: its whole public copy is purged
        // instead. Anything less (no record, or not confirmed) keeps it
        Some((_, m)) => {
            let fresh = Fresh::sync(c, seen.max(m.seq));
            if fresh.may_purge(c, &m).is_ok() {
                let _ = std::fs::remove_file(pending_at(c, &p));
            }
            return;
        }
        None => return,
    }
    let prefix = format!("git/pub/{}/", commonty_git_core::name::repo_key(&p.repo));
    let purge = commonty_storage::purge::Purge::sign_history(c.owner(), &prefix, p.drops.clone(), c.device_key().as_ref()).encode();
    send(c, p, &purge);
}

// a signed purge to every box that has not taken it yet; written down
// until every box has
fn send(c: &mut dyn Storage, mut p: Pending, purge: &[u8]) {
    let repo = p.repo.clone();
    let at = pending_at(c, &p);
    let boxes: Vec<(u64, String)> = c.boxes().iter().map(|b| (b.place, b.name.clone())).collect();
    // a box still to remove a deleted repository of this name takes that
    // first: a later number than its would have the box refuse it
    let removing = not_removed(c, &repo);
    for (place, name) in &boxes {
        if p.done.contains(place) || removing.contains(place) {
            continue;
        }
        let r = match c.store(*place).cloned() {
            Some(s) => {
                let key = commonty_git_core::name::repo_key(&repo);
                let kept = if p.history { Ok(()) } else { keep_from_box(c, &key, s.as_ref()) };
                if kept.is_err() && !p.part.contains(place) {
                    match clear_but_talk(c, &key, s.as_ref(), &p.drops) {
                        Ok(()) => {
                            p.part.insert(*place);
                        }
                        Err(e) => eprintln!("git {repo}: {name}: {e}"),
                    }
                }
                kept.and_then(|()| s.put(commonty_storage::purge::NAME, purge).map_err(|e| e.to_string()))
            }
            None => Err("not reached".into()),
        };
        match r {
            Ok(()) => {
                p.done.insert(*place);
            }
            Err(e) => eprintln!("git {repo}: {name} has not purged the public copy yet ({e}): it does when it is back"),
        }
    }
    if boxes.iter().all(|(place, _)| p.done.contains(place)) {
        let _ = std::fs::remove_file(&at);
    } else if let Err(e) = write_pending(c, &p) {
        eprintln!("git {repo}: the public copy's purge not written down ({e})");
    }
}

/// Every purge written down and not yet taken by every box, tried now;
/// `seen` gives the newest record number this device has seen of a
/// repository (device::Settings::seen)
pub fn retry_purges(c: &mut dyn Storage, seen: &dyn Fn(&str) -> Result<u64, String>) {
    finish_deletes(c);
    let held: Vec<Pending> = [purges_dir(c), purges_dir(c).join("history")]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten())
        .filter(|e| e.path().is_file() && e.path().extension().is_none())
        .filter_map(|e| Some((e.path(), serde_json::from_slice::<Pending>(&std::fs::read(e.path()).ok()?).ok()?)))
        .filter_map(|(at, p)| {
            // kept where this device would write it, so it is found again
            let want = pending_at(c, &p);
            (at == want || std::fs::rename(&at, &want).is_ok()).then_some(p)
        })
        .collect();
    for p in held {
        match seen(&p.repo) {
            Ok(s) => try_purge(c, p, false, s),
            Err(e) => eprintln!("git: {} waits: {e}", p.repo),
        }
    }
}

// The Git LFS objects a repository's signed records reach name, oid ->
// size: its packs taken into a scratch repository in the device's folder
// and read for pointers. Only these are moved or copied, never what a box
// lists (a box can list anything).
fn named_lfs(c: &dyn Storage, packs: &[(String, Vec<u8>)], tips: &[String]) -> Result<BTreeMap<String, u64>, String> {
    named_in(&c.dir().join("git-lfs-tmp").join(format!("scan-{}", std::process::id())), packs, tips)
}

pub(crate) fn named_in(dir: &Path, packs: &[(String, Vec<u8>)], tips: &[String]) -> Result<BTreeMap<String, u64>, String> {
    if tips.is_empty() || packs.is_empty() {
        return Ok(BTreeMap::new());
    }
    let _ = std::fs::remove_dir_all(dir);
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let r = (|| {
        let git = Git::at(dir);
        let o = git.cmd().args(["init", "-q", "--bare"]).output().map_err(|e| e.to_string())?;
        if !o.status.success() {
            return Err(String::from_utf8_lossy(&o.stderr).into_owned());
        }
        // a pack git refuses (a box's made-up bytes) is passed over only while
        // every signed tip is still whole without it: what is read here
        // decides which objects move, so a real pack missing stops it all
        let mut refused = Vec::new();
        for (id, b) in packs {
            if let Err(e) = git.index_pack(b) {
                refused.push(format!("{} ({e})", &id[..id.len().min(12)]));
            }
        }
        if let Some(t) = tips.iter().find(|t| !git.has(t)) {
            return Err(format!("the repository's packs do not hold commit {t} (refused: {}): nothing was moved", refused.join(", ")));
        }
        let tips: Vec<String> = tips.to_vec();
        let blobs = git.blobs(&tips, &[])?;
        Ok(git.pointers(&blobs)?.into_iter().map(|(_, o, n)| (o, n)).collect())
    })();
    let _ = std::fs::remove_dir_all(dir);
    r
}

// The Git LFS objects a repository's commits name, wherever it is kept
pub fn named_objects(c: &mut dyn Storage, repo: &str) -> Result<BTreeSet<String>, String> {
    let owner = c.owner();
    let signers = c.signers();
    let (_, public) = locate(c, repo);
    let mut a = area(c, repo, public);
    let l = Loaded::load(a.as_mut(), &owner, repo, &signers);
    let mut packs = Vec::new();
    for p in a.packs() {
        packs.push((p.clone(), a.get_pack(&p)?));
    }
    drop(a);
    Ok(named_lfs(c, &packs, &targets(&l))?.into_keys().collect())
}

// every commit any of the records points at
fn targets(l: &Loaded) -> Vec<String> {
    l.refs
        .values()
        .flatten()
        .filter_map(|(_, t)| t.target.clone())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

// Each named object from one place (or name) to another, through a file in
// the device's folder: read and checked against its oid and size first, so
// nothing a box made up is written anywhere. One the source has none of is
// passed over from storage (nothing can bring it back); from the boxes it
// stops the move, which leaves everything where it was.
fn transfer_lfs(
    c: &mut dyn Storage,
    named: &BTreeMap<String, u64>,
    from: (&str, bool),
    to: (&str, bool),
    lose_missing: bool,
) -> Result<(), String> {
    if named.is_empty() || from == to {
        return Ok(());
    }
    let tmp = c.dir().join("git-lfs-tmp");
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let held: BTreeSet<String> = if from.1 {
        BTreeSet::new()
    } else {
        area(c, from.0, false).lfs_objects().into_iter().collect()
    };
    // storage's own list is trusted; a public place is always written
    let there: BTreeSet<String> = if to.1 {
        BTreeSet::new()
    } else {
        area(c, to.0, false).lfs_objects().into_iter().collect()
    };
    let mut missing = Vec::new();
    for (oid, size) in named {
        if there.contains(oid) {
            continue;
        }
        if !from.1 && !held.contains(oid) {
            eprintln!("commonty: Git LFS object {} was never stored; passed over", &oid[..12]);
            continue;
        }
        let file = tmp.join(format!("{oid}-{}", std::process::id()));
        let got = area(c, from.0, from.1).lfs_get(oid, *size, &file);
        if let Err(e) = &got {
            if from.1 && !to.1 {
                let _ = std::fs::remove_file(&file);
                if lose_missing {
                    eprintln!("commonty: Git LFS object {} lost: no box gave it back ({e})", &oid[..12]);
                    continue;
                }
                missing.push(format!("{} ({e})", &oid[..12]));
                continue;
            }
        }
        let r = got.and_then(|_| area(c, to.0, to.1).lfs_put(oid, &file));
        let _ = std::fs::remove_file(&file);
        r?;
    }
    if !missing.is_empty() {
        return Err(format!(
            "no box gives back {} Git LFS object(s): {}. Make it public again and push them from a clone that has them (git lfs push --all), or go private with --lose-missing without them",
            missing.len(),
            missing.join(", ")
        ));
    }
    Ok(())
}

// a newer repository record with what changed
pub fn describe(
    c: &mut dyn Storage,
    repo: &str,
    description: Option<String>,
    topics: Option<Vec<String>>,
    default_branch: Option<String>,
    fresh: &Fresh,
) -> Result<Meta, String> {
    let owner = c.owner();
    let signers = c.signers();
    let signer = c.device_key();
    let (meta, public) = locate(c, repo);
    let (_, mut m) = meta.ok_or("no such repository: push to it first")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    if let Some(d) = description {
        m.description = d;
    }
    if let Some(t) = topics {
        m.topics = t;
    }
    if let Some(b) = default_branch {
        m.default_branch = b;
    }
    m.seq += 1;
    m.time = now();
    if !m.clone().sign(signer.as_ref()).valid(&owner, repo, &signers) {
        return Err("a description is at most 350 characters, at most 20 topics of a-z 0-9 -, and the default branch a branch name".into());
    }
    let m = fresh.record(c, m)?;
    let b = m.encode();
    let mut a = area(c, repo, public);
    a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
    a.done()?;
    Ok(m)
}

// the owner's repositories, by name: (record, public)
pub fn list(c: &mut dyn Storage) -> Vec<Meta> {
    list_seen(c, None)
}

// As list, each repository's records kept in `kept/<repo>` read there
// (Loaded::load_seen)
pub fn list_seen(c: &mut dyn Storage, kept: Option<&Path>) -> Vec<Meta> {
    let mut names: std::collections::BTreeSet<String> = c
        .list()
        .into_iter()
        .filter_map(|l| l.path.strip_prefix("git/").and_then(|r| r.split('/').next()).map(str::to_string))
        .filter(|r| r != "pub")
        .collect();
    let stores: Vec<_> = c.boxes().iter().filter_map(|b| c.store(b.place).cloned()).collect();
    for s in stores {
        for n in s.list("git/pub/").unwrap_or_default() {
            if let Some(r) = n.strip_prefix("git/pub/").and_then(|r| r.split('/').next()) {
                names.insert(r.to_string());
            }
        }
    }
    names
        .into_iter()
        // only folders under a key are repositories (git.md, Names)
        .filter(|r| repo_ok(r.as_bytes()) && *r == commonty_git_core::name::repo_key(r))
        .filter_map(|r| locate_seen(c, &r, kept.map(|k| k.join(&r)).as_deref()).0.map(|(_, m)| m))
        .collect()
}

// An empty repository: its own record and nothing else yet
pub fn create(
    c: &mut dyn Storage,
    repo: &str,
    username: &str,
    description: &str,
    public: bool,
    fresh: &Fresh,
) -> Result<Meta, String> {
    create_from(c, repo, username, description, public, None, fresh)
}

// The same, a fork naming where it came from (git.md, Forks): public, as its
// original is, with its default branch
#[allow(clippy::too_many_arguments)]
pub fn create_fork(
    c: &mut dyn Storage,
    repo: &str,
    username: &str,
    description: &str,
    default_branch: &str,
    from: crate::record::ForkOf,
    fresh: &Fresh,
) -> Result<Meta, String> {
    if !ref_ok(format!("refs/heads/{default_branch}").as_bytes()) {
        return Err("the original's default branch is not a branch name".into());
    }
    create_from(c, repo, username, description, true, Some((from, default_branch.to_string())), fresh)
}

fn create_from(
    c: &mut dyn Storage,
    repo: &str,
    username: &str,
    description: &str,
    public: bool,
    fork: Option<(crate::record::ForkOf, String)>,
    fresh: &Fresh,
) -> Result<Meta, String> {
    if !repo_ok(repo.as_bytes()) {
        return Err("a repository is 1 to 100 of A-Z a-z 0-9 . _ -, starting with a letter or digit".into());
    }
    // one name in any case: `myapp` cannot be made beside `MyApp`
    if let (Some((_, m)), _) = locate(c, repo) {
        return Err(format!("{} is there already", m.repo));
    }
    fresh.none_unseen(c, repo)?;
    let owner = c.owner();
    let signer = c.device_key();
    let mut m = Meta::new(owner, repo, username);
    m.public = public;
    m.description = description.to_string();
    if let Some((from, branch)) = fork {
        m.fork_of = Some(from);
        m.default_branch = branch;
    }
    m.seq = made_again(c, repo)?;
    m.time = now();
    if !m.clone().sign(signer.as_ref()).valid(&owner, repo, &c.signers()) {
        return Err("a description is at most 350 characters".into());
    }
    let m = fresh.record(c, m)?;
    let b = m.encode();
    let mut a = area(c, repo, public);
    a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
    a.done()?;
    Ok(m)
}

// A deleted repository's order, in storage so every device of the owner
// has it, said by names under `git/.deleted/<repo key>/` alone, so it counts
// where no file can be read: `order-<number>`, `done-<number>-<box>` for a
// box that removed it, `gone-<number>` once every box has, `cleared-<number>`
// once its encrypted files are removed, `made-<number>` once the name is in
// use again, and `to-<number>-<repo key>` for one that was renamed. The highest order counts. Not a repository's name.
// Beside them, files: `left-<number>/`, and `wait/<id>`, issues and comments
// whose repository was not known yet (`carry_waiting`); `held/<id>` names one
// that did not read as the name came in use again: it is still under the
// name, and not the new repository's.
const DELETED: &str = "git/.deleted/";

// The number of a delete is the next multiple of this past the last record,
// so a record changed by a device that had not heard is still below it
const AFTER: u64 = 1 << 24;

fn marks(c: &dyn Storage, key: &str) -> BTreeSet<String> {
    let under = format!("{DELETED}{key}/");
    c.list().into_iter().filter_map(|l| l.path.strip_prefix(&under).map(str::to_string)).filter(|n| !n.contains('/')).collect()
}

fn number(marks: &BTreeSet<String>) -> u64 {
    marks.iter().filter_map(|n| n.strip_prefix("order-")?.parse().ok()).max().unwrap_or(0)
}

// Whether a repository was renamed away from this name, ever: what turns up
// under it may be that one's, whoever had the name since
fn moved_on(marks: &BTreeSet<String>) -> bool {
    marks.iter().any(|n| n.starts_with("to-"))
}

// The issues and comments still under a name that are not of the repository
// there now
pub(crate) fn held_apart(listed: &[commonty_storage::client::Listed], key: &str) -> BTreeSet<String> {
    let under = format!("{DELETED}{key}/held/");
    listed.iter().filter_map(|l| l.path.strip_prefix(&under).map(str::to_string)).collect()
}

// 0 for a repository never deleted
pub(crate) fn deleted_at(c: &dyn Storage, repo: &str) -> u64 {
    number(&marks(c, &commonty_git_core::name::repo_key(repo)))
}

/// The boxes that have not removed a deleted repository of this name:
/// nothing of the name is read from or written to them until they have
pub(crate) fn not_removed(c: &dyn Storage, repo: &str) -> BTreeSet<u64> {
    let marks = marks(c, &commonty_git_core::name::repo_key(repo));
    let seq = number(&marks);
    if seq == 0 || marks.contains(&format!("gone-{seq}")) {
        return BTreeSet::new();
    }
    c.boxes().iter().map(|b| b.place).filter(|p| !marks.contains(&format!("done-{seq}-{p:016x}"))).collect()
}

/// Every delete not yet finished, taken further on the boxes that answer now;
/// how many boxes still have not removed it, by repository
pub fn finish_deletes(c: &mut dyn Storage) -> BTreeMap<String, usize> {
    let keys: BTreeSet<String> = c
        .list()
        .into_iter()
        .filter_map(|l| Some(l.path.strip_prefix(DELETED)?.split_once('/')?.0.to_string()))
        .collect();
    let mut waiting = BTreeMap::new();
    for key in keys {
        match finish_delete(c, &key) {
            Ok(0) => {}
            Ok(n) => {
                waiting.insert(key, n);
            }
            Err(e) => eprintln!("git {key}: the delete is not finished: {e}"),
        }
    }
    waiting
}

// The public copy from each box that has not removed it, then the encrypted
// files. How many boxes still have not
fn finish_delete(c: &mut dyn Storage, key: &str) -> Result<usize, String> {
    let marks = marks(c, key);
    let seq = number(&marks);
    if seq == 0 {
        return Ok(0);
    }
    let under = format!("{DELETED}{key}/");
    let mut left = 0;
    let mut changed = false;
    if !marks.contains(&format!("gone-{seq}")) {
        let prefix = format!("git/pub/{key}/");
        let waiting = not_removed(c, key);
        let boxes: Vec<(u64, String)> = c.boxes().iter().map(|b| (b.place, b.name.clone())).collect();
        for (place, name) in boxes.iter().filter(|b| waiting.contains(&b.0)) {
            let removed = match c.store(*place).cloned() {
                Some(store) => match moved_on(&marks) {
                    true => keep_from_box(c, key, store.as_ref()).map_err(|e| match clear_but_talk(c, key, store.as_ref(), &[]) {
                        Ok(()) => e,
                        Err(other) => format!("{e}; {other}"),
                    }),
                    false => Ok(()),
                }
                .and_then(|()| remove_from(c, store.as_ref(), &prefix, seq)),
                None => Err("not reached".into()),
            };
            match removed {
                Ok(()) => {
                    c.put(&format!("{under}done-{seq}-{place:016x}"), b"")?;
                    changed = true;
                }
                Err(e) => {
                    eprintln!("git {key}: {name} has not removed it yet ({e}): it does when it is back");
                    left += 1;
                }
            }
        }
        if left == 0 {
            c.put(&format!("{under}gone-{seq}"), b"")?;
            changed = true;
        }
    }
    changed |= clear_private(c, key, &marks, seq, false)?;
    match carry_waiting(c, key, seq) {
        Ok(some) => changed |= some,
        Err(e) => eprintln!("git {key}: {e}"),
    }
    if changed {
        if let Err(e) = c.sync() {
            eprintln!("git {key}: not synced: {e}");
        }
    }
    Ok(left)
}

// One box: its public files of the repository deleted, then the versions it
// keeps of them purged, as going private purges them. Nothing of a repository
// made again under the name is there yet (`not_removed`)
fn remove_from(c: &dyn Storage, store: &dyn PieceStore, prefix: &str, seq: u64) -> Result<(), String> {
    let e = |e: std::io::Error| e.to_string();
    store.free().map_err(e)?;
    for name in store.list(prefix).map_err(e)? {
        store.delete(&name).map_err(e)?;
    }
    let purge = commonty_storage::purge::Purge::sign(c.owner(), prefix, seq, c.device_key().as_ref());
    store.put(commonty_storage::purge::NAME, &purge.encode()).map_err(e)
}

// The encrypted files of the deleted repository, removed once. What turns up
// after that was saved on a device that had not heard, so it may be its only
// copy: its records are moved beside the order, where nothing reads them as
// the repository's (those of a renamed one's issues and comments go to it, or
// wait there while it is not known, `carry_waiting`);
// packs and large files stay, named by nothing. Until the name is in use
// again: `making`, a record of theirs that does not read is held apart and
// stops no new repository. Whether anything changed
fn clear_private(c: &mut dyn Storage, key: &str, marks: &BTreeSet<String>, seq: u64, making: bool) -> Result<bool, String> {
    if marks.contains(&format!("made-{seq}")) {
        return Ok(false);
    }
    let under = format!("git/{key}/");
    let cleared = marks.contains(&format!("cleared-{seq}"));
    let talk = format!("{under}{}/", crate::talk::DIR);
    let listed = c.list();
    let apart = held_apart(&listed, key);
    let files: Vec<String> = listed
        .into_iter()
        .map(|l| l.path)
        .filter(|p| p.strip_prefix(&under).is_some_and(|n| !cleared || !(n.starts_with("packs/") || n.starts_with("lfs/"))))
        .filter(|p| p.strip_prefix(&talk).is_none_or(|id| !apart.contains(id)))
        .collect();
    let ids: Vec<String> = files.iter().filter_map(|p| p.strip_prefix(&talk).map(str::to_string)).collect();
    let moved = moved_on(marks);
    let gone = aside(c);
    let found = match moved {
        true => adopt(c, None, &ids, &|c, id| c.get(&format!("{talk}{id}")))?,
        false => Adopted::default(),
    };
    if !making {
        found.all_read()?;
    }
    let known = homes_known(c, &found);
    for path in &files {
        let id = path.strip_prefix(&talk);
        if let Some(home) = id.and_then(|id| found.held.get(id)) {
            // at home already: this is the only copy
            if home != key {
                c.delete(path)?;
            }
            continue;
        }
        if cleared || (moved && id.is_some()) {
            let read = id.and_then(|id| found.unread.get(id)).map_or_else(|| c.get(path), |why| Err(why.clone()));
            let bytes = match read {
                Err(_) if id.is_some_and(|id| gone.contains(id)) => {
                    c.delete(path)?;
                    continue;
                }
                Err(_) if making && id.is_some() => {
                    c.put(&format!("{DELETED}{key}/held/{}", id.unwrap()), b"")?;
                    continue;
                }
                b => b?,
            };
            // not left under the name: a new repository of it would take them
            let to = match id.filter(|id| !known && found.homeless.iter().any(|h| h == id)) {
                Some(id) => format!("wait/{id}"),
                None => format!("left-{seq}/{}", &path[under.len()..]),
            };
            c.put(&format!("{DELETED}{key}/{to}"), &bytes)?;
        }
        c.delete(path)?;
    }
    if !cleared {
        c.put(&format!("{DELETED}{key}/cleared-{seq}"), b"")?;
    }
    Ok(!cleared || !files.is_empty())
}

// Those of a renamed repository's issues and comments that were for none seen
// then, or did not read: to where it is now, or beside the order once it is
// known to be gone, whoever has the name since. Whether any went
fn carry_waiting(c: &mut dyn Storage, key: &str, seq: u64) -> Result<bool, String> {
    let (wait, talk) = (format!("{DELETED}{key}/wait/"), format!("git/{key}/{}/", crate::talk::DIR));
    let listed = c.list();
    let mark = |id: &str| format!("{DELETED}{key}/held/{id}");
    let mut some = false;
    // each one's file, and whether it is still under the name
    let mut at: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for id in held_apart(&listed, key) {
        let path = format!("{talk}{id}");
        // stopped once it had gone from here: only the mark is left. With no copy
        // elsewhere its file is still to come from another device
        if !listed.iter().any(|l| l.path == path) {
            if listed.iter().any(|l| !l.path.contains("/held/") && l.path.ends_with(&format!("/{id}"))) {
                c.delete(&mark(&id))?;
                some = true;
            }
            continue;
        }
        at.insert(id, (path, true));
    }
    at.extend(listed.iter().filter_map(|l| Some((l.path.strip_prefix(&wait)?.to_string(), (l.path.clone(), false)))));
    if at.is_empty() {
        return Ok(some);
    }
    let ids: Vec<String> = at.keys().cloned().collect();
    let found = adopt(c, None, &ids, &|c, id| c.get(&at[id].0))?;
    let known = homes_known(c, &found);
    for (id, (path, apart)) in &at {
        let home = found.held.get(id);
        if home.is_none() {
            let homeless = found.homeless.contains(id);
            if found.unread.contains_key(id) || (!apart && (!known || !homeless)) {
                continue;
            }
            // one let go that does not read stays
            let bytes = match c.get(path) {
                Err(_) if *apart => continue,
                b => b?,
            };
            let to = match homeless && !known {
                true => format!("wait/{id}"),
                false => format!("left-{seq}/{}/{id}", crate::talk::DIR),
            };
            c.put(&format!("{DELETED}{key}/{to}"), &bytes)?;
        }
        // the repository has this name again: the file is where it belongs
        if !(*apart && home.is_some_and(|h| h == key)) {
            c.delete(path)?;
        }
        if *apart {
            c.delete(&mark(id))?;
        }
        some = true;
    }
    if let Err(e) = found.all_read() {
        eprintln!("git {key}: {e}");
    }
    Ok(some)
}

// The number a new repository of this name takes: past a deleted one, whose
// files are cleared away first
fn made_again(c: &mut dyn Storage, repo: &str) -> Result<u64, String> {
    let key = commonty_git_core::name::repo_key(repo);
    let marks = marks(c, &key);
    let seq = number(&marks);
    if seq != 0 && !marks.contains(&format!("made-{seq}")) {
        clear_private(c, &key, &marks, seq, true)?;
        c.put(&format!("{DELETED}{key}/made-{seq}"), b"")?;
    }
    Ok(seq + 1)
}

/// What a delete got to: the boxes that have not removed the public copy, and
/// whether everything this device could do is done
pub struct Deleted {
    pub waiting: usize,
    pub finished: bool,
}

// every file of a repository where it lives, gone (storage keeps its
// history as for any file; boxes stop serving it). The order is written
// before anything is removed: from then the repository is not listed, and
// whatever is left to do is done at a later request
pub fn delete(c: &mut dyn Storage, repo: &str) -> Result<Deleted, String> {
    delete_for(c, repo, None)
}

// `to`: the name it has now
fn delete_for(c: &mut dyn Storage, repo: &str, to: Option<&str>) -> Result<Deleted, String> {
    if let Some(result) = c.delete_repository(repo) { return result.map(|()| Deleted { waiting: 0, finished: true }); }
    let (meta, public) = locate(c, repo);
    let (_, mut m) = meta.ok_or("no such repository")?;
    let key = commonty_git_core::name::repo_key(repo);
    // a public one is ordered private first, as going private is, so no
    // device copies it anywhere from here on
    m.seq += 1;
    if public {
        m.public = false;
        m.time = now();
        m = Fresh::sync(c, m.seq - 1).record(c, m)?;
    }
    let seq = (m.seq / AFTER + 1) * AFTER;
    if let Some(to) = to {
        c.put(&format!("{DELETED}{key}/to-{seq}-{}", commonty_git_core::name::repo_key(to)), b"")?;
    }
    c.put(&format!("{DELETED}{key}/order-{seq}"), b"")?;
    // a purge of its public copy still written down is this one now
    let _ = std::fs::remove_file(purges_dir(c).join(&key));
    Ok(match finish_delete(c, &key) {
        Ok(waiting) => Deleted { waiting, finished: true },
        Err(e) => {
            eprintln!("git {key}: the delete is not finished: {e}");
            Deleted { waiting: not_removed(c, &key).len(), finished: false }
        }
    })
}

// A repository under a new name: its records are signed again for that
// name, in order, each following the new ids of the ones it followed, its
// packs copied, and the old name's files deleted.
pub fn rename(c: &mut dyn Storage, repo: &str, to: &str, fresh: &Fresh) -> Result<Meta, String> {
    if !repo_ok(to.as_bytes()) {
        return Err("a repository is 1 to 100 of A-Z a-z 0-9 . _ -, starting with a letter or digit".into());
    }
    let owner = c.owner();
    let signers = c.signers();
    let signer = c.device_key();
    // a new case for the same name: only its record changes, kept where it is
    if commonty_git_core::name::same_repo(repo, to) {
        let (meta, public) = locate(c, repo);
        let (_, mut m) = meta.ok_or("no such repository")?;
        if public {
            fresh.may_publish(c, Some(&m))?;
        }
        m.repo = to.to_string();
        m.seq += 1;
        m.time = now();
        let m = fresh.record(c, m)?;
        let b = m.encode();
        let mut a = area(c, repo, public);
        a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
        a.done()?;
        return Ok(m);
    }
    if let (Some((_, m)), _) = locate(c, to) {
        return Err(format!("{} is there already", m.repo));
    }
    fresh.none_unseen(c, to)?;
    // read while the old name still has its record
    let secrets = crate::secrets::held(c, repo)?;
    let on_failure = crate::secrets::on_failure(c, repo);
    let (meta, public) = locate(c, repo);
    let (_, mut m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let mut out = talk_for_move(c, repo, public)?;
    // what an earlier move to public left where only the owner reads it
    let private_talk = if public { talk_for_move(c, repo, false)? } else { Vec::new() };
    let was = commonty_git_core::name::repo_key(repo);
    out.retain(|(n, _)| *n != format!("{NAMES}/{}", commonty_git_core::name::repo_key(to)));
    out.push((format!("{NAMES}/{was}"), b"1".to_vec()));
    let mut from = area(c, repo, public);
    let l = Loaded::load(from.as_mut(), &owner, repo, &signers);
    out.extend(checks_for_move(from.as_mut()));
    let mut packs = Vec::new();
    for p in from.packs() {
        packs.push((p.clone(), from.get_pack(&p)?));
    }
    // CI runs where the repository is, signed again for the new name
    let (runs, mut run_objects) = crate::ci::for_move(from.as_mut(), &owner, repo, &signers);
    // releases and caches, signed again for the new name as they are read
    let mut renamed_records = Vec::new();
    for (files, objects) in [
        crate::signed::for_move::<crate::releases::Release>(from.as_mut(), &owner, repo, &signers, to, signer.as_ref())?,
        crate::signed::for_move::<crate::caches::Cache>(from.as_mut(), &owner, repo, &signers, to, signer.as_ref())?,
        crate::signed::for_move::<crate::actions::ActionLock>(from.as_mut(), &owner, repo, &signers, to, signer.as_ref())?,
        crate::signed::for_move::<crate::packages::Package>(from.as_mut(), &owner, repo, &signers, to, signer.as_ref())?,
    ] {
        renamed_records.extend(files);
        run_objects.extend(objects);
    }
    // and those left private when it went public, which stay private
    let (old_private, private_objects) = if public {
        drop(from);
        let mut p = area(c, repo, false);
        crate::ci::for_move(p.as_mut(), &owner, repo, &signers)
    } else {
        drop(from);
        (Vec::new(), BTreeMap::new())
    };
    let mut all: Vec<(Id, TipRecord)> = l.refs.values().flatten().cloned().collect();
    all.sort_by_key(|(_, t)| t.seq);
    let mut moved: BTreeMap<Id, Id> = BTreeMap::new();
    for (old, t) in all {
        let mut n = t.clone();
        n.repo = to.to_string();
        n.prev = t.prev.map(|p| moved.get(&p).copied().unwrap_or(p));
        n.settles = t.settles.iter().map(|s| moved.get(s).copied().unwrap_or(*s)).collect();
        let b = n.sign(signer.as_ref()).encode();
        let id = id_of(&b);
        moved.insert(old, id);
        out.push((format!("tips/{}", hex(&id)), b));
    }
    m.repo = to.to_string();
    m.seq = made_again(c, to)?.max(m.seq + 1);
    m.time = now();
    // the new name's record ordered before anything is written under it
    let m = fresh.record(c, m)?;
    let mb = m.encode();
    let resign = |files: Vec<(String, Vec<u8>)>| -> Vec<(String, Vec<u8>)> {
        files
            .into_iter()
            .filter_map(|(_, b)| crate::record::RunRecord::decode(&b))
            .map(|mut r| {
                r.repo = to.to_string();
                let b = r.sign(signer.as_ref()).encode();
                (format!("ci/{}", hex(&id_of(&b))), b)
            })
            .collect()
    };
    out.extend(resign(runs));
    out.extend(renamed_records);
    // last: from it on the repository is there under the new name, whole
    out.push((format!("meta/{}", hex(&id_of(&mb))), mb));
    let mut private_files = private_talk;
    private_files.extend(resign(old_private));
    let mut named = named_lfs(c, &packs, &targets(&l))?;
    for (oid, size) in std::mem::take(&mut run_objects) {
        named.entry(oid).or_insert(size);
    }
    transfer_lfs(c, &named, (repo, public), (to, public), false)?;
    transfer_lfs(c, &private_objects, (repo, false), (to, false), false)?;
    if !private_files.is_empty() {
        let mut a = area(c, to, false);
        a.put_all(None, &private_files)?;
        a.done()?;
    }
    {
        let mut a = area(c, to, public);
        for (id, bytes) in &packs {
            a.put_all(Some((id, bytes)), &[])?;
        }
        a.put_all(None, &out)?;
        a.done()?;
    }
    crate::secrets::renamed(c, repo, to, secrets)?;
    if on_failure.is_some() {
        crate::secrets::set_on_failure(c, to, on_failure)?;
    }
    delete_for(c, repo, Some(to))?;
    Ok(m)
}

#[cfg(test)]
mod named {
    use super::named_in;
    use std::process::Command;

    fn git(dir: &std::path::Path, args: &[&str], input: Option<&[u8]>) -> Vec<u8> {
        use std::io::Write;
        let mut c = Command::new("git")
            .args(args)
            .current_dir(dir)
            .env("GIT_AUTHOR_NAME", "a").env("GIT_AUTHOR_EMAIL", "a@x").env("GIT_COMMITTER_NAME", "a").env("GIT_COMMITTER_EMAIL", "a@x")
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        c.stdin.take().unwrap().write_all(input.unwrap_or(b"")).unwrap();
        let o = c.wait_with_output().unwrap();
        assert!(o.status.success(), "git {args:?}");
        o.stdout
    }

    // A made-up pack beside the real one is passed over; without the real
    // one the signed tip is not whole, and nothing is named, so nothing moves
    #[test]
    fn a_made_up_pack_is_passed_over_only_while_the_tips_are_whole() {
        let tmp = tempfile::tempdir().unwrap();
        let work = tmp.path().join("w");
        std::fs::create_dir_all(&work).unwrap();
        git(&work, &["init", "-q"], None);
        std::fs::write(work.join("a.txt"), b"hello\n").unwrap();
        git(&work, &["add", "-A"], None);
        git(&work, &["commit", "-q", "-m", "a"], None);
        let tip = String::from_utf8(git(&work, &["rev-parse", "HEAD"], None)).unwrap().trim().to_string();
        let objects = git(&work, &["rev-list", "--objects", "--all"], None);
        let ids: String = String::from_utf8(objects).unwrap().lines().map(|l| format!("{}\n", l.split(' ').next().unwrap())).collect();
        let pack = git(&work, &["pack-objects", "--stdout"], Some(ids.as_bytes()));
        let real = ("r".repeat(64), pack);
        let junk = ("j".repeat(64), b"not a pack".to_vec());
        let scan = tmp.path().join("scan");
        assert!(named_in(&scan, &[junk.clone(), real.clone()], std::slice::from_ref(&tip)).is_ok());
        let e = named_in(&scan, &[junk], std::slice::from_ref(&tip)).unwrap_err();
        assert!(e.contains("nothing was moved"), "{e}");
    }
}

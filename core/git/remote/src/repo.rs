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
    let newest = newest_meta(private.into_iter().chain(public).collect()).filter(|(_, m)| m.seq > gone);
    let public = newest.as_ref().is_some_and(|(_, m)| m.public);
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
        Fresh::with(synced, seen_meta, c.order())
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

    // Whether a record newer than `m` is current: the users service says
    // so, or, for a repository it does not order, every box answered and
    // this device holds a newer one (`held`)
    fn superseded(&self, c: &dyn Storage, m: &Meta, held: u64) -> bool {
        match self.order.clone() {
            Some(o) => self.view(o.as_ref(), &crate::order::repo_hash(&m.owner, &m.repo)).is_ok_and(|(h, _)| h.is_some_and(|h| h.seq > m.seq)),
            None => self.whole(c) && held > m.seq,
        }
    }

    // Clearing or purging the public copy, `m` the private record it is done
    // for: only while the users service, asked now and not what it said
    // before, says that record is the current one. So a device with an old
    // view takes nothing away from a repository made public since, or being
    // made so on another device; no answer, and one that knows no record,
    // clears nothing
    pub fn may_purge(&self, c: &dyn Storage, m: &Meta) -> Result<(), String> {
        if m.public {
            return Err("the repository is public: nothing is purged".into());
        }
        match self.head_now(m)? {
            None if !self.whole(c) => Err(EVERY_BOX.into()),
            None if m.seq < self.seen_meta => Err(refused(Refused::Older)),
            None => Ok(()),
            Some(Some(h)) if !h.public && h.seq == m.seq => Ok(()),
            Some(Some(_)) => Err("the repository's current record is not the private one this device holds: nothing is cleared".into()),
            Some(None) => Err("the users service knows no record of this repository yet: nothing is cleared".into()),
        }
    }

    // A new record of a repository, `m` unsigned and numbered one past the
    // record it follows: numbered past the ordered one too, signed, and
    // ordered before it is written anywhere. Going private is ordered before
    // anything moves, so every device that asks after sees it.
    pub fn record(&self, c: &dyn Storage, m: Meta) -> Result<Meta, String> {
        self.record_noted(c, m, &mut |_| Ok(()))
    }

    // The same, the signed record handed to `note` before it is ordered
    fn record_noted(&self, c: &dyn Storage, mut m: Meta, note: &mut dyn FnMut(&Meta) -> Result<(), String>) -> Result<Meta, String> {
        let signer = c.device_key();
        m.seq = m.seq.max(self.seen_meta + 1);
        let Some(o) = self.order.clone() else {
            if m.public && !self.whole(c) {
                return Err(EVERY_BOX.into());
            }
            let m = m.sign(signer.as_ref());
            note(&m)?;
            return Ok(m);
        };
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        let (head, migrated) = self.view(o.as_ref(), &repo)?;
        if let Some(h) = head {
            m.seq = m.seq.max(h.seq + 1);
        }
        let m = m.sign(signer.as_ref());
        note(&m)?;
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
        self.public_now(m).unwrap_or(false)
    }

    // the same, an error when the users service does not say
    fn public_now(&self, m: &Meta) -> Result<bool, String> {
        Ok(match self.head_now(m)? {
            Some(Some(h)) => h.public && h.meta == id_of(&m.encode()),
            _ => true,
        })
    }

    // What the users service says is current of `m`'s repository, asked now;
    // None where no users service orders records
    fn head_now(&self, m: &Meta) -> Result<Option<Option<Head>>, String> {
        let Some(o) = self.order.clone() else { return Ok(None) };
        let repo = crate::order::repo_hash(&m.owner, &m.repo);
        crate::order::asked(&repo);
        self.views.lock().unwrap_or_else(|e| e.into_inner()).remove(&repo);
        Ok(Some(self.view(o.as_ref(), &repo)?.0))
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
// the next time. The owner's issues, pull requests and comments are carried
// too, each checked to be signed as theirs. Boxes never talk to each
// other: the device carries it. Large files, releases and the like are not
// carried yet. How many files were written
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
    for (id, t) in l.refs.values().flatten() {
        records.push((format!("tips/{}", hex(id)), t.encode()));
    }
    records.retain(|(n, _)| lacking(n));
    if let Some(rid) = m.rid {
        let mut spent = 0;
        for n in p.names(crate::talk::DIR).into_iter().map(|n| format!("{}/{n}", crate::talk::DIR)).filter(|n| lacking(n)) {
            // one box lists it and none gives it: nothing to carry
            let Ok(b) = p.get(&n) else { continue };
            if !crate::talk::written_by(&b, &rid, &owner, &signers) {
                continue;
            }
            spent += b.len() as u64;
            if spent > REPAIR_BYTES {
                break;
            }
            records.push((n, b));
        }
    }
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
        let (recs, acc) = crate::talk::held(c, repo, public, &rid, served, merging.and_then(|m| m.3));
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
        return if public { Ok(m) } else { stay_private(c, repo, m, fresh) };
    }
    // what its owner wrote in issues and pull requests while public, read
    // before anything is ordered: where some of it is missing nothing changed
    let talk = if public { Vec::new() } else { crate::talk::for_move(area(c, repo, true).as_mut(), m.rid, lose_missing, Vec::new())? };
    // the new record, ordered before anything moves: once going private is
    // ordered, no device that asks the users service publishes again
    let mut next = m.clone();
    next.public = public;
    next.seq += 1;
    next.time = now();
    if !public {
        // written down too: closed part way, it goes on at the next look
        let next = fresh.record_noted(c, next, &mut |n| {
            write_going(c, &Going { repo: repo.to_string(), public: Vec::new(), sent: false, private: n.encode(), here: false })
        })?;
        others_done(c, fresh)?;
        return moved(c, repo, was_public, next, lose_missing, talk, fresh);
    }
    // written down before it begins: a change that fails, or that the app
    // was closed in, is finished or undone (`settle`)
    let next = fresh.record_noted(c, next, &mut |n| {
        write_going(c, &Going { repo: repo.to_string(), public: n.encode(), sent: false, private: Vec::new(), here: false })
    });
    let r = next.and_then(|n| moved(c, repo, was_public, n, lose_missing, talk, fresh));
    if let Err(e) = &r {
        match settle(c, repo, fresh) {
            // the boxes took the record after all
            Ok(Some(m)) => return Ok(m),
            Ok(None) => {}
            Err(s) => eprintln!("git {repo}: going public failed ({e}); undone later: {s}"),
        }
    }
    r
}

// comments read from a place, by name (`talk::for_move`)
type Talk = Vec<(String, Vec<u8>)>;

// What a place holds of a repository, checked: its packs, its records, and
// the Git LFS objects they name
struct Contents {
    named: BTreeMap<String, u64>,
    packs: Vec<(String, Vec<u8>)>,
    tips: Vec<(String, Vec<u8>)>,
}

// `lose_missing`, `talk`: as for `talk::for_move`, what was read of the comments
// before the change was ordered
fn contents(c: &mut dyn Storage, repo: &str, was_public: bool, public: bool, lose_missing: bool, talk: Talk) -> Result<Contents, String> {
    let owner = c.owner();
    let signers = c.signers();
    let key = c.device_key();
    let rid = locate(c, repo).0.and_then(|(_, m)| m.rid);
    // what the old place holds, checked
    let mut from = area(c, repo, was_public);
    let l = Loaded::load(from.as_mut(), &owner, repo, &signers);
    let mut packs = Vec::new();
    for p in from.packs() {
        packs.push((p.clone(), from.get_pack(&p)?));
    }
    let mut tips = Vec::new();
    for v in l.refs.values() {
        for (id, t) in v {
            tips.push((format!("tips/{}", hex(id)), t.encode()));
        }
    }
    // going private, CI runs go with it, their logs and artifacts encrypted
    // like the rest; going public they stay private where they are (their
    // artifacts were made for the repository's readers then)
    let (mut runs, mut run_objects) = if was_public && !public {
        let (mut files, objects) = crate::ci::for_move(from.as_mut(), &owner, repo, &signers);
        // and the issues and pull requests, with what was written since,
        // beside those from before it was public
        files.extend(crate::talk::for_move(from.as_mut(), rid, lose_missing, talk)?);
        (files, objects)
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
        for n in from.names("checks") {
            if let Ok(b) = from.get(&format!("checks/{n}")) {
                runs.push((format!("checks/{n}"), b));
            }
        }
        run_objects.extend(ko);
    }
    tips.extend(runs);
    drop(from);
    // Git LFS objects first, one at a time, never whole in memory
    let mut named = named_lfs(c, &packs, &targets(&l))?;
    for (oid, size) in run_objects {
        named.entry(oid).or_insert(size);
    }
    Ok(Contents { named, packs, tips })
}

// Private is ordered: a device that was told "public" before clears private
// copies for as long as that answer stands (`empty_private`). That is waited
// out, and what it did is read, before anything is copied back or cleared
fn others_done(c: &mut dyn Storage, fresh: &Fresh) -> Result<(), String> {
    if fresh.order.is_some() {
        std::thread::sleep(ANSWER_HOLDS);
    }
    c.sync()
}

const CHANGED: &str = "another device changed who can see the repository meanwhile: the private copies stay";

// everything from the one place to the other, `m` the ordered record that
// says so
fn moved(c: &mut dyn Storage, repo: &str, was_public: bool, m: Meta, lose_missing: bool, talk: Talk, fresh: &Fresh) -> Result<Meta, String> {
    let public = m.public;
    let k = contents(c, repo, was_public, public, lose_missing, talk)?;
    let sent = transfer_lfs(c, &k.named, (repo, was_public), (repo, public), lose_missing)?;
    let mb = m.encode();
    let meta = (format!("meta/{}", hex(&id_of(&mb))), mb);
    {
        let mut to = area(c, repo, public);
        for (id, bytes) in &k.packs {
            to.put_all(Some((id, bytes)), &[])?;
        }
        to.put_all(None, &k.tips)?;
    }
    if public {
        // public only once each file was read back whole from the boxes; what
        // was taken away or came to harm meanwhile is sent again, the private
        // copies being still there
        read_back(c, repo, &sent, &k, &m, fresh)?;
        if !fresh.public_now(&m)? {
            return Err(CHANGED.into());
        }
        // from here a box may have the record, whatever it answers
        if let Some(mut g) = read_going(&going_at(c, repo))? {
            g.sent = true;
            write_going(c, &g)?;
        }
        area(c, repo, true).put_all(None, &[meta])?;
        // and still there now that every device's look finds the new record
        if !listed_public(c, repo, &sent, &k) {
            read_back(c, repo, &sent, &k, &m, fresh)?;
        }
        match empty_private(c, repo, &k, &m, fresh) {
            Ok(()) => going_done(c, repo),
            Err(e) if e == CHANGED => return Err(e),
            Err(e) => eprintln!("git {repo}: public; its private copies are not all gone yet: {e}"),
        }
        return Ok(m);
    }
    {
        let mut to = area(c, repo, false);
        to.put_all(None, std::slice::from_ref(&meta))?;
        to.done()?;
    }
    // private from here for everyone, the newer record left on the boxes
    // saying so; its files there go once the private copy is on the boxes, so
    // another device reads them in the one place or the other
    area(c, repo, true).put_all(None, &[meta])?;
    clear_public(c, repo, &m, fresh);
    Ok(m)
}

// The public files of a repository that is private and whole on this device,
// cleared now or, written down, at a look after a sync
fn clear_public(c: &mut dyn Storage, repo: &str, m: &Meta, fresh: &Fresh) {
    let waits = write_going(c, &Going { repo: repo.to_string(), public: Vec::new(), sent: false, private: m.encode(), here: true });
    purge_noted(c, repo, m);
    match waits.and_then(|()| clean_public(c, repo, m, fresh)) {
        Ok(true) => going_done(c, repo),
        Ok(false) => {}
        Err(e) => eprintln!("git {repo}: private; its public files are not all gone yet: {e}"),
    }
}

// Whether the private copy is on the boxes and not only on this device
fn private_there(c: &mut dyn Storage, repo: &str) -> bool {
    let private = format!("git/{}/", commonty_git_core::name::repo_key(repo));
    if c.on_boxes(&private) {
        return true;
    }
    if let Err(e) = c.sync() {
        eprintln!("git {repo}: not synced: {e}");
    }
    c.on_boxes(&private)
}

/// Whether a private repository's files are still read where they were in the
/// clear: its private copy, made on another device, has not come here yet
pub fn read_in_public(c: &mut dyn Storage, repo: &str) -> bool {
    let (Some((id, m)), public) = locate(c, repo) else { return false };
    public || (!m.public && !Private::new(c, repo).names("meta").contains(&hex(&id)) && Public::of(c, repo).names("meta").contains(&hex(&id)))
}

/// Whether a change of who can see a repository waits to be finished; one
/// that cannot be read may
pub fn changing(c: &dyn Storage) -> bool {
    match std::fs::read_dir(c.dir().join("git-moves")) {
        Ok(mut d) => d.next().is_some(),
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

// Storage's copy of what went public, deleted as a file is: what was copied
// and nothing beside it (an upload whose push has not come yet stays). The
// packs last, so one cut short is still read
fn empty_private(c: &mut dyn Storage, repo: &str, k: &Contents, m: &Meta, fresh: &Fresh) -> Result<(), String> {
    let mut asked: Option<Asked> = None;
    let names: Vec<String> = k.named.keys().map(|o| format!("lfs/{o}")).chain(k.tips.iter().map(|(n, _)| n.clone())).chain(k.packs.iter().map(|(id, _)| format!("packs/{id}.pack"))).collect();
    // an object never stored, or a record signed anew on its way, is not here
    let dirs: BTreeSet<&str> = names.iter().filter_map(|n| n.split_once('/')).map(|(d, _)| d).collect();
    let held: BTreeSet<String> = {
        let mut a = area(c, repo, false);
        dirs.into_iter().flat_map(|d| a.names(d).into_iter().map(move |n| format!("{d}/{n}"))).collect()
    };
    for n in names.into_iter().filter(|n| held.contains(n)) {
        if asked.as_ref().is_none_or(Asked::old) {
            let at = Asked::now();
            if !fresh.public_now(m)? {
                return Err(CHANGED.into());
            }
            asked = Some(at);
        }
        area(c, repo, false).delete(&n)?;
    }
    area(c, repo, false).done()
}

// A repository on its way to public, written down in the device's folder
// (`git-moves/<repo key>`) before the users service is asked to order its
// record, and gone once it is public or private again
#[derive(serde::Serialize, serde::Deserialize)]
struct Going {
    repo: String,
    // the signed record that says public; none where another device's change
    // is taken back
    public: Vec<u8>,
    // whether a box may have it
    sent: bool,
    // the signed record that says private or takes it back, before it is
    // ordered
    private: Vec<u8>,
    // private, and whole on this device: only the public files wait to go
    #[serde(default)]
    here: bool,
}

fn going_at(c: &dyn Storage, repo: &str) -> std::path::PathBuf {
    c.dir().join("git-moves").join(commonty_git_core::name::repo_key(repo))
}

fn write_going(c: &dyn Storage, g: &Going) -> Result<(), String> {
    let at = going_at(c, &g.repo);
    std::fs::create_dir_all(at.parent().unwrap()).map_err(|e| e.to_string())?;
    let bytes = serde_json::to_vec(g).map_err(|e| e.to_string())?;
    commonty_storage::kept::write(&at, &bytes).map_err(|e| format!("{}: {e}", at.display()))
}

fn read_going(at: &Path) -> Result<Option<Going>, String> {
    let read = |b: Vec<u8>| serde_json::from_slice(&b).map_err(|e| format!("{}: {e}", at.display()));
    commonty_storage::kept::read(at).map_err(|e| format!("{}: {e}", at.display()))?.map(read).transpose()
}

fn going_done(c: &dyn Storage, repo: &str) {
    let _ = std::fs::remove_file(going_at(c, repo));
}

// A change to public that did not come to its end, finished if the boxes
// have its record (that record), else undone: a new private record ordered
// first, then what was sent cleared. The private copies are all there until
// the record is
fn settle(c: &mut dyn Storage, repo: &str, fresh: &Fresh) -> Result<Option<Meta>, String> {
    let Some(g) = read_going(&going_at(c, repo))? else { return Ok(None) };
    let Some((_, m)) = locate(c, repo).0 else {
        if fresh.whole(c) {
            going_done(c, repo);
        }
        return Ok(None);
    };
    if g.here {
        // public again since, or private by a later record: that one's to do
        if !m.public && Some(id_of(&m.encode())) == Some(id_of(&g.private)) && !clean_public(c, repo, &m, fresh)? {
            return Ok(None);
        }
        going_done(c, repo);
        return Ok(None);
    }
    let ours = Meta::decode(&g.public);
    if let Some(ours) = &ours {
        if m.public && m.seq >= ours.seq {
            let mut k = contents(c, repo, false, true, false, Vec::new())?;
            let held: BTreeSet<String> = area(c, repo, false).lfs_objects().into_iter().collect();
            k.named.retain(|o, _| held.contains(o));
            // each was read back before the record was sent; one the boxes
            // have no more leaves the private copies as they are
            if listed_public(c, repo, &k.named, &k) {
                match empty_private(c, repo, &k, &m, fresh) {
                    Err(e) if e != CHANGED => {
                        eprintln!("git {repo}: public; its private copies are not all gone yet: {e}");
                        return Ok(Some(m));
                    }
                    _ => {}
                }
            }
            going_done(c, repo);
            return Ok(Some(m));
        }
        // private again since
        if m.seq > ours.seq {
            going_done(c, repo);
            return Ok(None);
        }
    }
    if g.sent && !(fresh.whole(c) && lists(c, repo)) {
        return Err("a box that does not answer may have its record".into());
    }
    let head = fresh.head_now(&m)?;
    let id = |b: &[u8]| (!b.is_empty()).then(|| id_of(b));
    match head {
        Some(Some(h)) if Some(h.meta) == id(&g.private) => {
            let back = Meta::decode(&g.private).ok_or("the record that takes it back does not read")?;
            private_now(c, repo, &back, fresh)?;
        }
        Some(Some(h)) if Some(h.meta) == id(&g.public) => take_back(c, repo, &m, g, fresh).map(|_| ())?,
        None if ours.is_some() => take_back(c, repo, &m, g, fresh).map(|_| ())?,
        // never ordered, or another device changed it since
        _ => {
            going_done(c, repo);
            clean_public(c, repo, &m, fresh)?;
        }
    }
    Ok(None)
}

// whether every box says what it holds of the public copy
fn lists(c: &dyn Storage, repo: &str) -> bool {
    let p = Public::of(c, repo);
    p.stores.iter().all(|s| s.list(p.base()).is_ok())
}

// a new private record over the one that said public, `m` the private one the
// boxes have, and then what was sent cleared
fn take_back(c: &mut dyn Storage, repo: &str, m: &Meta, mut g: Going, fresh: &Fresh) -> Result<Meta, String> {
    let mut next = m.clone();
    if let Some(p) = Meta::decode(&g.public) {
        next.seq = next.seq.max(p.seq);
    }
    next.seq += 1;
    next.time = now();
    let next = fresh.record_noted(c, next, &mut |n| {
        g.private = n.encode();
        write_going(c, &g)
    })?;
    private_now(c, repo, &next, fresh)?;
    Ok(next)
}

// `m`, ordered and private, is what the repository is from here
fn private_now(c: &mut dyn Storage, repo: &str, m: &Meta, fresh: &Fresh) -> Result<(), String> {
    others_done(c, fresh)?;
    // it went public after all, and private copies may be gone: all of it
    // comes back, as from any public repository
    if locate(c, repo).1 {
        return moved(c, repo, true, m.clone(), false, Vec::new(), fresh).map(|_| ());
    }
    let b = m.encode();
    let mut a = area(c, repo, false);
    a.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
    // nothing is cleared before the boxes have it; the next look goes on
    a.done()?;
    drop(a);
    clear_public(c, repo, m, fresh);
    Ok(())
}

// Private chosen for a repository the boxes say is private, `m`. The users
// service may have a later record no box has: a change to public that never
// came through, here or on another device. It is taken back, so what it sent
// is cleared
fn stay_private(c: &mut dyn Storage, repo: &str, m: Meta, fresh: &Fresh) -> Result<Meta, String> {
    if let Err(e) = settle(c, repo, fresh) {
        eprintln!("git {repo}: {e}");
    }
    let m = locate(c, repo).0.map_or(m, |(_, m)| m);
    match fresh.head_now(&m) {
        Ok(Some(Some(h))) if h.seq > m.seq => {
            if !(fresh.whole(c) && lists(c, repo)) {
                return Err("a box that does not answer may hold this repository's public files: it goes private once every box answers".into());
            }
            take_back(c, repo, &m, Going { repo: repo.to_string(), public: Vec::new(), sent: false, private: Vec::new(), here: false }, fresh)
        }
        Ok(_) => clean_public(c, repo, &m, fresh).map(|_| m),
        // nothing said, and nothing in the clear: as it was
        Err(_) if left_public(c, repo).is_empty() => Ok(m),
        Err(e) => Err(e),
    }
}

// Every change to public that did not come to its end, tried again. A change
// holds the device's client from its first step to its last, so none is under
// way here now
fn settle_all(c: &mut dyn Storage, seen: &dyn Fn(&str) -> Result<u64, String>) {
    if c.renews() {
        return;
    }
    let dir = match std::fs::read_dir(c.dir().join("git-moves")) {
        Ok(d) => d,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => return eprintln!("git: which changes to public wait is not read: {e}"),
    };
    for at in dir.flatten().map(|e| e.path()).filter(|p| p.is_file()) {
        let r = read_going(&at).and_then(|g| {
            // kept where this device would write it, so it is found again
            let Some(g) = g.filter(|g| going_at(c, &g.repo) == at) else { return Ok(()) };
            let fresh = Fresh::with(reached_all(c), seen(&g.repo)?, crate::order::get(&c.owner()));
            settle(c, &g.repo, &fresh).map(|_| ()).map_err(|e| format!("{}: {e}", g.repo))
        });
        if let Err(e) = r {
            eprintln!("git: a change to public waits to be finished or undone: {e}");
        }
    }
}

// Every file of a repository going public, read back whole from the boxes;
// those that are not there are sent again, twice at most
fn read_back(c: &mut dyn Storage, repo: &str, lfs: &BTreeMap<String, u64>, k: &Contents, m: &Meta, fresh: &Fresh) -> Result<(), String> {
    let (packs, tips) = (&k.packs, &k.tips);
    for round in 0.. {
        let mut p = Public::of(c, repo);
        let mut why = String::new();
        let mut there = |r: Result<(), String>| r.map_err(|e| why = e).is_ok();
        let lfs: BTreeMap<String, u64> = lfs.iter().filter(|(oid, size)| !there(p.lfs_whole(oid, **size))).map(|(o, s)| (o.clone(), *s)).collect();
        let packs: Vec<_> = packs.iter().filter(|(id, _)| !there(p.get_pack(id).map(|_| ()))).collect();
        let names: Vec<String> = tips.iter().map(|(n, _)| n.clone()).collect();
        let tips: Vec<_> = p.get_many(&names).into_iter().zip(tips).filter_map(|(r, t)| (!there(r.map(|_| ()))).then(|| t.clone())).collect();
        if lfs.is_empty() && packs.is_empty() && tips.is_empty() {
            return Ok(());
        }
        if round == 2 {
            return Err(format!("the boxes do not give back whole what was sent ({why}): the private copies stay"));
        }
        // nothing more in the clear once it is private again
        if !fresh.public_now(m)? {
            return Err(CHANGED.into());
        }
        for (id, bytes) in packs {
            p.put_all(Some((id, bytes)), &[])?;
        }
        p.put_all(None, &tips)?;
        drop(p);
        transfer_lfs(c, &lfs, (repo, false), (repo, true), false)?;
    }
    unreachable!()
}

// whether the boxes list every file of it
fn listed_public(c: &dyn Storage, repo: &str, lfs: &BTreeMap<String, u64>, k: &Contents) -> bool {
    let (packs, tips) = (&k.packs, &k.tips);
    let mut p = Public::of(c, repo);
    let (objects, held): (BTreeSet<String>, BTreeSet<String>) = (p.lfs_objects().into_iter().collect(), p.packs().into_iter().collect());
    let dirs: BTreeSet<&str> = tips.iter().filter_map(|(n, _)| n.split_once('/')).map(|(d, _)| d).collect();
    let names: BTreeSet<String> = dirs.into_iter().flat_map(|d| p.names(d).into_iter().map(move |n| format!("{d}/{n}"))).collect();
    lfs.keys().all(|o| objects.contains(o)) && packs.iter().all(|(id, _)| held.contains(id)) && tips.iter().all(|(n, _)| names.contains(n))
}

// how long the users service's answer stands while files are cleared
const ANSWER_HOLDS: std::time::Duration = std::time::Duration::from_secs(2);

// When the users service was asked. A device that slept since has an old
// answer though its own clock of running time stood still: the clock on the
// wall counts too, and one that was set meanwhile makes the answer old
struct Asked {
    awake: std::time::Instant,
    wall: std::time::SystemTime,
}

impl Asked {
    fn now() -> Asked {
        Asked { awake: std::time::Instant::now(), wall: std::time::SystemTime::now() }
    }
    fn old(&self) -> bool {
        old_by(self.awake.elapsed(), self.wall.elapsed().ok())
    }
}

// `wall`: None when the wall clock says it was asked later than now
fn old_by(awake: std::time::Duration, wall: Option<std::time::Duration>) -> bool {
    let off = std::time::Duration::from_secs(1);
    awake > ANSWER_HOLDS || wall.is_none_or(|w| w > ANSWER_HOLDS || w + off < awake)
}

// the names of the public files the boxes list, but for its record
fn left_public(c: &dyn Storage, repo: &str) -> Vec<String> {
    let mut p = Public::of(c, repo);
    ["packs", "lfs", "tips", "ci", "releases", "caches", "checks", "actions", "packages"]
        .iter()
        .flat_map(|d| p.names(d).into_iter().map(move |n| format!("{d}/{n}")))
        .collect()
}

// A private repository's public copy a box kept while it was away goes
// now, and every box purges it, retained versions too: a purge a box missed,
// or one cut short, is done now. Going private again runs it; so does the
// app's look at the repository.
//
// Asked first, then cleared: only while the users service says this private
// record is the current one (`Fresh::may_purge`). Another device making the
// repository public sends its files before the record that says so. And only
// once the private copy is on the boxes: until then the public one may be all
// another device can read. Whether it is all done.
pub fn clean_public(c: &mut dyn Storage, repo: &str, m: &Meta, fresh: &Fresh) -> Result<bool, String> {
    let b = m.encode();
    // what there is, listed before the question: nothing sent after the
    // answer is among it
    let leftover = left_public(c, repo);
    if !leftover.is_empty() && !private_there(c, repo) {
        eprintln!("git {repo}: the private copy is not on the boxes yet: the public files go when it is");
        return Ok(false);
    }
    let mut asked = Asked::now();
    if let Err(e) = fresh.may_purge(c, m) {
        eprintln!("git {repo}: the public copy is not cleared now: {e}");
        return Ok(false);
    }
    if !leftover.is_empty() {
        let mut p = Public::of(c, repo);
        p.put_all(None, &[(format!("meta/{}", hex(&id_of(&b))), b)])?;
        for n in leftover {
            // many files take a while, and the answer grows old
            if asked.old() {
                asked = Asked::now();
                if let Err(e) = fresh.may_purge(c, m) {
                    eprintln!("git {repo}: the rest of the public copy is not cleared now: {e}");
                    return Ok(false);
                }
            }
            p.delete(&n)?;
        }
    }
    purge_public(c, repo, m, fresh.seen_meta);
    Ok(true)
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
    // a history purge's versions: (name under git/pub/<repo>/, digest)
    #[serde(default)]
    drops: Vec<(String, String)>,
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
    commonty_storage::kept::write(&at, &serde_json::to_vec(p).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}

// The purge is written down, and goes once the users service, asked right
// before, says `m` is the current record (or, for a repository it does not
// order, every box answered). `seen`: the newest record number this device
// has seen of the repository
fn purge_public(c: &mut dyn Storage, repo: &str, m: &Meta, seen: u64) {
    if let Some(p) = purge_noted(c, repo, m) {
        try_purge(c, p, seen);
    }
}

// that purge, written down; none where a later one is, or the record says
// public
fn purge_noted(c: &dyn Storage, repo: &str, m: &Meta) -> Option<Pending> {
    if m.public {
        return None;
    }
    let at = purges_dir(c).join(commonty_git_core::name::repo_key(repo));
    let held: Option<Pending> = std::fs::read(&at).ok().and_then(|b| serde_json::from_slice(&b).ok());
    if held.as_ref().is_some_and(|h| h.seq > m.seq) {
        return None;
    }
    let p = match held {
        Some(h) if h.seq == m.seq => h,
        _ => Pending { repo: repo.to_string(), seq: m.seq, done: BTreeSet::new(), history: false, drops: Vec::new() },
    };
    if let Err(e) = write_pending(c, &p) {
        eprintln!("git {repo}: the public copy's purge not written down ({e}): going private again purges it");
    }
    Some(p)
}

// what the owner's devices wrote on the public copy and the private one lacks
fn late_comments(c: &mut dyn Storage, repo: &str, m: &Meta) -> Result<(), String> {
    let Some(rid) = m.rid else { return Ok(()) };
    let (owner, signers) = (c.owner(), c.signers());
    let had: BTreeSet<String> = area(c, repo, false).names(crate::talk::DIR).into_iter().collect();
    let mut p = Public::of(c, repo);
    let names: Vec<String> = p.names(crate::talk::DIR).into_iter().filter(|n| !had.contains(n)).map(|n| format!("{}/{n}", crate::talk::DIR)).collect();
    let got = p.get_many(&names);
    drop(p);
    let late: Vec<_> = names.into_iter().zip(got).filter_map(|(n, b)| Some((n, b.ok()?))).filter(|(_, b)| crate::talk::written_by(b, &rid, &owner, &signers)).collect();
    if late.is_empty() {
        return Ok(());
    }
    let mut a = area(c, repo, false);
    a.put_all(None, &late)?;
    a.done()
}

// one written-down purge, tried now; `seen` as for `purge_public`
fn try_purge(c: &mut dyn Storage, p: Pending, seen: u64) {
    if p.history {
        return try_history(c, p, seen);
    }
    let repo = p.repo.clone();
    let at = pending_at(c, &p);
    let Some((_, m)) = locate(c, &repo).0 else { return };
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
    if let Err(e) = fresh.may_purge(c, &m) {
        eprintln!("git {repo}: the public copy's purge waits: {e}");
        return;
    }
    // a comment that came to a box since the change read them: on the boxes in
    // private, as all the rest, before the public one goes
    if let Err(e) = late_comments(c, &repo, &m) {
        eprintln!("git {repo}: the public copy's purge waits for its comments: {e}");
        return;
    }
    if !private_there(c, &repo) {
        eprintln!("git {repo}: the private copy is not on the boxes yet: the public copy is purged when it is");
        return;
    }
    let prefix = format!("git/pub/{}/", commonty_git_core::name::repo_key(&repo));
    // asked last: getting the private copy to the boxes may take long
    if let Err(e) = fresh.may_purge(c, &m) {
        eprintln!("git {repo}: the public copy's purge waits: {e}");
        return;
    }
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
        let p = Pending { repo: repo.to_string(), seq: 0, done: BTreeSet::new(), history: true, drops: part.to_vec() };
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
        let r = match c.store(*place) {
            Some(s) => s.put(commonty_storage::purge::NAME, purge).map_err(|e| e.to_string()),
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
    settle_all(c, seen);
    let held: Vec<Pending> = [purges_dir(c), purges_dir(c).join("history")]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|d| d.flatten())
        .filter(|e| e.path().is_file())
        .filter_map(|e| Some((e.path(), serde_json::from_slice::<Pending>(&std::fs::read(e.path()).ok()?).ok()?)))
        .filter_map(|(at, p)| {
            // kept where this device would write it, so it is found again
            let want = pending_at(c, &p);
            // half of a write by an earlier version
            if at != want && at == want.with_extension("new") {
                return None;
            }
            (at == want || std::fs::rename(&at, &want).is_ok()).then_some(p)
        })
        .collect();
    for p in held {
        match seen(&p.repo) {
            Ok(s) => try_purge(c, p, s),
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
// stops the move, which leaves everything where it was. Says which are there.
fn transfer_lfs(
    c: &mut dyn Storage,
    named: &BTreeMap<String, u64>,
    from: (&str, bool),
    to: (&str, bool),
    lose_missing: bool,
) -> Result<BTreeMap<String, u64>, String> {
    let mut moved = BTreeMap::new();
    if named.is_empty() || from == to {
        return Ok(moved);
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
            // a device that cleared it and has not said so yet clears the
            // older one
            c.keep(&format!("git/{}/lfs/{oid}", commonty_git_core::name::repo_key(to.0)))?;
            moved.insert(oid.clone(), *size);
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
        moved.insert(oid.clone(), *size);
    }
    if !missing.is_empty() {
        return Err(format!(
            "no box gives back {} Git LFS object(s): {}. The repository stays public; push them again from a clone that has them (git lfs push --all), or go private with --lose-missing without them",
            missing.len(),
            missing.join(", ")
        ));
    }
    Ok(moved)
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
    // a later record is its manager's to write, and whoever writes there
    // opens the first issue
    if c.people().is_some() {
        m.rid = Some(crate::talk::new_rid()?);
    }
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
// once its encrypted files are removed and `made-<number>` once the name is
// in use again. The highest order counts. Not a repository's name.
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
        match finish_delete(c, &key, None) {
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
//
// `moved`: the repository lives on under another name (its id, and the names
// of the comments it has there): what others of its owner's devices wrote
// under this one since is set aside before it goes, for `take_in_talk`
fn finish_delete(c: &mut dyn Storage, key: &str, moved: Option<(&[u8; 16], &BTreeSet<String>)>) -> Result<usize, String> {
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
            if let (Some((rid, had)), Some(store)) = (moved, c.store(*place).cloned()) {
                let (owner, signers) = (c.owner(), c.signers());
                let mut on = Public::at(vec![store], &prefix);
                for n in on.names(crate::talk::DIR).into_iter().filter(|n| !had.contains(n)) {
                    let Ok(b) = on.get(&format!("{}/{n}", crate::talk::DIR)) else { continue };
                    if crate::talk::written_by(&b, rid, &owner, &signers) {
                        c.put(&format!("{under}left-{seq}/public/{}/{n}", crate::talk::DIR), &b)?;
                        changed = true;
                    }
                }
            }
            let removed = match c.store(*place) {
                Some(store) => remove_from(c, store.as_ref(), &prefix, seq),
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
    changed |= clear_private(c, key, &marks, seq, moved.map(|m| m.1))?;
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
// the repository's; packs and large files stay, named by nothing. Until the
// name is in use again. Whether anything changed
fn clear_private(c: &mut dyn Storage, key: &str, marks: &BTreeSet<String>, seq: u64, moved: Option<&BTreeSet<String>>) -> Result<bool, String> {
    if marks.contains(&format!("made-{seq}")) {
        return Ok(false);
    }
    let under = format!("git/{key}/");
    let cleared = marks.contains(&format!("cleared-{seq}"));
    let files: Vec<String> = c
        .list()
        .into_iter()
        .map(|l| l.path)
        .filter(|p| p.strip_prefix(&under).is_some_and(|n| !cleared || !(n.starts_with("packs/") || n.starts_with("lfs/"))))
        .collect();
    for path in &files {
        // written while it got its new name
        let late = || path[under.len()..].strip_prefix(crate::talk::DIR).and_then(|n| n.strip_prefix('/')).is_some_and(|n| moved.is_some_and(|had| !had.contains(n)));
        if cleared || late() {
            let bytes = c.get(path)?;
            c.put(&format!("{DELETED}{key}/left-{seq}/{}", &path[under.len()..]), &bytes)?;
        }
        c.delete(path)?;
    }
    if !cleared {
        c.put(&format!("{DELETED}{key}/cleared-{seq}"), b"")?;
    }
    Ok(!cleared || !files.is_empty())
}

// The number a new repository of this name takes: past a deleted one, whose
// files are cleared away first
fn made_again(c: &mut dyn Storage, repo: &str) -> Result<u64, String> {
    let key = commonty_git_core::name::repo_key(repo);
    let marks = marks(c, &key);
    let seq = number(&marks);
    if seq != 0 && !marks.contains(&format!("made-{seq}")) {
        clear_private(c, &key, &marks, seq, None)?;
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
    delete_as(c, repo, None)
}

// `moved` as for finish_delete
fn delete_as(c: &mut dyn Storage, repo: &str, moved: Option<(&[u8; 16], &BTreeSet<String>)>) -> Result<Deleted, String> {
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
    c.put(&format!("{DELETED}{key}/order-{seq}"), b"")?;
    // a purge of its public copy still written down is this one now
    let _ = std::fs::remove_file(purges_dir(c).join(&key));
    Ok(match finish_delete(c, &key, moved) {
        Ok(waiting) => Deleted { waiting, finished: true },
        Err(e) => {
            eprintln!("git {key}: the delete is not finished: {e}");
            Deleted { waiting: not_removed(c, &key).len(), finished: false }
        }
    })
}

// Whether `there` is the repository `repo` under the new name a rename of it
// gave before it stopped: the same id, settings, branches and tags, each as it
// was pushed then, and nothing changed under both names since
fn stopped_between(c: &mut dyn Storage, repo: &str, there: &Meta) -> Result<bool, String> {
    let (Some((_, m)), public) = locate(c, repo) else { return Ok(false) };
    let settings = |m: &Meta| (m.username.clone(), m.public, m.description.clone(), m.topics.clone(), m.default_branch.clone(), m.rid, m.fork_of.clone());
    if m.rid.is_none() || settings(&m) != settings(there) {
        return Ok(false);
    }
    let (owner, signers, to) = (c.owner(), c.signers(), there.repo.as_str());
    let tips = |c: &mut dyn Storage, name: &str| -> BTreeSet<(String, u64, u64, Option<String>)> {
        let l = Loaded::load(area(c, name, public).as_mut(), &owner, name, &signers);
        l.refs.into_values().flatten().map(|(_, t)| (t.refname, t.seq, t.time, t.target)).collect()
    };
    if tips(c, repo) != tips(c, to) {
        return Ok(false);
    }
    let differ = crate::signed::differ::<crate::releases::Release>(c, repo, to, public)
        || crate::signed::differ::<crate::caches::Cache>(c, repo, to, public)
        || crate::signed::differ::<crate::actions::ActionLock>(c, repo, to, public)
        || crate::signed::differ::<crate::packages::Package>(c, repo, to, public);
    if differ || crate::secrets::differ(&crate::secrets::held(c, repo)?, &crate::secrets::held(c, to)?) {
        return Ok(false);
    }
    let (a, b) = (crate::secrets::on_failure(c, repo), crate::secrets::on_failure(c, to));
    Ok(a.is_none() || b.is_none() || a == b)
}

// A repository under a new name: its records are signed again for that
// name, in order, each following the new ids of the ones it followed, its
// packs copied, and the old name's files deleted.
pub fn rename(c: &mut dyn Storage, repo: &str, to: &str, fresh: &Fresh) -> Result<Meta, String> {
    rename_with(c, repo, to, fresh, false)
}

// `lose_missing`: without the comments no box gives back (talk::for_move)
pub fn rename_with(c: &mut dyn Storage, repo: &str, to: &str, fresh: &Fresh, lose_missing: bool) -> Result<Meta, String> {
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
    // there already: another repository, or this one, whose rename stopped
    // before its old name went and is finished now
    let there = locate(c, to).0.map(|(_, m)| m);
    if let Some(m) = &there {
        if !stopped_between(c, repo, m)? {
            return Err(format!("{} is there already", m.repo));
        }
    } else {
        fresh.none_unseen(c, to)?;
    }
    let to = there.as_ref().map_or(to, |m| m.repo.as_str());
    // known by its id under both names, should this stop between them
    // one that has no id until now has no comments either
    let id = locate(c, repo).0.and_then(|(_, m)| m.rid);
    crate::talk::ensure_rid(c, repo, fresh)?;
    // read while the old name still has its record
    let secrets = crate::secrets::held(c, repo)?;
    let on_failure = crate::secrets::on_failure(c, repo);
    let (meta, public) = locate(c, repo);
    let (_, mut m) = meta.ok_or("no such repository")?;
    if public {
        fresh.may_publish(c, Some(&m))?;
    }
    let mut from = area(c, repo, public);
    let l = Loaded::load(from.as_mut(), &owner, repo, &signers);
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
    // issues, pull requests and comments
    renamed_records.extend(crate::talk::for_move(from.as_mut(), id, lose_missing, Vec::new())?);
    // and what was left private when it went public, which stays private
    let (old_private, private_objects, private_talk) = if public {
        drop(from);
        let mut p = area(c, repo, false);
        let (files, objects) = crate::ci::for_move(p.as_mut(), &owner, repo, &signers);
        (files, objects, crate::talk::for_move(p.as_mut(), id, lose_missing, Vec::new())?)
    } else {
        drop(from);
        (Vec::new(), BTreeMap::new(), Vec::new())
    };
    let mut all: Vec<(Id, TipRecord)> = l.refs.values().flatten().cloned().collect();
    all.sort_by_key(|(_, t)| t.seq);
    let mut moved: BTreeMap<Id, Id> = BTreeMap::new();
    let mut out = Vec::new();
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
    let m = if let Some(m) = &there {
        // its branches, tags and record are there: written again they would
        // stand beside themselves. Packs too, but for what is missing
        out.clear();
        let held = area(c, to, public).packs();
        packs.retain(|(id, _)| !held.contains(id));
        m.clone()
    } else {
        m.repo = to.to_string();
        m.seq = made_again(c, to)?.max(m.seq + 1);
        m.time = now();
        // the new name's record ordered before anything is written under it
        let m = fresh.record(c, m)?;
        let mb = m.encode();
        out.push((format!("meta/{}", hex(&id_of(&mb))), mb));
        m
    };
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
    let mut kept_private = resign(old_private);
    kept_private.extend(private_talk);
    let mut named = named_lfs(c, &packs, &targets(&l))?;
    for (oid, size) in std::mem::take(&mut run_objects) {
        named.entry(oid).or_insert(size);
    }
    transfer_lfs(c, &named, (repo, public), (to, public), false)?;
    transfer_lfs(c, &private_objects, (repo, false), (to, false), false)?;
    {
        let mut a = area(c, to, public);
        for (id, bytes) in &packs {
            a.put_all(Some((id, bytes)), &[])?;
        }
        a.put_all(None, &out)?;
        a.done()?;
    }
    if !kept_private.is_empty() {
        let mut a = area(c, to, false);
        a.put_all(None, &kept_private)?;
        a.done()?;
    }
    crate::secrets::renamed(c, repo, to, secrets)?;
    if on_failure.is_some() {
        crate::secrets::set_on_failure(c, to, on_failure)?;
    }
    let had = [true, false].iter().flat_map(|p| area(c, to, *p).names(crate::talk::DIR)).collect();
    let rid = m.rid.unwrap_or_default();
    delete_as(c, repo, Some((&rid, &had)))?;
    // the repository has its new name now, whatever comes of this: a look at
    // it does the same
    if let Err(e) = take_in_talk(c, &m) {
        eprintln!("git {to}: what was written under its old name is not taken in yet: {e}");
    }
    Ok(m)
}

// Issues, pull requests and comments a device of the owner wrote under a name
// the repository no longer has (offline, or while it was renamed) were set
// aside when that name was cleared (`clear_private`). They are signed for
// its id: taken in here, and theirs alone. What was written in private stays
// private, though the repository is public now. How many
pub fn take_in_talk(c: &mut dyn Storage, m: &Meta) -> Result<usize, String> {
    let Some(rid) = m.rid else { return Ok(0) };
    let (owner, signers) = (c.owner(), c.signers());
    let aside: Vec<String> = c
        .list()
        .into_iter()
        .map(|l| l.path)
        .filter(|p| p.strip_prefix(DELETED).is_some_and(|n| n.contains("/left-") && n.rsplit('/').nth(1) == Some(crate::talk::DIR)))
        .collect();
    let mut mine = Vec::new();
    for path in aside {
        let b = c.get(&path)?;
        if crate::talk::written_by(&b, &rid, &owner, &signers) {
            mine.push((path, b));
        }
    }
    if mine.is_empty() {
        return Ok(0);
    }
    for public in [false, true] {
        let records: Vec<_> = mine
            .iter()
            .filter(|(p, _)| (m.public && p.contains("/public/")) == public)
            .map(|(_, b)| (format!("{}/{}", crate::talk::DIR, hex(&id_of(b))), b.clone()))
            .collect();
        if !records.is_empty() {
            let mut a = area(c, &m.repo, public);
            a.put_all(None, &records)?;
            a.done()?;
        }
    }
    // it is where it belongs: the copy aside goes
    for (path, _) in &mine {
        c.delete(path)?;
    }
    c.sync()?;
    Ok(mine.len())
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

    // A laptop that slept: its own running time stood still, the wall clock
    // did not; and one whose clock was set back
    #[test]
    fn an_answer_is_old_after_a_sleep_or_a_jump_of_the_clock() {
        let ms = std::time::Duration::from_millis;
        assert!(!super::old_by(ms(500), Some(ms(500))));
        assert!(super::old_by(ms(2001), Some(ms(2001))));
        assert!(super::old_by(ms(100), Some(ms(3_600_000))));
        assert!(super::old_by(ms(100), None));
        assert!(super::old_by(ms(1900), Some(ms(10))));
    }
}

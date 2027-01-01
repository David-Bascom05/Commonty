//! A contact's space kept as the person wants it, by their own device: what
//! changed is written to new pages, the root and the door are made anew, and
//! the key's parts are dealt to the users Worker and the boxes.
//!
//! It can be cut short anywhere and called again: what is under way is in the
//! person's own space before any of it is sent, and the files an older root
//! names stay until the new one is done. Two devices at it at once are seen by
//! what the Worker and the boxes hold: the one that looks last goes past the
//! other, with a new key. The caller's device must have taken in what the
//! others wrote first, or it decides on old answers.
//!
//! **Done** means that nothing a contact comes to have later opens what was
//! taken out: the Worker holds its new part, and so many boxes let go of each
//! older key that those left are no majority. The device goes on until every
//! box has the newest.
use crate::decide::{decide, App, Admitted, Files, Switches, Why};
use crate::deal::Deal;
use crate::parts;
use crate::space::{self, Of, Order};
use crate::split::{self, Share};
use crate::Key;
use commonty_storage::codec::{Reader, Writer};
use commonty_storage::crypto;
use commonty_storage::shared::{self, SharedFile};
use std::collections::{BTreeMap, BTreeSet};

/// The person's own files, as their device writes them. A file is `shared`
/// only once the boxes have it: until then it is an error, and asked again.
/// Taking away what isn't there is no error.
pub trait Own: Files {
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
    fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, String>;
    fn remove(&mut self, name: &str) -> Result<(), String>;
}

/// What the users Worker made of a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Took {
    Yes,
    /// it holds another part, of this number: another device went on
    Newer(u64),
}

/// The users Worker.
pub trait Worker {
    /// its part of the key `number`; none: the app is out. The same again is
    /// taken again.
    fn part(&self, app: &str, naming: u64, number: u64, part: Option<&Key>) -> Result<Took, String>;
}

/// What a box says it has of an app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Has {
    pub naming: u64,
    /// the newest number it took, an order's or an end's
    pub number: u64,
    /// the hash of the order's bytes; none: the app is out there
    pub order: Option<Key>,
}

pub trait ToBox {
    fn key(&self) -> Key;
    fn has(&self, app: &str) -> Result<Option<Has>, String>;
    fn deal(&self, d: &Deal, lists: &[Vec<u8>]) -> Result<(), String>;
    /// the app is out, as of `number`
    fn out(&self, app: &str, naming: u64, number: u64) -> Result<(), String>;
}

/// The contact and the account as the checked log has them now.
#[derive(Clone, Debug)]
pub struct Standing {
    pub fleet: Key,
    pub account: Key,
    /// the person's storage name: whose files may go in
    pub storage: Key,
    pub naming: u64,
    /// the key the contact's part is sealed to
    pub seal: Key,
    /// the recovery key and every way of the account
    pub ways: BTreeSet<Key>,
    /// another number after each step that stopped an ask or an opening; none
    /// while there is an ask or it is open, when nothing has stopped it
    pub stopped: Option<u64>,
}

/// What signs for the person: this device's key.
pub trait Signs {
    fn public(&self) -> Key;
    fn sign(&self, message: &[u8]) -> [u8; 64];
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Now {
    /// every box has it
    Kept { inside: usize },
    /// what was taken out is closed; some boxes still get the newest
    Done { inside: usize, boxes_left: usize },
    /// closed at the Worker and at every box the person has, but boxes that
    /// are theirs no more may still have a majority of an older key's shares
    Left { inside: usize, boxes_gone: usize },
    /// not closed yet: why
    Waiting(String),
}

// one thing on a page: its name, what it is (space::mark), and where its
// files lie, which a repair may change
type Lying = (String, Key, Key);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Page {
    id: String,
    things: Vec<Lying>,
}

#[derive(Clone, Debug)]
struct Dealt {
    sealed: Vec<u8>,
    key: Key,
    worker: Key,
    shares: Vec<Key>,
    check: Vec<u8>,
    // in the order of their shares
    boxes: Vec<Key>,
    // the order's number this key came with
    number: u64,
    worker_has: bool,
}

#[derive(Clone, Debug)]
struct Current {
    number: u64,
    root: String,
    // where the root lies, hashed
    lies: Key,
    door: Vec<u8>,
    lists: Vec<Key>,
    signer: Key,
    signature: [u8; 64],
    pages: Vec<String>,
    dealt: Dealt,
    // the boxes that took this very order, when last heard
    told: BTreeSet<Key>,
}

// an older key that boxes may still have shares of
#[derive(Clone, Debug)]
struct Older {
    boxes: BTreeSet<Key>,
    let_go: BTreeSet<Key>,
}

// What the person's devices know of one app's space.
#[derive(Clone, Debug, Default)]
struct Record {
    naming: u64,
    number: u64,
    // the next key is a new one, whatever else changed
    anew: bool,
    seal: Key,
    ways: BTreeSet<Key>,
    stopped: u64,
    current: Option<Current>,
    older: Vec<Older>,
    // pages written for the next order
    draft: Vec<String>,
    // files no order in force names, to go once it is done
    old: Vec<String>,
}

const MAGIC: &str = "commonty contact record v1";
const META: &str = "commonty contact page names v1";
/// Where a space lies among the person's own files: an app's folder, so no file
/// the person names can be there
pub const FOLDER: &str = ".commonty/recovery/spaces";

fn bad(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn record_name(app: &str) -> String {
    format!("{FOLDER}/{app}/record")
}
fn page_name(app: &str, id: &str) -> String {
    format!("{FOLDER}/{app}/page-{id}")
}
fn meta_name(app: &str, id: &str) -> String {
    format!("{FOLDER}/{app}/names-{id}")
}
fn root_name(app: &str, id: &str) -> String {
    format!("{FOLDER}/{app}/root-{id}")
}

fn hex(k: &[u8]) -> String {
    k.iter().map(|b| format!("{b:02x}")).collect()
}

fn new_id() -> Result<String, String> {
    Ok(hex(&crypto::random_bytes::<16>().map_err(bad)?))
}

fn write_keys<'a>(w: &mut Writer, k: impl ExactSizeIterator<Item = &'a Key>) {
    w.u64(k.len() as u64);
    k.for_each(|k| w.raw(k));
}
fn read_keys<T: FromIterator<Key>>(r: &mut Reader) -> Result<T, String> {
    (0..r.count(32).map_err(bad)?).map(|_| r.hash().map_err(bad)).collect()
}
fn write_strings(w: &mut Writer, s: &[String]) {
    w.u64(s.len() as u64);
    s.iter().for_each(|s| w.str(s));
}
fn read_strings(r: &mut Reader) -> Result<Vec<String>, String> {
    (0..r.count(4).map_err(bad)?).map(|_| r.string().map_err(bad)).collect()
}

impl Record {
    fn encode(&self) -> Vec<u8> {
        let mut w = Writer::default();
        w.str(MAGIC);
        w.u64(self.naming);
        w.u64(self.number);
        w.bool(self.anew);
        w.raw(&self.seal);
        write_keys(&mut w, self.ways.iter());
        w.u64(self.stopped);
        write_strings(&mut w, &self.draft);
        write_strings(&mut w, &self.old);
        w.u64(self.older.len() as u64);
        for o in &self.older {
            write_keys(&mut w, o.boxes.iter());
            write_keys(&mut w, o.let_go.iter());
        }
        w.bool(self.current.is_some());
        if let Some(c) = &self.current {
            w.u64(c.number);
            w.str(&c.root);
            w.raw(&c.lies);
            w.bytes(&c.door);
            write_keys(&mut w, c.lists.iter());
            w.raw(&c.signer);
            w.raw(&c.signature);
            write_strings(&mut w, &c.pages);
            write_keys(&mut w, c.told.iter());
            let d = &c.dealt;
            w.bytes(&d.sealed);
            w.raw(&d.key);
            w.raw(&d.worker);
            write_keys(&mut w, d.shares.iter());
            w.bytes(&d.check);
            write_keys(&mut w, d.boxes.iter());
            w.u64(d.number);
            w.bool(d.worker_has);
        }
        w.buf
    }

    fn read(bytes: &[u8]) -> Result<Record, String> {
        let mut r = Reader::new(bytes);
        if r.string().map_err(bad)? != MAGIC {
            return Err("not a contact's record".into());
        }
        let mut out = Record {
            naming: r.u64().map_err(bad)?,
            number: r.u64().map_err(bad)?,
            anew: r.bool().map_err(bad)?,
            seal: r.hash().map_err(bad)?,
            ways: read_keys(&mut r)?,
            stopped: r.u64().map_err(bad)?,
            draft: read_strings(&mut r)?,
            old: read_strings(&mut r)?,
            older: (0..r.count(16).map_err(bad)?).map(|_| Ok(Older { boxes: read_keys(&mut r)?, let_go: read_keys(&mut r)? })).collect::<Result<_, String>>()?,
            current: None,
        };
        if r.bool().map_err(bad)? {
            out.current = Some(Current {
                number: r.u64().map_err(bad)?,
                root: r.string().map_err(bad)?,
                lies: r.hash().map_err(bad)?,
                door: r.bytes().map_err(bad)?.to_vec(),
                lists: read_keys(&mut r)?,
                signer: r.hash().map_err(bad)?,
                signature: r.raw(64).map_err(bad)?.try_into().map_err(|_| "a signature")?,
                pages: read_strings(&mut r)?,
                told: read_keys(&mut r)?,
                dealt: Dealt {
                    sealed: r.bytes().map_err(bad)?.to_vec(),
                    key: r.hash().map_err(bad)?,
                    worker: r.hash().map_err(bad)?,
                    shares: read_keys(&mut r)?,
                    check: r.bytes().map_err(bad)?.to_vec(),
                    boxes: read_keys(&mut r)?,
                    number: r.u64().map_err(bad)?,
                    worker_has: r.bool().map_err(bad)?,
                },
            });
        }
        if !r.done() {
            return Err("bytes after a contact's record".into());
        }
        Ok(out)
    }
}

fn meta(p: &Page) -> Vec<u8> {
    let mut w = Writer::default();
    w.str(META);
    w.u64(p.things.len() as u64);
    for (n, m, l) in &p.things {
        w.str(n);
        w.raw(m);
        w.raw(l);
    }
    w.buf
}

fn read_meta(id: &str, bytes: &[u8]) -> Result<Page, String> {
    let mut r = Reader::new(bytes);
    if r.string().map_err(bad)? != META {
        return Err("not a page's names".into());
    }
    let things = (0..r.count(68).map_err(bad)?).map(|_| Ok((r.string().map_err(bad)?, r.hash().map_err(bad)?, r.hash().map_err(bad)?))).collect::<Result<_, String>>()?;
    Ok(Page { id: id.into(), things })
}

// where a thing's files lie
fn lies<'a>(files: impl Iterator<Item = &'a SharedFile>) -> Key {
    let mut w = Writer::default();
    files.for_each(|f| w.bytes(&shared::encode(f)));
    space::hash(&w.buf)
}

// what the next order would name, its pages being on the boxes
struct Plan {
    pages: Vec<String>,
    lists: Vec<Key>,
    root: String,
    root_lies: SharedFile,
}

/// One app's space.
pub struct Space<'a> {
    pub app: &'a dyn App,
    pub on: &'a Switches,
    pub standing: &'a Standing,
    pub device: &'a dyn Signs,
    pub worker: &'a dyn Worker,
    /// the person's boxes that keep their files
    pub boxes: &'a [&'a dyn ToBox],
}

impl Space<'_> {
    fn read(&self, own: &mut dyn Own) -> Result<Record, String> {
        let r = own.get(&record_name(self.app.name()))?.map(|b| Record::read(&b)).transpose()?.unwrap_or_default();
        Ok(if r.naming == self.standing.naming {
            r
        } else {
            // another naming: nothing of it is dealt again, and its files go
            Record { naming: self.standing.naming, old: self.files_of(&r), ..Record::default() }
        })
    }

    fn write(&self, own: &mut dyn Own, r: &Record) -> Result<(), String> {
        own.put(&record_name(self.app.name()), &r.encode())
    }

    fn page_files(&self, ids: &[String]) -> Vec<String> {
        ids.iter().flat_map(|i| [page_name(self.app.name(), i), meta_name(self.app.name(), i)]).collect()
    }

    // every file a record names
    fn files_of(&self, r: &Record) -> Vec<String> {
        let mut all = r.old.clone();
        all.extend(self.page_files(&r.draft));
        if let Some(c) = &r.current {
            all.push(c.root.clone());
            all.extend(self.page_files(&c.pages));
        }
        all
    }

    // those of the pages that are whole
    fn pages(&self, own: &mut dyn Own, ids: &[String]) -> Result<Vec<Page>, String> {
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(p) = own.get(&meta_name(self.app.name(), id))?.and_then(|b| read_meta(id, &b).ok()) {
                out.push(p);
            }
        }
        Ok(out)
    }

    /// The space brought to what the person wants now, as far as it goes.
    pub fn keep(&self, own: &mut dyn Own) -> Result<Now, String> {
        if crate::decide::app_out(self.on, self.app).is_some() {
            return self.out(own);
        }
        let inside = decide(self.on, &self.standing.storage, self.app, own)?.inside;
        let boxes: BTreeSet<Key> = self.boxes.iter().map(|b| b.key()).collect();
        if boxes.is_empty() {
            return Ok(Now::Waiting("no box to keep it".into()));
        }
        let mut r = self.read(own)?;
        self.look(&mut r)?;
        let now: BTreeMap<String, (Key, Key)> = inside.iter().map(|(n, t)| (n.clone(), (space::mark(t), lies(t.files().iter().map(|f| &f.1))))).collect();
        let (before, lost) = match &r.current {
            Some(c) => {
                let p = self.pages(own, &c.pages)?;
                let lost = p.len() != c.pages.len();
                (p, lost)
            }
            None => (Vec::new(), false),
        };
        let was: BTreeMap<String, Key> = before.iter().flat_map(|p| &p.things).map(|(n, m, _)| (n.clone(), *m)).collect();
        let marks = now.iter().map(|(n, m)| (n.clone(), m.0)).collect();
        let new_key = r.current.as_ref().is_none_or(|c| {
            r.anew
                || lost
                || space::needs_new_key(&was, &marks)
                || c.dealt.boxes.iter().copied().collect::<BTreeSet<_>>() != boxes
                || r.seal != self.standing.seal
                || self.standing.stopped.is_some_and(|n| n != r.stopped)
                || r.ways.iter().any(|w| !self.standing.ways.contains(w))
        });
        let plan = match self.plan(own, &mut r, &inside, &now, &before)? {
            Ok(p) => p,
            Err(why) => return Ok(Now::Waiting(why)),
        };
        let lie = lies([&plan.root_lies].into_iter());
        let same = r.current.as_ref().is_some_and(|c| c.root == plan.root && c.lies == lie && c.lists == plan.lists);
        if new_key || !same {
            self.next(own, &mut r, plan, lie, new_key, boxes)?;
        } else if r.ways != self.standing.ways {
            // a new way changes nothing now, and is known for when it goes
            r.ways = self.standing.ways.clone();
            self.write(own, &r)?;
        }
        self.send(own, r, inside.len())
    }

    // what the boxes have: whether another device went past this record, and
    // which took its order. A box that says nothing is as it was last heard
    fn look(&self, r: &mut Record) -> Result<(), String> {
        let mine = r.current.as_ref().map(|c| (c.number, space::hash(&self.order(c).bytes())));
        for b in self.boxes {
            let Ok(has) = b.has(self.app.name()) else { continue };
            let has = has.filter(|h| h.naming == self.standing.naming);
            let same = has.is_some_and(|h| h.order.is_some() && h.order == mine.map(|m| m.1));
            if let Some(c) = &mut r.current {
                if same {
                    c.told.insert(b.key());
                } else {
                    c.told.remove(&b.key());
                }
            }
            if let Some(h) = has.filter(|h| !same && h.number >= mine.map_or(1, |m| m.0)) {
                r.number = r.number.max(h.number);
                r.anew = true;
            }
        }
        Ok(())
    }

    // the pages and the root as they should be, written where they are not yet.
    // Err inside: what it waits for
    fn plan(&self, own: &mut dyn Own, r: &mut Record, inside: &BTreeMap<String, Admitted>, now: &BTreeMap<String, (Key, Key)>, before: &[Page]) -> Result<Result<Plan, String>, String> {
        let app = self.app.name();
        let names: Vec<Vec<String>> = before.iter().map(|p| p.things.iter().map(|t| t.0.clone()).collect()).collect();
        // those written in an earlier try count, if they are still right
        let drafts = self.pages(own, &r.draft)?;
        let mut pages: Vec<Page> = Vec::new();
        let mut fresh: Vec<Page> = Vec::new();
        for names in space::arrange(&names, inside) {
            let things: Vec<Lying> = names.into_iter().map(|n| (now[&n].0, now[&n].1, n)).map(|(m, l, n)| (n, m, l)).collect();
            let p = match before.iter().chain(&drafts).find(|p| p.things == things) {
                Some(p) => p.clone(),
                None => {
                    let p = Page { id: new_id()?, things };
                    fresh.push(p.clone());
                    p
                }
            };
            pages.push(p);
        }
        let (stay, gone): (Vec<String>, Vec<String>) = r.draft.iter().cloned().partition(|id| pages.iter().any(|p| p.id == *id));
        if !fresh.is_empty() || !gone.is_empty() {
            // named before they are written, so none is ever left behind
            r.draft = stay.into_iter().chain(fresh.iter().map(|p| p.id.clone())).collect();
            r.old.extend(self.page_files(&gone));
            self.write(own, r)?;
        }
        for p in &fresh {
            let things: Vec<&Admitted> = p.things.iter().map(|t| &inside[&t.0]).collect();
            own.put(&page_name(app, &p.id), &space::page(&things)?)?;
            own.put(&meta_name(app, &p.id), &meta(p))?;
        }
        let (mut lists, mut lie) = (Vec::with_capacity(pages.len() + 1), Vec::with_capacity(pages.len()));
        for p in &pages {
            let f = match own.shared(&page_name(app, &p.id)) {
                Ok(f) => f,
                Err(e) => return Ok(Err(e)),
            };
            let on_it = p.things.iter().flat_map(|t| inside[&t.0].files()).map(|f| &f.1);
            lists.push(space::list_hash(&space::list(on_it.chain([&f]))));
            lie.push(f);
        }
        let bytes = space::root(&lie)?;
        let root = root_name(app, &hex(&space::hash(&bytes)[..16]));
        if own.get(&root)?.as_deref() != Some(&bytes[..]) {
            if !r.old.contains(&root) {
                r.old.push(root.clone());
                self.write(own, r)?;
            }
            own.put(&root, &bytes)?;
        }
        let root_lies = match own.shared(&root) {
            Ok(f) => f,
            Err(e) => return Ok(Err(e)),
        };
        lists.push(space::list_hash(&space::list([&root_lies].into_iter())));
        Ok(Ok(Plan { pages: pages.into_iter().map(|p| p.id).collect(), lists, root, root_lies }))
    }

    // the next order, made and written down before any part of it is sent
    fn next(&self, own: &mut dyn Own, r: &mut Record, plan: Plan, lie: Key, new_key: bool, boxes: BTreeSet<Key>) -> Result<(), String> {
        let number = r.number + 1;
        let was = r.current.take();
        let dealt = match was.as_ref().filter(|_| !new_key) {
            Some(c) => c.dealt.clone(),
            None => {
                let m = parts::make(&self.standing.seal, u16::try_from(boxes.len()).map_err(bad)?)?;
                let shares = m.shares.iter().map(|s| s.secret).collect();
                Dealt { sealed: m.sealed, key: *m.key, worker: *m.worker, shares, check: m.check, boxes: boxes.into_iter().collect(), number, worker_has: false }
            }
        };
        let mut next = Current {
            number,
            door: space::door(&dealt.key, &self.of(), number, &plan.root_lies)?,
            root: plan.root,
            lies: lie,
            lists: plan.lists,
            signer: self.device.public(),
            signature: [0; 64],
            pages: plan.pages,
            dealt,
            told: BTreeSet::new(),
        };
        next.signature = self.device.sign(&self.order(&next).bytes());
        if let Some(c) = was {
            r.old.push(c.root);
            let left: Vec<String> = c.pages.into_iter().filter(|i| !next.pages.contains(i)).collect();
            r.old.extend(self.page_files(&left));
            if new_key {
                r.older.push(Older { boxes: c.dealt.boxes.into_iter().collect(), let_go: BTreeSet::new() });
            }
        }
        r.old.retain(|n| *n != next.root);
        r.draft.clear();
        r.number = number;
        r.anew = false;
        r.seal = self.standing.seal;
        r.ways = self.standing.ways.clone();
        r.stopped = self.standing.stopped.unwrap_or(r.stopped);
        r.current = Some(next);
        self.write(own, r)
    }

    fn of(&self) -> Of {
        Of { fleet: self.standing.fleet, account: self.standing.account, naming: self.standing.naming, app: self.app.name().into() }
    }

    fn order(&self, c: &Current) -> Order {
        Order {
            of: self.of(),
            number: c.number,
            key: c.dealt.number,
            boxes: c.dealt.boxes.len() as u16,
            check: c.dealt.check.clone(),
            sealed: space::hash(&c.dealt.sealed),
            door: space::hash(&c.door),
            lists: c.lists.clone(),
            by: c.signer,
        }
    }

    // the lists' bytes, as the order names them
    fn lists(&self, own: &mut dyn Own, c: &Current) -> Result<Vec<Vec<u8>>, String> {
        let app = self.app.name();
        let mut out = Vec::with_capacity(c.lists.len());
        for id in &c.pages {
            let lies = own.shared(&page_name(app, id))?;
            let bytes = own.get(&page_name(app, id))?.ok_or("a page is gone")?;
            let things = space::read_page(&bytes)?;
            out.push(space::list(things.iter().flat_map(|t| &t.files).map(|f| &f.1).chain([&lies])));
        }
        out.push(space::list([&own.shared(&c.root)?].into_iter()));
        Ok(out)
    }

    fn send(&self, own: &mut dyn Own, mut r: Record, inside: usize) -> Result<Now, String> {
        let app = self.app.name();
        let Some(mut c) = r.current.clone() else { return Ok(Now::Waiting("nothing made yet".into())) };
        let mut why: Option<String> = None;
        match self.worker.part(app, self.standing.naming, c.dealt.number, Some(&c.dealt.worker)) {
            Ok(Took::Yes) => c.dealt.worker_has = true,
            Ok(Took::Newer(n)) => {
                // what this device sent is mixed with another's: past both
                c.dealt.worker_has = false;
                r.current = Some(c);
                r.number = r.number.max(n);
                r.anew = true;
                self.write(own, &r)?;
                return Ok(Now::Waiting("another device of yours is at it".into()));
            }
            Err(e) => why = Some(e),
        }
        let order = self.order(&c);
        let mut lists: Option<Vec<Vec<u8>>> = None;
        for (i, key) in c.dealt.boxes.iter().enumerate() {
            if c.told.contains(key) {
                continue;
            }
            let Some(b) = self.boxes.iter().find(|b| b.key() == *key) else { continue };
            let lists = match &mut lists {
                Some(l) => l,
                none => none.insert(self.lists(own, &c)?),
            };
            let share = Share { at: i as u16 + 1, secret: c.dealt.shares[i] };
            match b.deal(&Deal { order: order.clone(), signature: c.signature, sealed: c.dealt.sealed.clone(), door: c.door.clone(), share }, lists) {
                Ok(()) => {
                    c.told.insert(*key);
                }
                Err(e) => why = Some(e),
            }
        }
        // a box holds one share of an app: the newest took the place of any older
        for o in &mut r.older {
            o.let_go.extend(c.told.intersection(&o.boxes));
        }
        r.older.retain(|o| o.let_go != o.boxes);
        let has = c.dealt.worker_has;
        let (told, all) = (c.told.len(), c.dealt.boxes.len());
        r.current = Some(c);
        self.write(own, &r)?;
        if !has {
            return Ok(Now::Waiting(why.unwrap_or_else(|| "the users Worker has no part yet".into())));
        }
        let gone = match self.older(&r.older) {
            Ok(gone) => gone,
            Err(()) => return Ok(Now::Waiting(why.unwrap_or_else(|| "too few boxes have it".into()))),
        };
        // so few that the contact could open nothing of the new
        if told < split::majority(all as u16) as usize {
            return Ok(Now::Waiting(why.unwrap_or_else(|| "too few boxes have it".into())));
        }
        self.sweep(own, &mut r)?;
        Ok(match (gone, all - told) {
            (0, 0) => Now::Kept { inside },
            (0, boxes_left) => Now::Done { inside, boxes_left },
            (boxes_gone, _) => Now::Left { inside, boxes_gone },
        })
    }

    // whether the boxes left with older keys are too few to give one. Ok: how
    // many that are the person's no more could, 0 for none. Err: not yet
    fn older(&self, older: &[Older]) -> Result<usize, ()> {
        let mut gone = 0;
        for o in older {
            if o.let_go.len() >= split::enough_took(o.boxes.len() as u16) as usize {
                continue;
            }
            let left: Vec<&Key> = o.boxes.difference(&o.let_go).collect();
            if left.iter().any(|k| self.boxes.iter().any(|b| b.key() == **k)) {
                return Err(());
            }
            gone = gone.max(left.len());
        }
        Ok(gone)
    }

    // files no order in force names
    fn sweep(&self, own: &mut dyn Own, r: &mut Record) -> Result<(), String> {
        if r.old.is_empty() {
            return Ok(());
        }
        for f in std::mem::take(&mut r.old) {
            own.remove(&f)?;
        }
        self.write(own, r)
    }

    /// The app is out: its part leaves the Worker, its shares the boxes, and
    /// its files the person's own. Done as any change is.
    pub fn out(&self, own: &mut dyn Own) -> Result<Now, String> {
        let app = self.app.name();
        if own.get(&record_name(app))?.is_none() {
            return Ok(Now::Kept { inside: 0 });
        }
        let mut r = self.read(own)?;
        if let Some(c) = r.current.take() {
            r.old.push(c.root);
            r.old.extend(self.page_files(&c.pages));
            r.older.push(Older { boxes: c.dealt.boxes.into_iter().collect(), let_go: BTreeSet::new() });
            // numbers go on, so no older order comes back
            r.number += 1;
            self.write(own, &r)?;
        }
        if r.older.is_empty() {
            return self.clear(own, &r);
        }
        let mut why = None;
        match self.worker.part(app, self.standing.naming, r.number, None) {
            Ok(Took::Yes) => {}
            Ok(Took::Newer(n)) => {
                r.number = r.number.max(n) + 1;
                self.write(own, &r)?;
                return Ok(Now::Waiting("another device of yours is at it".into()));
            }
            Err(e) => why = Some(e),
        }
        let worker = why.is_none();
        for b in self.boxes {
            match b.out(app, self.standing.naming, r.number) {
                Ok(()) => r.older.iter_mut().filter(|o| o.boxes.contains(&b.key())).for_each(|o| {
                    o.let_go.insert(b.key());
                }),
                Err(e) => why = Some(e),
            }
        }
        self.write(own, &r)?;
        match self.older(&r.older) {
            Ok(gone) if worker && why.is_none() => {
                self.clear(own, &r)?;
                Ok(if gone == 0 { Now::Kept { inside: 0 } } else { Now::Left { inside: 0, boxes_gone: gone } })
            }
            // closed, and it goes on until every box let go
            Ok(0) if worker => {
                let boxes_left = self.boxes.iter().filter(|b| r.older.iter().any(|o| o.boxes.contains(&b.key()) && !o.let_go.contains(&b.key()))).count();
                Ok(Now::Done { inside: 0, boxes_left })
            }
            _ => Ok(Now::Waiting(why.unwrap_or_else(|| "too few boxes let go of it".into()))),
        }
    }

    fn clear(&self, own: &mut dyn Own, r: &Record) -> Result<Now, String> {
        for f in self.files_of(r) {
            own.remove(&f)?;
        }
        own.remove(&record_name(self.app.name()))?;
        Ok(Now::Kept { inside: 0 })
    }
}

/// Why each thing that stays out does, for the person's page.
pub fn kept_back(on: &Switches, storage: &Key, app: &dyn App, files: &mut dyn Files) -> Result<BTreeMap<String, Why>, String> {
    Ok(decide(on, storage, app, files)?.out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deal::{self, Given};
    use crate::decide::tests::{on, Made, ANN};
    use crate::decide::Answer;
    use crate::space::tests::file;
    use ed25519_dalek::{Signer, SigningKey};
    use std::cell::{Cell, RefCell};

    const SIGNS: [u8; 32] = [4; 32];

    struct Device;
    impl Signs for Device {
        fn public(&self) -> Key {
            SigningKey::from_bytes(&SIGNS).verifying_key().to_bytes()
        }
        fn sign(&self, m: &[u8]) -> [u8; 64] {
            SigningKey::from_bytes(&SIGNS).sign(m).to_bytes()
        }
    }

    // what may still be done before everything stops, as a device switched off
    #[derive(Default)]
    struct Power(Cell<Option<usize>>);
    impl Power {
        fn use_one(&self) -> Result<(), String> {
            match self.0.get() {
                Some(0) => Err("switched off".into()),
                Some(n) => {
                    self.0.set(Some(n - 1));
                    Ok(())
                }
                None => Ok(()),
            }
        }
    }

    // the person's space: files by name; `moved`: how often a repair moved them
    #[derive(Default)]
    struct Space_<'a> {
        files: BTreeMap<String, Vec<u8>>,
        moved: u8,
        power: Option<&'a Power>,
        writes: usize,
    }
    impl Files for Space_<'_> {
        fn shared(&mut self, path: &str) -> Result<SharedFile, String> {
            if path.starts_with(FOLDER) && !self.files.contains_key(path) {
                return Err("no such file".into());
            }
            let mut f = file(ANN, path.as_bytes(), 2);
            f.chunks.iter_mut().for_each(|c| c.stripe.rev += self.moved as u64);
            Ok(f)
        }
    }
    impl Own for Space_<'_> {
        fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String> {
            self.power.map_or(Ok(()), Power::use_one)?;
            self.writes += 1;
            self.files.insert(name.into(), bytes.to_vec());
            Ok(())
        }
        fn get(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.files.get(name).cloned())
        }
        fn remove(&mut self, name: &str) -> Result<(), String> {
            self.power.map_or(Ok(()), Power::use_one)?;
            self.files.remove(name);
            Ok(())
        }
    }

    // the Worker and the boxes, by their rules (contact_parts.rs, contacts.rs)
    #[derive(Default)]
    struct Service {
        part: RefCell<Option<(u64, u64, Option<Key>)>>,
        away: Cell<bool>,
        power: Power,
    }
    impl Worker for Service {
        fn part(&self, _: &str, naming: u64, number: u64, part: Option<&Key>) -> Result<Took, String> {
            self.power.use_one()?;
            if self.away.get() {
                return Err("the Worker is away".into());
            }
            let mut held = self.part.borrow_mut();
            if let Some((m, n, p)) = *held {
                if m == naming && number <= n && !(number == n && p == part.copied()) {
                    return Ok(Took::Newer(n));
                }
            }
            *held = Some((naming, number, part.copied()));
            // it took it, and the answer may be lost
            self.power.use_one()?;
            Ok(Took::Yes)
        }
    }
    struct Box_<'a> {
        key: Key,
        away: Cell<bool>,
        // an old share is kept although it says it took the new one
        held: RefCell<Option<Deal>>,
        out: Cell<(u64, u64)>,
        lists: RefCell<Vec<Vec<u8>>>,
        power: &'a Power,
    }
    impl ToBox for Box_<'_> {
        fn key(&self) -> Key {
            self.key
        }
        fn has(&self, _: &str) -> Result<Option<Has>, String> {
            if self.away.get() {
                return Err("away".into());
            }
            let held = self.held.borrow();
            Ok(match &*held {
                Some(d) => Some(Has { naming: d.order.of.naming, number: d.order.number, order: Some(space::hash(&d.order.bytes())) }),
                None if self.out.get().1 > 0 => Some(Has { naming: self.out.get().0, number: self.out.get().1, order: None }),
                None => None,
            })
        }
        fn deal(&self, d: &Deal, lists: &[Vec<u8>]) -> Result<(), String> {
            self.power.use_one()?;
            if self.away.get() {
                return Err("a box is away".into());
            }
            assert!(d.order.signed(&d.signature));
            assert_eq!(d.order.lists, lists.iter().map(|l| space::list_hash(l)).collect::<Vec<_>>(), "the lists the order names");
            let mut held = self.held.borrow_mut();
            let newest = held.as_ref().filter(|h| h.order.of.naming == d.order.of.naming).map_or(0, |h| h.order.number);
            let out = if self.out.get().0 == d.order.of.naming { self.out.get().1 } else { 0 };
            if held.as_ref() != Some(d) && d.order.number <= newest.max(out) {
                return Err("an older order".into());
            }
            *held = Some(d.clone());
            *self.lists.borrow_mut() = lists.to_vec();
            self.power.use_one()
        }
        fn out(&self, _: &str, naming: u64, number: u64) -> Result<(), String> {
            self.power.use_one()?;
            if self.away.get() {
                return Err("a box is away".into());
            }
            if self.held.borrow().as_ref().is_some_and(|h| h.order.of.naming == naming && h.order.number > number) {
                return Err("an older number".into());
            }
            self.out.set((naming, number));
            *self.held.borrow_mut() = None;
            self.power.use_one()
        }
    }

    struct Set<'a> {
        standing: Standing,
        worker: &'a Service,
        boxes: Vec<Box_<'a>>,
        on: Switches,
    }

    fn bob() -> crypto_box::SecretKey {
        crypto_box::SecretKey::from_bytes([8; 32])
    }

    impl<'a> Set<'a> {
        fn new(worker: &'a Service, boxes: u8) -> Set<'a> {
            let standing = Standing {
                fleet: [9; 32], account: [2; 32], storage: ANN, naming: 1, seal: *bob().public_key().as_bytes(),
                ways: [[30; 32], [31; 32]].into(), stopped: Some(0),
            };
            let boxes = (0..boxes).map(|i| Box_ { key: [40 + i; 32], away: Cell::new(false), held: RefCell::default(), out: Cell::default(), lists: RefCell::default(), power: &worker.power }).collect();
            Set { standing, worker, boxes, on: on() }
        }

        fn keep(&self, app: &Made, own: &mut Space_) -> Result<Now, String> {
            let boxes: Vec<&dyn ToBox> = self.boxes.iter().map(|b| b as &dyn ToBox).collect();
            Space { app, on: &self.on, standing: &self.standing, device: &Device, worker: self.worker, boxes: &boxes }.keep(own)
        }

        fn shares(&self) -> Vec<Deal> {
            self.boxes.iter().filter_map(|b| b.held.borrow().clone()).collect()
        }

        // what the contact opens of these shares and this part
        fn opens(&self, shares: &[Deal], worker: Option<(u64, u64, Option<Key>)>, own: &Space_) -> Result<Vec<String>, String> {
            let Some((_, n, Some(part))) = worker else { return Err("no part".into()) };
            let of = Of { fleet: self.standing.fleet, account: self.standing.account, naming: self.standing.naming, app: "photos".into() };
            let root = deal::open(&of, &Given { boxes: shares, worker: (n, part), seal: &bob() }, &|k| *k == Device.public())?;
            // a file is found by the made-up id its name gives it
            let mut read = |f: &SharedFile| {
                let of = own.files.iter().find(|(n, _)| file(ANN, n.as_bytes(), 2).chunks[0].id == f.chunks[0].id);
                of.map(|(_, b)| b.clone()).ok_or("no such file".to_string())
            };
            Ok(deal::entries(&ANN, &root, &mut read)?.into_iter().map(|e| e.name).collect())
        }

        fn now(&self, own: &Space_) -> Result<Vec<String>, String> {
            self.opens(&self.shares(), *self.worker.part.borrow(), own)
        }
    }

    fn app(names: &[&str]) -> Made {
        names.iter().fold(Made::default(), |a, n| a.with(n, Some(Answer::In), &[&format!("Photos/{n}")]))
    }

    // everything of the space that no order in force names
    fn left_over(own: &Space_) -> usize {
        let Some(b) = own.files.get(&record_name("photos")) else { return own.files.len() };
        let c = Record::read(b).unwrap().current.unwrap();
        own.files.len() - 2 - 2 * c.pages.len()
    }

    #[test]
    fn what_is_taken_out_leaves_with_every_part_of_the_key() {
        let (w, mut own) = (Service::default(), Space_::default());
        let s = Set::new(&w, 3);
        assert_eq!(s.keep(&app(&["a", "b"]), &mut own), Ok(Now::Kept { inside: 2 }));
        assert_eq!(s.now(&own).unwrap(), ["a", "b"]);
        let (before, part) = (s.shares(), *w.part.borrow());
        // more of it: the same key
        assert_eq!(s.keep(&app(&["a", "b", "c"]), &mut own), Ok(Now::Kept { inside: 3 }));
        assert_eq!((s.now(&own).unwrap().len(), *w.part.borrow()), (3, part));
        // nothing new: nothing written but what the boxes said
        let n = s.shares()[0].order.number;
        assert_eq!(s.keep(&app(&["a", "b", "c"]), &mut own), Ok(Now::Kept { inside: 3 }));
        assert_eq!(s.shares()[0].order.number, n);
        // b is hidden
        let hidden = app(&["a", "c"]).with("b", Some(Answer::Out), &["Photos/b"]);
        assert_eq!(s.keep(&hidden, &mut own), Ok(Now::Kept { inside: 2 }));
        assert_eq!(s.now(&own).unwrap(), ["a", "c"]);
        // the old shares with the new part, and the new with the old
        let part_now = *w.part.borrow();
        assert!(s.opens(&before, part_now, &own).is_err());
        assert!(s.opens(&s.shares(), part, &own).is_err());
        assert!(s.shares().iter().zip(&before).all(|(a, b)| a.sealed != b.sealed && a.share.secret != b.share.secret));
        assert_eq!(left_over(&own), 0);
    }

    #[test]
    fn done_only_when_too_few_boxes_hold_the_old() {
        let (w, mut own) = (Service::default(), Space_::default());
        let s = Set::new(&w, 4);
        s.keep(&app(&["a", "b"]), &mut own).unwrap();
        // four boxes, three needed: with two gone over, two old ones can't
        for (away, done) in [(3, false), (2, true), (1, true)] {
            let (w, mut own) = (Service::default(), Space_::default());
            let s = Set::new(&w, 4);
            s.keep(&app(&["a", "b"]), &mut own).unwrap();
            s.boxes[..away].iter().for_each(|b| b.away.set(true));
            let now = s.keep(&app(&["a"]), &mut own).unwrap();
            // (two boxes of four let the contact open nothing: not yet kept)
            assert_eq!(matches!(now, Now::Done { .. }), done && away < 2, "{away} away: {now:?}");
            s.boxes.iter().for_each(|b| b.away.set(false));
            assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Kept { inside: 1 }));
        }
        // the Worker has the old part still
        w.away.set(true);
        assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Waiting("the Worker is away".into())));
        // and the files of the old root stay until then
        assert!(left_over(&own) > 0);
        w.away.set(false);
        assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Kept { inside: 1 }));
        assert_eq!(left_over(&own), 0);
    }

    #[test]
    fn a_way_that_goes_a_stop_and_another_box_each_change_the_key() {
        let (w, mut own) = (Service::default(), Space_::default());
        let mut s = Set::new(&w, 3);
        let a = app(&["a"]);
        s.keep(&a, &mut own).unwrap();
        let mut last = w.part.borrow().unwrap().1;
        let mut changed = |s: &Set, own: &mut Space_, yes: bool, what: &str| {
            assert_eq!(s.keep(&a, own), Ok(Now::Kept { inside: 1 }), "{what}");
            let n = w.part.borrow().unwrap().1;
            assert_eq!(n != last, yes, "{what}");
            last = n;
        };
        changed(&s, &mut own, false, "nothing");
        s.standing.ways.insert([32; 32]);
        changed(&s, &mut own, false, "a new device");
        s.standing.ways.remove(&[32; 32]);
        changed(&s, &mut own, true, "that device goes");
        s.standing.ways = [[30; 32], [33; 32]].into();
        changed(&s, &mut own, true, "a new recovery key");
        s.standing.stopped = Some(5);
        changed(&s, &mut own, true, "closed");
        // a repair moved the files: a new order, the same key
        own.moved = 1;
        let n = s.shares()[0].order.number;
        changed(&s, &mut own, false, "moved");
        assert!(s.shares()[0].order.number > n);
        s.boxes.pop();
        assert!(matches!(s.keep(&a, &mut own), Ok(Now::Kept { .. })));
        assert_eq!(s.shares()[0].order.boxes, 2);
    }

    #[test]
    fn a_box_that_left_with_a_share_is_told_apart() {
        let (w, mut own) = (Service::default(), Space_::default());
        let mut s = Set::new(&w, 2);
        let other = s.boxes.pop().unwrap();
        s.keep(&app(&["a", "b"]), &mut own).unwrap();
        // the only box is another one now: the old one had the whole part
        s.boxes = vec![other];
        assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Left { inside: 1, boxes_gone: 1 }));
        assert_eq!(s.now(&own).unwrap(), ["a"]);
    }

    // five boxes, three needed; two leave, one of the three left is away: the
    // two that took the new are most of the new ones, and too few of the old
    #[test]
    fn the_old_boxes_are_counted_too() {
        let (w, mut own) = (Service::default(), Space_::default());
        let mut s = Set::new(&w, 5);
        s.keep(&app(&["a", "b"]), &mut own).unwrap();
        s.boxes.truncate(3);
        s.boxes[2].away.set(true);
        assert!(matches!(s.keep(&app(&["a"]), &mut own), Ok(Now::Waiting(_))));
        s.boxes[2].away.set(false);
        assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Kept { inside: 1 }));
    }

    #[test]
    fn switched_off_nothing_of_it_is_left_and_nothing_old_comes_back() {
        let (w, mut own) = (Service::default(), Space_::default());
        let mut s = Set::new(&w, 3);
        let a = app(&["a", "b"]);
        s.keep(&a, &mut own).unwrap();
        let (old, lists, record) = (s.shares(), s.boxes[0].lists.borrow().clone(), own.files.clone());
        s.on.apps.clear();
        s.boxes[0].away.set(true);
        s.boxes[1].away.set(true);
        assert!(matches!(s.keep(&a, &mut own), Ok(Now::Waiting(_))));
        s.boxes[1].away.set(false);
        w.away.set(true);
        assert!(matches!(s.keep(&a, &mut own), Ok(Now::Waiting(_))));
        w.away.set(false);
        assert_eq!(s.keep(&a, &mut own), Ok(Now::Done { inside: 0, boxes_left: 1 }));
        s.boxes[0].away.set(false);
        assert_eq!(s.keep(&a, &mut own), Ok(Now::Kept { inside: 0 }));
        assert!(own.files.is_empty() && s.shares().is_empty());
        assert_eq!(w.part.borrow().unwrap().2, None);
        assert!(s.boxes[0].deal(&old[0], &lists).is_err());
        // on again, and by a device that missed it: past what was
        s.on = on();
        for start in [BTreeMap::new(), record] {
            own.files = start;
            let mut now = s.keep(&a, &mut own).unwrap();
            for _ in 0..3 {
                now = s.keep(&a, &mut own).unwrap();
            }
            assert_eq!(now, Now::Kept { inside: 2 });
            assert_eq!(s.now(&own).unwrap(), ["a", "b"]);
        }
    }

    // stopped at each thing it does, and gone on with: always whole in the
    // end, nothing left over, and never said done while the old still opens
    #[test]
    fn cut_short_anywhere_it_goes_on() {
        let mut stops = 0;
        for to in [app(&["a", "c"]), app(&[])] {
            for at in 0.. {
                let (w, mut own) = (Service::default(), Space_::default());
                let s = Set::new(&w, 3);
                s.keep(&app(&["a", "b"]), &mut own).unwrap();
                let old = s.shares();
                let old_part = *w.part.borrow();
                let power = Power(Cell::new(Some(at)));
                w.power.0.set(Some(at));
                own.power = Some(&power);
                let now = s.keep(&to, &mut own);
                let whole = w.power.0.get() != Some(0) && power.0.get() != Some(0);
                if matches!(now, Ok(Now::Kept { .. } | Now::Done { .. })) {
                    let still = s.boxes.iter().zip(&old).filter(|(b, o)| b.held.borrow().as_ref().is_some_and(|h| h.share == o.share)).count();
                    assert!(still < 2 && *w.part.borrow() != old_part, "done at {at} with {still} old shares");
                }
                w.power.0.set(None);
                own.power = None;
                let inside = to.things.len();
                let mut now = s.keep(&to, &mut own).unwrap();
                for _ in 0..2 {
                    now = s.keep(&to, &mut own).unwrap();
                }
                assert_eq!(now, Now::Kept { inside }, "stopped at {at}");
                assert_eq!(s.now(&own).unwrap().len(), inside);
                assert_eq!(left_over(&own), 0, "stopped at {at}");
                stops += 1;
                if whole {
                    break;
                }
            }
        }
        assert!(stops > 20, "{stops}");
    }

    // two devices that haven't heard of each other, each with its own record
    #[test]
    fn two_devices_at_once_end_with_one_space() {
        let (w, mut own) = (Service::default(), Space_::default());
        let s = Set::new(&w, 3);
        s.keep(&app(&["a", "b"]), &mut own).unwrap();
        let mut other = Space_ { files: own.files.clone(), ..Space_::default() };
        // one hides b; the other, behind, still has it, and adds c
        s.keep(&app(&["a"]), &mut own).unwrap();
        for _ in 0..3 {
            let _ = s.keep(&app(&["a", "b", "c"]), &mut other).unwrap();
        }
        // the first looks again: its order isn't what the boxes have
        let mut now = s.keep(&app(&["a"]), &mut own).unwrap();
        for _ in 0..3 {
            now = s.keep(&app(&["a"]), &mut own).unwrap();
        }
        assert_eq!(now, Now::Kept { inside: 1 });
        assert_eq!(s.now(&own).unwrap(), ["a"]);
        // each adds something: the same number and the same key, two orders
        let mut other = Space_ { files: own.files.clone(), ..Space_::default() };
        s.keep(&app(&["a", "c"]), &mut own).unwrap();
        for _ in 0..3 {
            now = s.keep(&app(&["a", "d"]), &mut other).unwrap();
        }
        assert_eq!(now, Now::Kept { inside: 2 });
        assert_eq!(s.now(&other).unwrap(), ["a", "d"]);
        // and one go is enough to take it out
        let mut off = s;
        off.on.apps.clear();
        assert_eq!(off.keep(&app(&["a"]), &mut other), Ok(Now::Kept { inside: 0 }));
    }

    #[test]
    fn another_naming_takes_nothing_over() {
        let (w, mut own) = (Service::default(), Space_::default());
        let mut s = Set::new(&w, 3);
        s.keep(&app(&["a"]), &mut own).unwrap();
        let old = s.shares();
        s.standing.naming = 7;
        assert_eq!(s.keep(&app(&["a"]), &mut own), Ok(Now::Kept { inside: 1 }));
        assert!(s.shares().iter().zip(&old).all(|(a, b)| a.sealed != b.sealed && a.order.of.naming == 7));
        assert_eq!(left_over(&own), 0);
    }

    #[test]
    fn a_record_reads_back_as_it_was() {
        let (w, mut own) = (Service::default(), Space_::default());
        let s = Set::new(&w, 3);
        s.boxes[1].away.set(true);
        for names in [&["a", "b"][..], &["a"]] {
            s.keep(&app(names), &mut own).unwrap();
        }
        let b = own.files[&record_name("photos")].clone();
        assert_eq!(Record::read(&b).unwrap().encode(), b);
        for cut in 0..b.len() {
            assert!(Record::read(&b[..cut]).is_err());
        }
    }
}

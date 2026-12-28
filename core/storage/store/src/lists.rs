//! Long sorted lists that change a little at a time, as a tree of sealed,
//! content-addressed pages (docs/design/paged-lists.md). A change writes the
//! few pages it touches, a lookup reads one page a level, and the same items
//! are the same pages whoever built them and in whatever order.
//!
//! Every level is one sorted list of items. Level 0 is the list itself; an item
//! of a level above is the line for a page below: its last key, its name, the
//! key that opens it and how many items are under it. The root holds the lowest
//! level that fits in [`TOP`] bytes, and the changes not yet put into pages.
//!
//! Not `paged`, which keeps an account's lists on a device's own disk.

use chacha20poly1305::aead::AeadInPlace;
use chacha20poly1305::{KeyInit, XChaCha20Poly1305, XNonce};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::ops::Bound::{Excluded, Included, Unbounded};
use std::sync::Arc;

/// A page is cut at about this size,
const AIM: usize = 16 << 10;
/// never under this but the last of a level,
const LEAST: usize = 4 << 10;
/// and never over this.
pub const MOST: usize = 64 << 10;
/// The longest key, and the most one item may take
pub const KEY_MOST: usize = 1024;
pub const ITEM_MOST: usize = 16 << 10;
/// The most a root holds of its top level, and of changes not yet in pages
const TOP: usize = LEAST;
const RECENT: usize = 32 << 10;
const LEVELS: u8 = 8;
const TAG: usize = 16;
const FORMAT: u8 = 1;
const CUT_RULE: u8 = 1;

pub type Name = [u8; 32];

/// The owner's two keys for a sealed list. A list a box must read (the pieces
/// it pins) has none.
#[derive(Clone)]
pub struct Keys {
    pub seal: [u8; 32],
    pub cut: [u8; 32],
}

/// Where pages are kept. A page is put before anything names it.
pub trait Pages {
    fn get(&self, name: &Name) -> io::Result<Option<Vec<u8>>>;
    fn put(&mut self, name: &Name, bytes: &[u8]) -> io::Result<()>;
    /// A page read before, if this keeps any: opening and parsing one costs
    /// more than finding it
    fn kept(&self, _: &Name) -> Option<Arc<Page>> {
        None
    }
    fn keep(&self, _: &Name, _: Arc<Page>) {}
}

/// A page, opened and parsed
pub struct Page {
    level: u8,
    opens: Option<[u8; 32]>,
    items: Level,
}

#[derive(Debug)]
pub enum Error {
    Io(io::Error),
    /// no page to be had for the keys after `after`, up to `through`: unknown,
    /// never empty, and nothing is cleaned up on it
    Missing { after: Vec<u8>, through: Vec<u8> },
    /// a page or a root is not what names it
    Bad(&'static str),
    /// written by a newer app
    Newer,
    TooLarge,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Missing { .. } => write!(f, "a part of a list could not be had"),
            Error::Bad(what) => write!(f, "damaged list: {what}"),
            Error::Newer => write!(f, "written by a newer version: update the app"),
            Error::TooLarge => write!(f, "an item too large for a list"),
        }
    }
}
impl std::error::Error for Error {}
impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

/// What an item is: a kind, and its bytes. Unknown kinds are kept.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Value {
    pub kind: u8,
    pub bytes: Vec<u8>,
}

/// Puts, and with `None` deletes
pub type Changes = BTreeMap<Vec<u8>, Option<Value>>;

type Level = BTreeMap<Vec<u8>, Value>;

/// The pages a change added and dropped, for who keeps them alive
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Difference {
    pub added: BTreeSet<Name>,
    pub dropped: BTreeSet<Name>,
}

/// The small record a list is named by
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Root {
    /// items in the pages; changes not yet in pages are not counted
    count: u64,
    height: u8,
    top: Level,
    recent: Changes,
    /// what a newer app added and this one need not understand
    rest: Vec<u8>,
}

fn size(key: &[u8], value: Option<&Value>) -> usize {
    2 + key.len() + 3 + value.map_or(0, |v| v.bytes.len())
}

fn level_size(level: &Level) -> usize {
    level.iter().map(|(k, v)| size(k, Some(v))).sum()
}

fn put_item(out: &mut Vec<u8>, key: &[u8], value: &Value) {
    out.extend((key.len() as u16).to_le_bytes());
    out.extend(key);
    out.push(value.kind);
    out.extend((value.bytes.len() as u16).to_le_bytes());
    out.extend(&value.bytes);
}

struct Read<'a>(&'a [u8]);

impl<'a> Read<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        if n > self.0.len() {
            return Err(Error::Bad("cut short"));
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn array<const N: usize>(&mut self) -> Result<[u8; N], Error> {
        self.take(N)?.try_into().map_err(|_| Error::Bad("cut short"))
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.array::<1>()?[0])
    }
    fn u16(&mut self) -> Result<usize, Error> {
        Ok(u16::from_le_bytes(self.array()?).into())
    }
    fn long(&mut self) -> Result<&'a [u8], Error> {
        let n = self.u16()?;
        self.take(n)
    }
}

/// The line for a page: its name, the key that opens it, what is under it
struct Line {
    name: Name,
    opens: Option<[u8; 32]>,
    count: u64,
}

impl Line {
    fn value(&self) -> Value {
        let mut bytes = self.name.to_vec();
        bytes.extend(self.opens.iter().flatten());
        bytes.extend(self.count.to_le_bytes());
        Value { kind: 0, bytes }
    }

    fn of(value: &Value, sealed: bool) -> Result<Line, Error> {
        let mut r = Read(&value.bytes);
        let line = Line { name: r.array()?, opens: if sealed { Some(r.array()?) } else { None }, count: u64::from_le_bytes(r.array()?) };
        if !r.0.is_empty() {
            return Err(Error::Bad("a line too long"));
        }
        Ok(line)
    }
}

fn cipher(key: &[u8; 32]) -> (XChaCha20Poly1305, XNonce) {
    // the key is made from the content, so it seals one thing only
    (XChaCha20Poly1305::new(key.into()), XNonce::default())
}

/// Stores one page and returns its line
fn write_page(keys: Option<&Keys>, level: u8, items: &Level, under: u64, pages: &mut dyn Pages) -> Result<Line, Error> {
    let mut bytes = vec![level];
    for (k, v) in items {
        put_item(&mut bytes, k, v);
    }
    let opens = keys.map(|k| *blake3::keyed_hash(&k.seal, &bytes).as_bytes());
    if let Some(key) = &opens {
        let (c, nonce) = cipher(key);
        let tag = c.encrypt_in_place_detached(&nonce, &[], &mut bytes).map_err(|_| Error::Bad("could not seal"))?;
        bytes.extend_from_slice(&tag);
    }
    let name = *blake3::hash(&bytes).as_bytes();
    pages.put(&name, &bytes)?;
    Ok(Line { name, opens, count: under })
}

fn under(keys: Option<&Keys>, level: u8, items: &Level) -> Result<u64, Error> {
    if level == 0 {
        return Ok(items.len() as u64);
    }
    items.values().try_fold(0u64, |n, v| n.checked_add(Line::of(v, keys.is_some())?.count).ok_or(Error::Bad("counts")))
}

/// The page a line names, checked against the line on the way down
fn read_page(keys: Option<&Keys>, level: u8, after: &[u8], through: &[u8], value: &Value, pages: &dyn Pages) -> Result<Arc<Page>, Error> {
    let line = Line::of(value, keys.is_some())?;
    let missing = || Error::Missing { after: after.to_vec(), through: through.to_vec() };
    // what one line said of it holds for this one too, or it is read again
    let fits = |p: &Page| {
        p.level == level
            && p.opens == line.opens
            && p.items.first_key_value().is_some_and(|(k, _)| k.as_slice() > after)
            && p.items.last_key_value().is_some_and(|(k, _)| k == through)
            && under(keys, level, &p.items).is_ok_and(|n| n == line.count)
    };
    if let Some(page) = pages.kept(&line.name).filter(|p| fits(p)) {
        return Ok(page);
    }
    let mut bytes = pages.get(&line.name)?.ok_or_else(missing)?;
    // a box that gives a wrong page has not given the page
    if bytes.len() > MOST + TAG || blake3::hash(&bytes).as_bytes() != &line.name {
        return Err(missing());
    }
    if let Some(key) = &line.opens {
        let n = bytes.len().checked_sub(TAG).ok_or(Error::Bad("cut short"))?;
        let tag = bytes.split_off(n);
        let (c, nonce) = cipher(key);
        c.decrypt_in_place_detached(&nonce, &[], &mut bytes, tag.as_slice().into()).map_err(|_| Error::Bad("does not open"))?;
    }
    let mut r = Read(&bytes);
    if r.u8()? != level {
        return Err(Error::Bad("a page at the wrong depth"));
    }
    let mut items = Level::new();
    while !r.0.is_empty() {
        let key = r.long()?.to_vec();
        let value = Value { kind: r.u8()?, bytes: r.long()?.to_vec() };
        if items.last_key_value().is_some_and(|(last, _)| *last >= key) || key.as_slice() <= after {
            return Err(Error::Bad("out of order"));
        }
        items.insert(key, value);
    }
    if items.last_key_value().is_none_or(|(k, _)| k != through) || under(keys, level, &items)? != line.count {
        return Err(Error::Bad("a page unlike its line"));
    }
    let page = Arc::new(Page { level, opens: line.opens, items });
    pages.keep(&line.name, page.clone());
    Ok(page)
}

/// Gathers items into pages. Where one ends depends only on the items since the
/// last end.
struct Cutter<'a> {
    keys: Option<&'a Keys>,
    level: u8,
    held: Level,
    size: usize,
    lines: Vec<(Vec<u8>, Line)>,
}

impl<'a> Cutter<'a> {
    fn new(keys: Option<&'a Keys>, level: u8) -> Cutter<'a> {
        Cutter { keys, level, held: Level::new(), size: 0, lines: Vec::new() }
    }

    fn push(&mut self, key: Vec<u8>, value: Value, pages: &mut dyn Pages) -> Result<(), Error> {
        let len = size(&key, Some(&value));
        self.size += len;
        // the level is in the hash: the keys a level above are the ones that
        // ended pages below, and would else all end pages here too
        let mut hash = self.keys.map_or_else(blake3::Hasher::new, |k| blake3::Hasher::new_keyed(&k.cut));
        hash.update(&[self.level]).update(&key);
        let mut h = [0; 8];
        h.copy_from_slice(&hash.finalize().as_bytes()[..8]);
        // a chance in proportion to the item's size
        let says = u128::from(u64::from_le_bytes(h)) * ((AIM - LEAST) as u128) < (len as u128) << 64;
        self.held.insert(key, value);
        if self.size >= LEAST && (says || self.size > MOST - ITEM_MOST - 1) {
            self.end(pages)?;
        }
        Ok(())
    }

    fn end(&mut self, pages: &mut dyn Pages) -> Result<(), Error> {
        if let Some((last, _)) = self.held.last_key_value() {
            let last = last.clone();
            let under = under(self.keys, self.level, &self.held)?;
            let line = write_page(self.keys, self.level, &self.held, under, pages)?;
            self.lines.push((last, line));
            self.held.clear();
            self.size = 0;
        }
        Ok(())
    }
}

/// Walks the lines of one level of pages, reading the levels above as needed
struct Cursor<'a> {
    keys: Option<&'a Keys>,
    /// from the top down: a level's items, the key before them, where it is
    frames: Vec<(Level, Vec<u8>, Vec<u8>)>,
}

impl<'a> Cursor<'a> {
    fn line(&self) -> Option<(&Vec<u8>, &Value)> {
        let (level, _, at) = self.frames.last()?;
        level.get_key_value(at)
    }

    /// The key the page of the current line starts after
    fn after(&self) -> Vec<u8> {
        let Some((level, before, at)) = self.frames.last() else { return Vec::new() };
        level.range(..at.clone()).next_back().map_or_else(|| before.clone(), |(k, _)| k.clone())
    }

    /// Down to the lines of level `to`'s pages, toward `key`
    fn seek(root: &Root, keys: Option<&'a Keys>, to: u8, key: &[u8], pages: &dyn Pages) -> Result<Cursor<'a>, Error> {
        let mut cursor = Cursor { keys, frames: Vec::new() };
        let (mut items, mut before, mut level) = (root.top.clone(), Vec::new(), root.height);
        loop {
            let found = items.range(key.to_vec()..).next().or_else(|| items.last_key_value());
            let at = found.map(|(k, _)| k.clone()).ok_or(Error::Bad("an empty level"))?;
            cursor.frames.push((items, before, at));
            if level == to + 1 {
                return Ok(cursor);
            }
            level -= 1;
            before = cursor.after();
            let (through, value) = cursor.line().ok_or(Error::Bad("an empty level"))?;
            items = read_page(keys, level, &before, through, value, pages)?.items.clone();
        }
    }

    fn is_last(&self) -> bool {
        self.frames.iter().all(|(level, _, at)| level.last_key_value().is_some_and(|(k, _)| k == at))
    }

    /// The next line, in the same level of pages `to`; not to be called on the last
    fn next(&mut self, to: u8, pages: &dyn Pages) -> Result<(), Error> {
        let mut popped = 0u8;
        let next = loop {
            let (level, _, at) = self.frames.last().ok_or(Error::Bad("past the end"))?;
            let after = (std::ops::Bound::Excluded(at.clone()), std::ops::Bound::Unbounded);
            match level.range(after).next() {
                Some((k, _)) => break k.clone(),
                None => {
                    self.frames.pop();
                    popped += 1;
                }
            }
        };
        if let Some(frame) = self.frames.last_mut() {
            frame.2 = next;
        }
        for level in (to + 1..=to + popped).rev() {
            let before = self.after();
            let (through, value) = self.line().ok_or(Error::Bad("an empty level"))?;
            let items = read_page(self.keys, level, &before, through, value, pages)?.items.clone();
            let at = items.first_key_value().map(|(k, _)| k.clone()).ok_or(Error::Bad("an empty page"))?;
            self.frames.push((items, before, at));
        }
        Ok(())
    }
}

/// Cuts again the pages of `level` that `changes` fall in, and returns what
/// that changes a level up
fn recut(root: &Root, keys: Option<&Keys>, level: u8, changes: &Changes, pages: &mut dyn Pages, diff: &mut Difference) -> Result<Changes, Error> {
    let mut up = Changes::new();
    let mut added = BTreeMap::new();
    let mut todo = changes.iter().peekable();
    while let Some(&(first, _)) = todo.peek() {
        let mut cursor = Cursor::seek(root, keys, level, first, pages)?;
        let mut cutter = Cutter::new(keys, level);
        loop {
            let after = cursor.after();
            let (through, value) = cursor.line().map(|(k, v)| (k.clone(), v.clone())).ok_or(Error::Bad("an empty level"))?;
            let items = read_page(keys, level, &after, &through, &value, pages)?.items.clone();
            diff.dropped.insert(Line::of(&value, keys.is_some())?.name);
            up.insert(through.clone(), None);
            let last = cursor.is_last();
            let mut old = items.into_iter().peekable();
            loop {
                let change = todo.peek().filter(|(k, _)| last || **k <= through);
                let take_old = match (old.peek(), change) {
                    (Some((o, _)), Some((c, _))) => o < *c,
                    (Some(_), None) => true,
                    (None, Some(_)) => false,
                    (None, None) => break,
                };
                if take_old {
                    if let Some((k, v)) = old.next() {
                        cutter.push(k, v, pages)?;
                    }
                } else if let Some((k, v)) = todo.next() {
                    if old.peek().is_some_and(|(o, _)| o == k) {
                        old.next();
                    }
                    if let Some(v) = v {
                        cutter.push(k.clone(), v.clone(), pages)?;
                    }
                }
            }
            // where an old end is an end again, the pages after stay as they are
            if last || cutter.held.is_empty() {
                break;
            }
            cursor.next(level, pages)?;
        }
        cutter.end(pages)?;
        for (key, line) in cutter.lines {
            added.insert(key, line);
        }
    }
    for (key, line) in added {
        diff.added.insert(line.name);
        up.insert(key, Some(line.value()));
    }
    Ok(up)
}

impl Root {
    /// Items in the pages; changes waiting in the root are not counted
    pub fn count(&self) -> u64 {
        self.count
    }

    /// Takes `changes`. They wait in the root until there are enough of them to
    /// be worth writing pages for.
    pub fn change(&mut self, keys: Option<&Keys>, changes: Changes, pages: &mut dyn Pages) -> Result<Difference, Error> {
        for (k, v) in &changes {
            if k.is_empty() || k.len() > KEY_MOST || size(k, v.as_ref()) > ITEM_MOST {
                return Err(Error::TooLarge);
            }
        }
        let mut next = self.clone();
        next.recent.extend(changes);
        let waiting: usize = next.recent.iter().map(|(k, v)| size(k, v.as_ref())).sum();
        let diff = if waiting > RECENT { next.flush(keys, pages)? } else { Difference::default() };
        *self = next;
        Ok(diff)
    }

    /// The list of `items`, which come in order of their keys: what changing
    /// an empty one gives, without holding them all a second time
    pub fn of(keys: Option<&Keys>, items: impl IntoIterator<Item = (Vec<u8>, Value)>, pages: &mut dyn Pages) -> Result<Root, Error> {
        let mut root = Root::default();
        let mut cutter = Cutter::new(keys, 0);
        let mut last: Option<Vec<u8>> = None;
        for (key, value) in items {
            if key.is_empty() || key.len() > KEY_MOST || size(&key, Some(&value)) > ITEM_MOST {
                return Err(Error::TooLarge);
            }
            if last.as_ref().is_some_and(|l| *l >= key) {
                return Err(Error::Bad("out of order"));
            }
            last = Some(key.clone());
            cutter.push(key, value, pages)?;
            root.count += 1;
        }
        // a list the root can hold has no pages
        if cutter.lines.is_empty() && level_size(&cutter.held) <= TOP {
            root.top = cutter.held;
            return Ok(root);
        }
        cutter.end(pages)?;
        root.top = cutter.lines.into_iter().map(|(k, line)| (k, line.value())).collect();
        root.height = 1;
        root.grow(keys, pages, &mut Difference::default())?;
        Ok(root)
    }

    /// The root holds the lowest level that fits it
    fn grow(&mut self, keys: Option<&Keys>, pages: &mut dyn Pages, diff: &mut Difference) -> Result<(), Error> {
        while level_size(&self.top) > TOP {
            if self.height >= LEVELS {
                return Err(Error::TooLarge);
            }
            let mut cutter = Cutter::new(keys, self.height);
            for (k, v) in std::mem::take(&mut self.top) {
                cutter.push(k, v, pages)?;
            }
            cutter.end(pages)?;
            for (k, line) in cutter.lines {
                diff.added.insert(line.name);
                self.top.insert(k, line.value());
            }
            self.height += 1;
        }
        Ok(())
    }

    /// Puts the changes that wait into pages. On an error nothing is changed.
    pub fn flush(&mut self, keys: Option<&Keys>, pages: &mut dyn Pages) -> Result<Difference, Error> {
        let mut diff = Difference::default();
        if self.recent.is_empty() {
            return Ok(diff);
        }
        let mut next = self.clone();
        let mut changes = std::mem::take(&mut next.recent);
        let mut level = 0;
        while level < self.height && !changes.is_empty() {
            changes = recut(self, keys, level, &changes, pages, &mut diff)?;
            level += 1;
        }
        for (k, v) in changes {
            match v {
                Some(v) => next.top.insert(k, v),
                None => next.top.remove(&k),
            };
        }
        if next.top.is_empty() {
            next.height = 0;
        }
        next.grow(keys, pages, &mut diff)?;
        while next.height > 0 && next.top.len() == 1 {
            let Some((through, value)) = next.top.first_key_value() else { break };
            let items = read_page(keys, next.height - 1, &[], through, value, pages)?.items.clone();
            if level_size(&items) > TOP {
                break;
            }
            let name = Line::of(value, keys.is_some())?.name;
            if !diff.added.remove(&name) {
                diff.dropped.insert(name);
            }
            next.top = items;
            next.height -= 1;
        }
        // one cut again as it was is neither
        let same: Vec<Name> = diff.added.intersection(&diff.dropped).copied().collect();
        for name in same {
            diff.added.remove(&name);
            diff.dropped.remove(&name);
        }
        next.count = under(keys, next.height, &next.top)?;
        *self = next;
        Ok(diff)
    }

    /// One key: a page a level
    pub fn get(&self, keys: Option<&Keys>, key: &[u8], pages: &dyn Pages) -> Result<Option<Value>, Error> {
        if let Some(change) = self.recent.get(key) {
            return Ok(change.clone());
        }
        let (mut items, mut after, mut level) = (self.top.clone(), Vec::new(), self.height);
        while level > 0 {
            let Some((through, value)) = items.range(key.to_vec()..).next() else { return Ok(None) };
            let below = items.range(..through.clone()).next_back().map_or_else(|| after.clone(), |(k, _)| k.clone());
            level -= 1;
            items = read_page(keys, level, &below, through, value, pages)?.items.clone();
            after = below;
        }
        Ok(items.get(key).cloned())
    }

    /// The names of every page under this root. Leaf pages are not read.
    pub fn pages(&self, keys: Option<&Keys>, pages: &dyn Pages) -> Result<BTreeSet<Name>, Error> {
        fn under(keys: Option<&Keys>, pages: &dyn Pages, level: u8, after: &[u8], items: &Level, names: &mut BTreeSet<Name>) -> Result<(), Error> {
            let mut before = after.to_vec();
            for (key, value) in items {
                names.insert(Line::of(value, keys.is_some())?.name);
                if level > 1 {
                    let below = read_page(keys, level - 1, &before, key, value, pages)?;
                    under(keys, pages, level - 1, &before, &below.items, names)?;
                }
                before.clone_from(key);
            }
            Ok(())
        }
        let mut names = BTreeSet::new();
        if self.height > 0 {
            under(keys, pages, self.height, &[], &self.top, &mut names)?;
        }
        Ok(names)
    }

    /// Every item in order, a page at a time
    pub fn each(&self, keys: Option<&Keys>, pages: &dyn Pages, f: &mut dyn FnMut(&[u8], &Value)) -> Result<(), Error> {
        self.scan(keys, &[], pages, &mut |k, v| {
            f(k, v);
            true
        })
    }

    /// The items from `from` on, in order, until `f` says to stop
    pub fn scan(&self, keys: Option<&Keys>, from: &[u8], pages: &dyn Pages, f: &mut dyn FnMut(&[u8], &Value) -> bool) -> Result<(), Error> {
        struct Walk<'a> {
            keys: Option<&'a Keys>,
            pages: &'a dyn Pages,
            from: &'a [u8],
            recent: std::iter::Peekable<std::collections::btree_map::Range<'a, Vec<u8>, Option<Value>>>,
        }
        impl Walk<'_> {
            /// false once told to stop
            fn level(&mut self, level: u8, after: &[u8], items: &Level, f: &mut dyn FnMut(&[u8], &Value) -> bool) -> Result<bool, Error> {
                // what ends before `from` is not looked at, nor its page read
                let mut before = items.range::<[u8], _>((Unbounded, Excluded(self.from))).next_back().map_or_else(|| after.to_vec(), |(k, _)| k.clone());
                for (key, value) in items.range::<[u8], _>((Included(self.from), Unbounded)) {
                    if level > 0 {
                        let below = read_page(self.keys, level - 1, &before, key, value, self.pages)?;
                        if !self.level(level - 1, &before, &below.items, f)? {
                            return Ok(false);
                        }
                    } else {
                        let mut replaced = false;
                        while let Some((k, v)) = self.recent.next_if(|(k, _)| *k <= key) {
                            replaced |= k == key;
                            if v.as_ref().is_some_and(|v| !f(k, v)) {
                                return Ok(false);
                            }
                        }
                        if !replaced && !f(key, value) {
                            return Ok(false);
                        }
                    }
                    before.clone_from(key);
                }
                Ok(true)
            }
        }
        let recent = self.recent.range::<[u8], _>((Included(from), Unbounded)).peekable();
        let mut walk = Walk { keys, pages, from, recent };
        if walk.level(self.height, &[], &self.top, f)? {
            for (k, v) in walk.recent {
                if v.as_ref().is_some_and(|v| !f(k, v)) {
                    break;
                }
            }
        }
        Ok(())
    }

    /// To go inside what signs it
    pub fn encode(&self) -> Vec<u8> {
        // format, what a reader must understand (nothing yet), the cut rule
        let mut out = vec![FORMAT, 0, CUT_RULE, self.height];
        out.extend(self.count.to_le_bytes());
        out.extend((self.top.len() as u32).to_le_bytes());
        for (k, v) in &self.top {
            put_item(&mut out, k, v);
        }
        out.extend((self.recent.len() as u32).to_le_bytes());
        for (k, v) in &self.recent {
            out.push(v.is_some().into());
            put_item(&mut out, k, v.as_ref().unwrap_or(&Value { kind: 0, bytes: Vec::new() }));
        }
        out.extend(&self.rest);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<Root, Error> {
        let mut r = Read(bytes);
        let (format, must, rule, height) = (r.u8()?, r.u8()?, r.u8()?, r.u8()?);
        if format != FORMAT || must != 0 || rule != CUT_RULE {
            return Err(Error::Newer);
        }
        if height > LEVELS {
            return Err(Error::Bad("too deep"));
        }
        let count = u64::from_le_bytes(r.array()?);
        let mut root = Root { count, height, ..Root::default() };
        for _ in 0..u32::from_le_bytes(r.array()?) {
            let key = r.long()?.to_vec();
            let value = Value { kind: r.u8()?, bytes: r.long()?.to_vec() };
            root.top.insert(key, value);
        }
        for _ in 0..u32::from_le_bytes(r.array()?) {
            let present = r.u8()? != 0;
            let key = r.long()?.to_vec();
            let value = Value { kind: r.u8()?, bytes: r.long()?.to_vec() };
            root.recent.insert(key, present.then_some(value));
        }
        root.rest = r.0.to_vec();
        Ok(root)
    }
}

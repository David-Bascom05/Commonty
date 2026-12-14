//! Sorted lists of any length as a tree of content-addressed pages on disk.
//! A small root (`Tree`) names its top pages by digest; every page is read and
//! checked one at a time, so memory is a page per tree level however long the
//! list grows. Pages are written and flushed before the root that names them is
//! published, so the root's own atomic write is the commit point.
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{cmp::Ordering, fs, io, io::Write, path::{Path, PathBuf}};

/// Page size: a lookup reads one page per level.
pub const PAGE: usize = 128 * 1024;
/// One item's JSON, so every page holds several and the tree narrows.
pub const ITEM: usize = PAGE / 8;
const READ_LIMIT: u64 = (PAGE + ITEM + 64) as u64;

fn bad(s: impl ToString) -> io::Error { io::Error::new(io::ErrorKind::InvalidData, s.to_string()) }

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageRef<T> {
    pub first: T,
    pub digest: String,
    pub len: u32,
    pub count: u64,
}

/// The root of a list: the pages at `height` it names, in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tree<T> {
    pub count: u64,
    pub height: u8,
    pub roots: Vec<PageRef<T>>,
}

impl<T> Default for Tree<T> {
    fn default() -> Self { Self { count: 0, height: 0, roots: Vec::new() } }
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Page<I> {
    level: u8,
    items: Vec<I>,
}

pub trait PageSink {
    fn put(&mut self, digest: &[u8; 32], bytes: &[u8]) -> io::Result<()>;
}
pub trait PageSource {
    /// The raw bytes; the caller checks length and digest.
    fn get(&self, digest: &str, len: u32) -> io::Result<Vec<u8>>;
}

/// Pages kept only in memory, for tests and for hashing a list without storing it.
#[derive(Default)]
pub struct MemoryPages(pub std::collections::BTreeMap<String, Vec<u8>>);
impl PageSink for MemoryPages {
    fn put(&mut self, digest: &[u8; 32], bytes: &[u8]) -> io::Result<()> { self.0.insert(hex::encode(digest), bytes.to_vec()); Ok(()) }
}
impl PageSource for MemoryPages {
    fn get(&self, digest: &str, _len: u32) -> io::Result<Vec<u8>> { self.0.get(digest).cloned().ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "page absent")) }
}

/// A directory of pages, one file each named by digest. Each page is written to
/// a temporary name, flushed and renamed; `seal` flushes the directory itself.
pub struct PageDir<'a> {
    pub dir: PathBuf,
    pub faults: Option<&'a crate::boxes::Faults>,
}
impl<'a> PageDir<'a> {
    pub fn new(dir: impl Into<PathBuf>, faults: Option<&'a crate::boxes::Faults>) -> Self { Self { dir: dir.into(), faults } }
    fn step(&self) -> io::Result<()> { self.faults.map_or(Ok(()), |f| f.step()) }
    /// Flush the directory entries of every page, before a root names them.
    pub fn seal(&self) -> io::Result<()> {
        self.step()?;
        fs::create_dir_all(&self.dir)?;
        fs::File::open(&self.dir)?.sync_all()?;
        if let Some(parent) = self.dir.parent() { fs::File::open(parent)?.sync_all()?; }
        self.step()
    }
}
impl PageSink for PageDir<'_> {
    fn put(&mut self, digest: &[u8; 32], bytes: &[u8]) -> io::Result<()> {
        let name = hex::encode(digest);
        let dest = self.dir.join(&name);
        if crate::nofollow::exists(&dest)? { return Ok(()); }
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.dir)?;
        let tmp = self.dir.join(format!("{name}.tmp"));
        self.step()?;
        let mut options = fs::OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&tmp)?;
        let half = bytes.len() / 2;
        file.write_all(&bytes[..half])?;
        self.step()?;
        file.write_all(&bytes[half..])?;
        file.sync_all()?;
        drop(file);
        self.step()?;
        fs::rename(&tmp, &dest)?;
        crate::note_change(&dest);
        crate::note_change(&tmp);
        self.step()
    }
}
impl PageSource for PageDir<'_> {
    fn get(&self, digest: &str, _len: u32) -> io::Result<Vec<u8>> {
        if digest.len() != 64 || !digest.bytes().all(|b| b.is_ascii_hexdigit()) { return Err(bad("invalid page name")); }
        crate::boxes::read_blob(&self.dir.join(digest), READ_LIMIT)
    }
}

/// A source that reports each page's size as it is read.
pub struct Paced<'a, 'p> { pub inner: &'a dyn PageSource, pub pace: std::cell::RefCell<&'p mut dyn FnMut(usize)> }
impl PageSource for Paced<'_, '_> {
    fn get(&self, digest: &str, len: u32) -> io::Result<Vec<u8>> { let bytes = self.inner.get(digest, len)?; (self.pace.borrow_mut())(bytes.len()); Ok(bytes) }
}

fn checked_page(src: &dyn PageSource, digest: &str, len: u32) -> io::Result<Vec<u8>> {
    let bytes = src.get(digest, len)?;
    if bytes.len() != len as usize || blake3::hash(&bytes).to_hex().as_str() != digest { return Err(bad("page does not match its reference")); }
    Ok(bytes)
}

struct Level<T> {
    buf: Vec<u8>,
    first: Option<T>,
    count: u64,
    items: usize,
    flushed: u64,
}

/// Writes a strictly increasing sequence as pages, holding one page per level.
pub struct Builder<'a, T> {
    sink: &'a mut dyn PageSink,
    levels: Vec<Level<T>>,
    count: u64,
    last: Option<T>,
}

impl<'a, T: Serialize + DeserializeOwned + Ord + Clone> Builder<'a, T> {
    pub fn new(sink: &'a mut dyn PageSink) -> Self { Self { sink, levels: Vec::new(), count: 0, last: None } }
    pub fn count(&self) -> u64 { self.count }
    pub fn push(&mut self, item: T) -> io::Result<()> {
        if self.last.as_ref().is_some_and(|last| *last >= item) { return Err(io::Error::new(io::ErrorKind::InvalidInput, "paged list items out of order")); }
        let json = serde_json::to_vec(&item).map_err(bad)?;
        if json.len() > ITEM { return Err(bad("paged list item exceeds its budget")); }
        self.count = self.count.checked_add(1).ok_or_else(|| bad("paged list count overflow"))?;
        self.add(0, json, item.clone(), 1)?;
        self.last = Some(item);
        Ok(())
    }
    fn add(&mut self, level: usize, json: Vec<u8>, first: T, count: u64) -> io::Result<()> {
        if self.levels.len() == level { self.levels.push(Level { buf: Vec::new(), first: None, count: 0, items: 0, flushed: 0 }); }
        if self.levels[level].items > 0 && self.levels[level].buf.len() + json.len() + 1 > PAGE { self.flush(level)?; }
        let l = &mut self.levels[level];
        if l.items > 0 { l.buf.push(b','); }
        l.buf.extend(json);
        if l.first.is_none() { l.first = Some(first); }
        l.count = l.count.checked_add(count).ok_or_else(|| bad("paged list count overflow"))?;
        l.items += 1;
        Ok(())
    }
    fn flush(&mut self, level: usize) -> io::Result<()> {
        let l = &mut self.levels[level];
        let mut bytes = format!("{{\"level\":{level},\"items\":[").into_bytes();
        bytes.extend(&l.buf);
        bytes.extend(b"]}");
        let first = l.first.take().ok_or_else(|| bad("empty page"))?;
        let count = l.count;
        l.buf.clear();
        l.count = 0;
        l.items = 0;
        l.flushed += 1;
        let digest = *blake3::hash(&bytes).as_bytes();
        self.sink.put(&digest, &bytes)?;
        let reference = PageRef { first: first.clone(), digest: hex::encode(digest), len: u32::try_from(bytes.len()).map_err(bad)?, count };
        let json = serde_json::to_vec(&reference).map_err(bad)?;
        self.add(level + 1, json, first, count)
    }
    pub fn finish(mut self) -> io::Result<Tree<T>> {
        if self.count == 0 { return Ok(Tree::default()); }
        let mut i = 0;
        loop {
            let top = i + 1 == self.levels.len();
            if top && i > 0 && self.levels[i].flushed == 0 {
                let mut list = b"[".to_vec();
                list.extend(&self.levels[i].buf);
                list.push(b']');
                let roots: Vec<PageRef<T>> = serde_json::from_slice(&list).map_err(bad)?;
                return Ok(Tree { count: self.count, height: u8::try_from(i - 1).map_err(bad)?, roots });
            }
            if self.levels[i].items > 0 { self.flush(i)?; }
            i += 1;
        }
    }
}

enum Frame<T> {
    Refs { refs: Vec<PageRef<T>>, at: usize, level: u8 },
    Items { items: Vec<T>, at: usize },
}

/// Reads a tree in order from a position, one page per level resident. Every
/// page is checked against its reference: digest, level, first item, count,
/// and order across pages.
pub struct Cursor<'a, T> {
    src: &'a dyn PageSource,
    stack: Vec<Frame<T>>,
    last: Option<T>,
    read: u64,
}

impl<'a, T: Serialize + DeserializeOwned + Ord + Clone> Cursor<'a, T> {
    /// Positioned at the first item not `Less` by `cmp` (items compared to a target).
    pub fn seek(src: &'a dyn PageSource, tree: &Tree<T>, cmp: &dyn Fn(&T) -> Ordering) -> io::Result<Self> {
        let mut cursor = Self { src, stack: Vec::new(), last: None, read: 0 };
        if tree.roots.is_empty() { return Ok(cursor); }
        if tree.count == 0 || tree.roots.iter().try_fold(0u64, |n, r| n.checked_add(r.count)) != Some(tree.count) { return Err(bad("paged list root count mismatch")); }
        let at = Self::choose(&tree.roots, cmp);
        cursor.stack.push(Frame::Refs { refs: tree.roots.clone(), at, level: tree.height });
        cursor.descend(Some(cmp))?;
        Ok(cursor)
    }
    pub fn start(src: &'a dyn PageSource, tree: &Tree<T>) -> io::Result<Self> { Self::seek(src, tree, &|_| Ordering::Greater) }
    /// Bytes of pages read so far.
    pub fn read_bytes(&self) -> u64 { self.read }
    fn choose(refs: &[PageRef<T>], cmp: &dyn Fn(&T) -> Ordering) -> usize {
        refs.partition_point(|r| cmp(&r.first) == Ordering::Less).saturating_sub(1)
    }
    // load the child named by the top Refs frame, and on down to a leaf
    fn descend(&mut self, cmp: Option<&dyn Fn(&T) -> Ordering>) -> io::Result<()> {
        loop {
            let Some(Frame::Refs { refs, at, level }) = self.stack.last() else { return Ok(()) };
            let reference = refs[*at].clone();
            let level = *level;
            let bytes = checked_page(self.src, &reference.digest, reference.len)?;
            self.read += bytes.len() as u64;
            if level == 0 {
                let page: Page<T> = serde_json::from_slice(&bytes).map_err(bad)?;
                if page.level != 0 || page.items.len() as u64 != reference.count || page.items.first() != Some(&reference.first) { return Err(bad("paged list leaf does not match its reference")); }
                let at = cmp.map_or(0, |cmp| page.items.partition_point(|x| cmp(x) == Ordering::Less));
                self.stack.push(Frame::Items { items: page.items, at });
                return Ok(());
            }
            let page: Page<PageRef<T>> = serde_json::from_slice(&bytes).map_err(bad)?;
            let total = page.items.iter().try_fold(0u64, |n, r| n.checked_add(r.count));
            if page.level != level || page.items.is_empty() || total != Some(reference.count) || page.items[0].first != reference.first { return Err(bad("paged list node does not match its reference")); }
            let at = cmp.map_or(0, |cmp| Self::choose(&page.items, cmp));
            self.stack.push(Frame::Refs { refs: page.items, at, level: level - 1 });
        }
    }
    fn advance(&mut self) -> io::Result<Option<T>> {
        loop {
            match self.stack.last_mut() {
                None => return Ok(None),
                Some(Frame::Items { items, at }) => {
                    if *at < items.len() {
                        let item = items[*at].clone();
                        *at += 1;
                        if self.last.as_ref().is_some_and(|last| *last >= item) { return Err(bad("paged list out of order")); }
                        self.last = Some(item.clone());
                        return Ok(Some(item));
                    }
                    self.stack.pop();
                }
                Some(Frame::Refs { refs, at, .. }) => {
                    *at += 1;
                    if *at < refs.len() { self.descend(None)?; } else { self.stack.pop(); }
                }
            }
        }
    }
}

impl<T: Serialize + DeserializeOwned + Ord + Clone> Iterator for Cursor<'_, T> {
    type Item = io::Result<T>;
    fn next(&mut self) -> Option<io::Result<T>> {
        match self.advance() {
            Ok(v) => v.map(Ok),
            Err(e) => { self.stack.clear(); Some(Err(e)) }
        }
    }
}

/// Every item equal to the target by `cmp`, in order.
pub fn equal_range<T: Serialize + DeserializeOwned + Ord + Clone>(src: &dyn PageSource, tree: &Tree<T>, cmp: &dyn Fn(&T) -> Ordering) -> io::Result<Vec<T>> {
    let mut out = Vec::new();
    for item in Cursor::seek(src, tree, cmp)? {
        let item = item?;
        if cmp(&item) != Ordering::Equal { break; }
        out.push(item);
    }
    Ok(out)
}

/// Two increasing sequences as one, equal items once.
pub struct Merge<A: Iterator, B: Iterator> {
    a: std::iter::Peekable<A>,
    b: std::iter::Peekable<B>,
}
pub fn merge<T: Ord, A: Iterator<Item = io::Result<T>>, B: Iterator<Item = io::Result<T>>>(a: A, b: B) -> Merge<A, B> { Merge { a: a.peekable(), b: b.peekable() } }
impl<T: Ord, A: Iterator<Item = io::Result<T>>, B: Iterator<Item = io::Result<T>>> Iterator for Merge<A, B> {
    type Item = io::Result<T>;
    fn next(&mut self) -> Option<io::Result<T>> {
        let order = match (self.a.peek(), self.b.peek()) {
            (None, None) => return None,
            (Some(Err(_)), _) | (Some(_), None) => Ordering::Less,
            (_, Some(Err(_))) | (None, Some(_)) => Ordering::Greater,
            (Some(Ok(x)), Some(Ok(y))) => x.cmp(y),
        };
        match order {
            Ordering::Less => self.a.next(),
            Ordering::Greater => self.b.next(),
            Ordering::Equal => { self.b.next(); self.a.next() }
        }
    }
}

/// Build a tree from any sequence already in increasing order.
pub fn build<T: Serialize + DeserializeOwned + Ord + Clone>(sink: &mut dyn PageSink, items: impl IntoIterator<Item = io::Result<T>>) -> io::Result<Tree<T>> {
    let mut builder = Builder::new(sink);
    for item in items { builder.push(item?)?; }
    builder.finish()
}

/// Every page a tree names, children before their parent, one level resident.
pub fn visit_pages<T: Serialize + DeserializeOwned + Ord + Clone>(src: &dyn PageSource, tree: &Tree<T>, visit: &mut dyn FnMut(&str) -> io::Result<()>) -> io::Result<()> {
    fn walk<T: DeserializeOwned>(src: &dyn PageSource, reference: &PageRef<T>, level: u8, visit: &mut dyn FnMut(&str) -> io::Result<()>) -> io::Result<()> {
        if level > 0 {
            let page: Page<PageRef<T>> = serde_json::from_slice(&checked_page(src, &reference.digest, reference.len)?).map_err(bad)?;
            for child in &page.items { walk(src, child, level - 1, visit)?; }
        }
        visit(&reference.digest)
    }
    for reference in &tree.roots { walk(src, reference, tree.height, visit)?; }
    Ok(())
}

/// Remove every entry of `parent` but `keep`, a bounded number of files per
/// call; returns whether nothing else is left. Used after a new root is durable.
pub fn remove_other_generations(parent: &Path, keep: Option<&str>, budget: usize) -> io::Result<bool> {
    let entries = match crate::nofollow::read_dir(parent) { Ok(v) => v, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(true), Err(e) => return Err(e) };
    let mut removed = 0;
    for entry in entries {
        let entry = entry?;
        if keep.is_some_and(|keep| entry.file_name() == std::ffi::OsStr::new(keep)) { continue; }
        let path = entry.path();
        if entry.file_type()?.is_dir() {
            for child in crate::nofollow::read_dir(&path)? {
                if removed >= budget { return Ok(false); }
                crate::nofollow::remove_file(child?.path())?;
                removed += 1;
            }
            crate::nofollow::remove_dir(&path)?;
        } else {
            if removed >= budget { return Ok(false); }
            crate::nofollow::remove_file(&path)?;
            removed += 1;
        }
    }
    if removed > 0 { fs::File::open(parent)?.sync_all()?; }
    Ok(true)
}

/// A sequence a callback produces: it calls its argument once per item.
pub type Produce<'a, T> = &'a mut dyn FnMut(&mut dyn FnMut(T) -> io::Result<()>) -> io::Result<()>;
/// Sort any sequence into a tree, equal items once, holding at most `run`
/// items: sorted runs go to scratch pages under `scratch` (removed after),
/// then merge, one page per run resident.
pub fn sort<T: Serialize + DeserializeOwned + Ord + Clone>(sink: &mut dyn PageSink, scratch: &Path, run: usize, items: Produce<'_, T>) -> io::Result<Tree<T>> {
    let mut sorter = Sorter::new(scratch, run);
    items(&mut |item| sorter.push(item))?;
    sorter.finish(sink)
}

/// The same, fed one item at a time: `push` as items come, `finish` once.
/// Dropped unfinished, it removes its scratch pages.
pub struct Sorter<T> {
    run: usize,
    buffer: Vec<T>,
    runs: Vec<Tree<T>>,
    scratch: PathBuf,
    pushed: u64,
}
impl<T: Serialize + DeserializeOwned + Ord + Clone> Sorter<T> {
    pub fn new(scratch: &Path, run: usize) -> Self { Self { run: run.max(1), buffer: Vec::new(), runs: Vec::new(), scratch: scratch.to_path_buf(), pushed: 0 } }
    /// Items pushed so far, repeats included.
    pub fn pushed(&self) -> u64 { self.pushed }
    pub fn push(&mut self, item: T) -> io::Result<()> {
        self.buffer.push(item);
        self.pushed += 1;
        if self.buffer.len() >= self.run { self.spill()?; }
        Ok(())
    }
    fn spill(&mut self) -> io::Result<()> {
        self.buffer.sort();
        self.buffer.dedup();
        let mut pages = PageDir::new(&self.scratch, None);
        self.runs.push(build(&mut pages, self.buffer.drain(..).map(Ok))?);
        Ok(())
    }
    pub fn finish(mut self, sink: &mut dyn PageSink) -> io::Result<Tree<T>> {
        let tree = if self.runs.is_empty() {
            let mut buffer = std::mem::take(&mut self.buffer);
            buffer.sort();
            buffer.dedup();
            build(sink, buffer.into_iter().map(Ok))
        } else {
            if !self.buffer.is_empty() { self.spill()?; }
            let source = PageDir::new(&self.scratch, None);
            let mut cursors = self.runs.iter().map(|t| Cursor::start(&source, t).map(|c| c.peekable())).collect::<io::Result<Vec<_>>>()?;
            let mut builder = Builder::new(sink);
            loop {
                let mut least: Option<T> = None;
                for c in cursors.iter_mut() {
                    match c.peek() {
                        Some(Err(_)) => return Err(c.next().and_then(|r| r.err()).unwrap_or_else(|| io::Error::other("paged merge"))),
                        Some(Ok(x)) if least.as_ref().is_none_or(|l| x < l) => least = Some(x.clone()),
                        _ => {}
                    }
                }
                let Some(least) = least else { break };
                for c in cursors.iter_mut() { if matches!(c.peek(), Some(Ok(x)) if *x == least) { c.next(); } }
                builder.push(least)?;
            }
            builder.finish()
        };
        self.clean()?;
        tree
    }
    fn clean(&mut self) -> io::Result<()> {
        self.runs.clear();
        remove_other_generations(&self.scratch, None, usize::MAX)?;
        match crate::nofollow::remove_dir(&self.scratch) { Ok(()) => Ok(()), Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()), Err(e) => Err(e) }
    }
}
impl<T> Drop for Sorter<T> {
    fn drop(&mut self) {
        if !self.runs.is_empty() {
            let _ = remove_other_generations(&self.scratch, None, usize::MAX);
            let _ = crate::nofollow::remove_dir(&self.scratch);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree_of(n: u32) -> (MemoryPages, Tree<(String, u32)>) {
        let mut pages = MemoryPages::default();
        let tree = build(&mut pages, (0..n).map(|i| Ok((format!("name/{i:08}"), i)))).unwrap();
        (pages, tree)
    }

    #[test]
    fn a_built_list_reads_back_whole_and_from_any_position() {
        for n in [0, 1, 2, 3000, 40_000] {
            let (pages, tree) = tree_of(n);
            assert_eq!(tree.count, n as u64);
            let all: Vec<_> = Cursor::start(&pages, &tree).unwrap().map(|r| r.unwrap().1).collect();
            assert_eq!(all, (0..n).collect::<Vec<_>>());
            for probe in [0, n / 3, n.saturating_sub(1), n] {
                let target = format!("name/{probe:08}");
                let found = equal_range(&pages, &tree, &|x: &(String, u32)| x.0.as_str().cmp(&target)).unwrap();
                assert_eq!(found.len(), usize::from(probe < n));
                let rest = Cursor::seek(&pages, &tree, &|x: &(String, u32)| x.0.as_str().cmp(&target)).unwrap().count();
                assert_eq!(rest as u32, n.saturating_sub(probe));
            }
        }
        // long keys narrow the fan-out, so a few thousand items need inner pages
        let mut pages = MemoryPages::default();
        let long = |i: u32| (format!("{i:08}/{}", "x".repeat(4000)), i);
        let tree = build(&mut pages, (0..3000).map(|i| Ok(long(i)))).unwrap();
        assert!(tree.height >= 1, "height {}", tree.height);
        let target = long(2999).0;
        let mut rest = Cursor::seek(&pages, &tree, &|x: &(String, u32)| x.0.cmp(&target)).unwrap();
        assert_eq!(rest.next().unwrap().unwrap().1, 2999);
        assert!(rest.next().is_none());
        assert_eq!(Cursor::start(&pages, &tree).unwrap().count(), 3000);
    }

    #[test]
    fn duplicates_of_a_key_across_pages_are_all_found() {
        let mut pages = MemoryPages::default();
        let items = (0..20_000u32).map(|i| Ok((format!("k{:03}", i / 5000), i)));
        let tree = build(&mut pages, items).unwrap();
        let found = equal_range(&pages, &tree, &|x: &(String, u32)| x.0.as_str().cmp("k002")).unwrap();
        assert_eq!(found.len(), 5000);
        assert_eq!(found.first().unwrap().1, 10_000);
    }

    #[test]
    fn out_of_order_input_and_altered_pages_are_refused() {
        let mut pages = MemoryPages::default();
        assert!(build(&mut pages, [Ok((String::from("b"), 1)), Ok((String::from("a"), 2))]).is_err());
        assert!(build(&mut pages, [Ok((String::from("a"), 1)), Ok((String::from("a"), 1))]).is_err());
        let (mut pages, tree) = tree_of(10_000);
        let victim = pages.0.keys().nth(1).unwrap().clone();
        pages.0.get_mut(&victim).unwrap()[20] ^= 1;
        assert!(Cursor::start(&pages, &tree).unwrap().any(|r| r.is_err()));
    }

    #[test]
    fn an_external_sort_spills_runs_and_merges_them() {
        let dir = tempfile::tempdir().unwrap();
        let mut pages = MemoryPages::default();
        let tree = sort(&mut pages, &dir.path().join("scratch"), 1000, &mut |f| { for i in (0..10_000u32).rev() { f(i % 7000)?; } Ok(()) }).unwrap();
        let all: Vec<u32> = Cursor::start(&pages, &tree).unwrap().map(|r| r.unwrap()).collect();
        assert_eq!(all, (0..7000).collect::<Vec<_>>());
        assert!(!dir.path().join("scratch").exists());
    }

    #[test]
    fn merge_keeps_order_and_drops_repeats() {
        let a = [1, 3, 5, 7].map(Ok::<u32, io::Error>);
        let b = [2, 3, 6, 8, 9].map(Ok::<u32, io::Error>);
        let merged: Vec<u32> = merge(a.into_iter(), b.into_iter()).map(|r| r.unwrap()).collect();
        assert_eq!(merged, vec![1, 2, 3, 5, 6, 7, 8, 9]);
    }

    #[test]
    fn pages_on_disk_survive_a_crash_at_every_step_before_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let faults = crate::boxes::Faults::default();
        let items = || (0..3000u32).map(|i| Ok((format!("n{i:06}"), i)));
        let mut steps = 0;
        loop {
            faults.crash_after(steps);
            let out = dir.path().join(format!("g{steps}"));
            let mut pages = PageDir::new(&out, Some(&faults));
            let result = build(&mut pages, items()).and_then(|tree| pages.seal().map(|_| tree));
            faults.disarm();
            match result {
                Ok(tree) => {
                    let pages = PageDir::new(&out, None);
                    assert_eq!(Cursor::start(&pages, &tree).unwrap().count(), 3000);
                    break;
                }
                Err(_) => {
                    // a rerun over the crashed directory completes the same tree
                    let mut again = PageDir::new(&out, None);
                    let tree = build(&mut again, items()).unwrap();
                    again.seal().unwrap();
                    let pages = PageDir::new(&out, None);
                    assert_eq!(Cursor::start(&pages, &tree).unwrap().count(), 3000);
                }
            }
            steps += 1;
        }
        assert!(steps > 4);
    }
}

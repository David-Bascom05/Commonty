//! A sorted set of names that changes, as page trees (`paged.rs`) under a
//! small root, for caches rebuilt from files at start. Changes are written as
//! a new level, newest first; a name's newest level says whether it is in the
//! set, and levels merge when a newer one grows to half the one below it. The
//! root also keeps a few named positions (where a walk left off). Pages are
//! flushed before the root that names them is replaced.
use crate::paged::{self, Cursor, PageDir, Sorter, Tree};
use serde::{Deserialize, Serialize};
use std::{collections::{BTreeMap, BTreeSet}, fs, io, path::{Path, PathBuf}};

fn bad(e: impl ToString) -> io::Error { io::Error::other(format!("paged set: {}", e.to_string())) }
type Item = (String, bool);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Level { generation: String, items: Tree<Item> }
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Root { format: u8, levels: Vec<Level>, positions: BTreeMap<String, String> }
const FORMAT: u8 = 1;
const ROOT_LIMIT: u64 = 1 << 20;
const RUN: usize = if cfg!(test) { 100 } else { 32 * 1024 };
const MAX_LEVELS: usize = 32;

pub struct PagedSet { dir: PathBuf, root: Root }

impl PagedSet {
    pub fn open(dir: &Path) -> io::Result<Self> {
        fs::create_dir_all(dir)?;
        let root = match crate::boxes::read_blob(&dir.join("root"), ROOT_LIMIT) {
            Ok(bytes) => serde_json::from_slice::<Root>(&bytes).ok().filter(|r| r.format == FORMAT).unwrap_or_default(),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Root::default(),
            Err(e) => return Err(e),
        };
        Ok(Self { dir: dir.to_path_buf(), root: Root { format: FORMAT, ..root } })
    }
    /// The set becomes exactly `names` (in any order, repeats once); positions are kept.
    pub fn rebuild(&mut self, names: paged::Produce<'_, String>) -> io::Result<()> {
        let mut sorter = Sorter::new(&self.dir.join("scratch"), RUN);
        names(&mut |name| sorter.push((name, true)))?;
        let generation = generation()?;
        let mut pages = self.pages(&generation);
        let items = sorter.finish(&mut pages)?;
        pages.seal()?;
        self.root.levels = vec![Level { generation, items }];
        self.save()
    }
    /// Names in and out of the set, as one change.
    pub fn apply(&mut self, changes: &BTreeMap<String, bool>) -> io::Result<()> {
        if changes.is_empty() { return Ok(()); }
        let generation = generation()?;
        let mut pages = self.pages(&generation);
        let items = paged::build(&mut pages, changes.iter().map(|(k, v)| Ok((k.clone(), *v))))?;
        pages.seal()?;
        self.root.levels.insert(0, Level { generation, items });
        while self.root.levels.len() >= 2 && (self.root.levels[0].items.count * 2 >= self.root.levels[1].items.count || self.root.levels.len() > MAX_LEVELS) {
            self.merge_top()?;
        }
        self.save()
    }
    pub fn insert(&mut self, name: &str) -> io::Result<()> { self.apply(&BTreeMap::from([(name.to_string(), true)])) }
    pub fn remove(&mut self, name: &str) -> io::Result<()> { self.apply(&BTreeMap::from([(name.to_string(), false)])) }
    pub fn contains(&self, name: &str) -> io::Result<bool> {
        for level in &self.root.levels {
            if let Some((_, present)) = paged::equal_range(&self.pages(&level.generation), &level.items, &|i: &Item| i.0.as_str().cmp(name))?.into_iter().next() { return Ok(present); }
        }
        Ok(false)
    }
    /// The first name after `after` that starts with `prefix`.
    pub fn next_after(&self, prefix: &str, after: &str) -> io::Result<Option<String>> {
        let from = if after < prefix { prefix } else { after };
        let pages: Vec<PageDir> = self.root.levels.iter().map(|l| self.pages(&l.generation)).collect();
        let mut heads = Vec::new();
        for (level, src) in self.root.levels.iter().zip(&pages) {
            let mut cursor = Cursor::seek(src, &level.items, &|i: &Item| if i.0.as_str() <= from { std::cmp::Ordering::Less } else { std::cmp::Ordering::Greater })?.peekable();
            if let Some(Err(_)) = cursor.peek() { return Err(cursor.next().and_then(|r| r.err()).unwrap_or_else(|| bad("read"))); }
            heads.push(cursor);
        }
        loop {
            let mut least: Option<(String, bool)> = None;
            for head in heads.iter_mut() {
                match head.peek() {
                    Some(Err(_)) => return Err(head.next().and_then(|r| r.err()).unwrap_or_else(|| bad("read"))),
                    // the newest level comes first, so it wins a tie
                    Some(Ok((k, v))) if least.as_ref().is_none_or(|(l, _)| k < l) => least = Some((k.clone(), *v)),
                    _ => {}
                }
            }
            let Some((name, present)) = least else { return Ok(None) };
            if !name.starts_with(prefix) { return Ok(None); }
            for head in heads.iter_mut() { if matches!(head.peek(), Some(Ok((k, _))) if *k == name) { head.next(); } }
            if present { return Ok(Some(name)); }
        }
    }
    pub fn position(&self, key: &str) -> String { self.root.positions.get(key).cloned().unwrap_or_default() }
    pub fn set_position(&mut self, key: &str, value: &str) -> io::Result<()> {
        if self.root.positions.get(key).map(String::as_str) == Some(value) { return Ok(()); }
        self.root.positions.insert(key.to_string(), value.to_string());
        self.save()
    }

    fn pages(&self, generation: &str) -> PageDir<'static> { PageDir::new(self.dir.join("levels").join(generation), None) }
    fn merge_top(&mut self) -> io::Result<()> {
        let last = self.root.levels.len() == 2;
        let (newer, older) = (self.root.levels[0].clone(), self.root.levels[1].clone());
        let (np, op) = (self.pages(&newer.generation), self.pages(&older.generation));
        let generation = generation()?;
        let mut out = self.pages(&generation);
        let mut builder = paged::Builder::new(&mut out);
        let mut a = Cursor::start(&np, &newer.items)?.peekable();
        let mut b = Cursor::start(&op, &older.items)?.peekable();
        loop {
            let take_a = match (a.peek(), b.peek()) {
                (None, None) => break,
                (Some(Err(_)), _) | (Some(_), None) => true,
                (_, Some(Err(_))) | (None, Some(_)) => false,
                (Some(Ok(x)), Some(Ok(y))) => match x.0.cmp(&y.0) { std::cmp::Ordering::Less => true, std::cmp::Ordering::Greater => false, std::cmp::Ordering::Equal => { b.next(); true } },
            };
            let item = if take_a { a.next() } else { b.next() }.ok_or_else(|| bad("merge"))??;
            if last && !item.1 { continue; }
            builder.push(item)?;
        }
        let items = builder.finish()?;
        out.seal()?;
        self.root.levels.splice(0..2, [Level { generation, items }]);
        Ok(())
    }
    fn save(&mut self) -> io::Result<()> {
        crate::boxes::atomic_write(&self.dir, "root", &serde_json::to_vec(&self.root).map_err(bad)?, None)?;
        let keep: BTreeSet<&str> = self.root.levels.iter().map(|l| l.generation.as_str()).collect();
        let levels = self.dir.join("levels");
        let entries = match crate::nofollow::read_dir(&levels) { Ok(v) => v, Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()), Err(e) => return Err(e) };
        for entry in entries {
            let entry = entry?;
            if keep.contains(entry.file_name().to_string_lossy().as_ref()) { continue; }
            paged::remove_other_generations(&entry.path(), None, usize::MAX)?;
            match crate::nofollow::remove_dir(entry.path()) { Ok(()) => {}, Err(e) if e.kind() == io::ErrorKind::NotFound => {}, Err(e) => return Err(e) }
        }
        Ok(())
    }
}
fn generation() -> io::Result<String> { Ok(hex::encode(crate::crypto::random_bytes::<16>().map_err(|_| bad("no randomness"))?)) }

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_changing_set_agrees_with_a_model_and_walks_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let mut set = PagedSet::open(dir.path()).unwrap();
        set.rebuild(&mut |f| { for i in (0..500).rev() { f(format!("s:{i:04}"))?; f(format!("s:{i:04}"))?; } Ok(()) }).unwrap();
        let mut model: BTreeSet<String> = (0..500).map(|i| format!("s:{i:04}")).collect();
        let mut rng = 3u64;
        let mut next = || { rng ^= rng << 13; rng ^= rng >> 7; rng ^= rng << 17; rng };
        for _ in 0..300 {
            let name = format!("{}:{:04}", if next() % 2 == 0 { "s" } else { "i" }, next() % 700);
            if next() % 2 == 0 { set.insert(&name).unwrap(); model.insert(name); } else { set.remove(&name).unwrap(); model.remove(&name); }
        }
        assert!(set.root.levels.len() <= 12);
        for prefix in ["s:", "i:"] {
            let mut walked = Vec::new();
            let mut after = String::new();
            while let Some(name) = set.next_after(prefix, &after).unwrap() { after = name.clone(); walked.push(name); }
            assert_eq!(walked, model.iter().filter(|n| n.starts_with(prefix)).cloned().collect::<Vec<_>>());
        }
        for i in 0..700 { let n = format!("s:{i:04}"); assert_eq!(set.contains(&n).unwrap(), model.contains(&n)); }
        set.set_position("walk", "s:0100").unwrap();
        let again = PagedSet::open(dir.path()).unwrap();
        assert_eq!(again.position("walk"), "s:0100");
        assert_eq!(fs::read_dir(dir.path().join("levels")).unwrap().count(), again.root.levels.len());
        assert!(!dir.path().join("scratch").exists());
    }
}

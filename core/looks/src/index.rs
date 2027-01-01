//! What pictures show, kept for a search: the vectors of an app's pictures,
//! in files of its storage that every device of the person reads, so that a
//! picture is looked at once. The storage seals them as it seals the
//! pictures.
//!
//! `<prefix>/<model>/<name>`, up to `FULL` pictures a file. A file is never
//! changed: one is written, and those it takes the place of are deleted. Two
//! devices never write the same one unless it says the same. The same picture
//! looked at twice is harmless: the file whose name comes first counts.
//!
//! A file: "CLK", a version, the model (8 bytes), how wide a vector is (2),
//! then rows: the picture (32), which state of it (8), the length of what
//! follows (4), and parts, each a kind (1), a length (4) and its bytes. Kind
//! 1 is a vector, a video has several. What this version does not know is
//! skipped, and kept when the row is written anew.
use crate::vectors::{Many, Small};
use commonty_storage_media::Blobs;
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// pictures of one file
pub const FULL: usize = 512;
const HEAD: &[u8; 3] = b"CLK";
const VERSION: u8 = 1;
const VECTOR: u8 = 1;
/// vectors of one picture: a video's pictures
const MOST: usize = 16;
/// so many files that are not full are made into fewer
const LOOSE: usize = 8;

pub type Id = [u8; 32];

/// One picture looked at. `state`: which one of it (its edits), so that a
/// picture that was changed is looked at again
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub id: Id,
    pub state: u64,
    pub looks: Vec<Small>,
}

/// The model the vectors are of: those of two are never compared
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Model {
    pub id: [u8; 8],
    pub wide: u16,
}

enum Bad {
    /// of a later version: left as it is
    Later,
    Damaged,
}

// a row as it is in a file, whole
struct Raw<'a> {
    row: Row,
    bytes: &'a [u8],
}

fn take<'a>(from: &mut &'a [u8], n: usize) -> Option<&'a [u8]> {
    let (a, b) = from.split_at_checked(n)?;
    *from = b;
    Some(a)
}

fn number(from: &mut &[u8]) -> Option<usize> {
    Some(u32::from_le_bytes(take(from, 4)?.try_into().ok()?) as usize)
}

fn head(m: &Model) -> Vec<u8> {
    [&HEAD[..], &[VERSION], &m.id, &m.wide.to_le_bytes()].concat()
}

fn read<'a>(m: &Model, file: &'a [u8]) -> Result<Vec<Raw<'a>>, Bad> {
    let mut rest = file;
    if take(&mut rest, 3) != Some(HEAD) {
        return Err(Bad::Damaged);
    }
    match take(&mut rest, 1) {
        Some([VERSION]) => {}
        Some([v, ..]) if *v > VERSION => return Err(Bad::Later),
        _ => return Err(Bad::Damaged),
    }
    if take(&mut rest, 10) != Some(&head(m)[4..]) {
        return Err(Bad::Damaged);
    }
    let mut out = Vec::new();
    while !rest.is_empty() {
        let from = rest;
        let row = one(m, &mut rest).ok_or(Bad::Damaged)?;
        out.push(Raw { row, bytes: &from[..from.len() - rest.len()] });
    }
    Ok(out)
}

fn one(m: &Model, rest: &mut &[u8]) -> Option<Row> {
    let id = take(rest, 32)?.try_into().ok()?;
    let state = u64::from_le_bytes(take(rest, 8)?.try_into().ok()?);
    let long = number(rest)?;
    let mut parts = take(rest, long)?;
    let mut looks = Vec::new();
    while !parts.is_empty() {
        let kind = take(&mut parts, 1)?[0];
        let long = number(&mut parts)?;
        let mut part = take(&mut parts, long)?;
        if kind != VECTOR || looks.len() == MOST {
            continue;
        }
        let by = f32::from_le_bytes(take(&mut part, 4)?.try_into().ok()?);
        if part.len() != usize::from(m.wide) || !by.is_finite() || by <= 0.0 {
            return None;
        }
        looks.push(Small { by, of: part.iter().map(|b| *b as i8).collect() });
    }
    Some(Row { id, state, looks })
}

fn written(row: &Row, out: &mut Vec<u8>) {
    out.extend(row.id);
    out.extend(row.state.to_le_bytes());
    let long: usize = row.looks.iter().take(MOST).map(|v| 9 + v.of.len()).sum();
    out.extend((long as u32).to_le_bytes());
    for v in row.looks.iter().take(MOST) {
        out.push(VECTOR);
        out.extend((4 + v.of.len() as u32).to_le_bytes());
        out.extend(v.by.to_le_bytes());
        out.extend(v.of.iter().map(|x| *x as u8));
    }
}

/// An app's index as this device has read it. Kept for a sitting and no
/// longer: it says much of what the pictures show
#[derive(Clone)]
pub struct Index {
    at: String,
    model: Model,
    // each file read, and how many rows it has; None: not to be read here
    files: BTreeMap<String, Option<usize>>,
    bad: BTreeSet<String>,
    // files with a picture that another has too: read again when one goes
    double: BTreeSet<String>,
    // whose row counts: the file it is in, and its state
    rows: HashMap<Id, (String, u64)>,
    // one for each vector
    many: Many,
    who: Vec<Id>,
}

impl Index {
    /// `prefix`: where the app keeps it, as "photos/l"
    pub fn new(prefix: &str, model: Model) -> Index {
        Index { at: format!("{prefix}/{}", hex::encode(model.id)), model, files: BTreeMap::new(), bad: BTreeSet::new(), double: BTreeSet::new(), rows: HashMap::new(), many: Many::new(usize::from(model.wide)), who: Vec::new() }
    }

    /// Pictures that were looked at
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// These are found no more, here alone: in a copy that is searched while `sweep` takes them out of the files
    pub fn without(&mut self, ids: &BTreeSet<Id>) {
        self.rows.retain(|id, _| !ids.contains(id));
        self.keep_vectors(|id| !ids.contains(id));
    }

    /// Each picture, and which state of it was looked at
    pub fn each(&self) -> impl Iterator<Item = (&Id, u64)> {
        self.rows.iter().map(|(id, (_, state))| (id, *state))
    }

    /// Whether anything is known of it, in whatever state
    pub fn any(&self, id: &Id) -> bool {
        self.rows.contains_key(id)
    }

    /// Whether the picture was looked at as it is now
    pub fn has(&self, id: &Id, state: u64) -> bool {
        self.rows.get(id).is_some_and(|(_, s)| *s == state)
    }

    /// What storage has now: files of other devices read, and what is gone
    /// forgotten. One that does not read is no error: its pictures are looked
    /// at again (`tidy` removes it). One that could not be had now is asked
    /// for again the next time. Whether anything is different
    pub fn renew(&mut self, b: &dyn Blobs) -> Result<bool, String> {
        let there: BTreeSet<String> = b.list(&format!("{}/", self.at))?.into_iter().map(|(n, _)| n).collect();
        let gone: Vec<String> = self.files.keys().filter(|n| !there.contains(*n)).cloned().collect();
        self.forget(&gone);
        let mut new = Vec::new();
        for n in there.iter().filter(|n| !self.files.contains_key(*n)) {
            if let Ok(bytes) = b.get(n) {
                new.push((n.clone(), bytes));
            }
        }
        if gone.is_empty() && new.is_empty() {
            return Ok(false);
        }
        for (n, bytes) in new {
            self.add(n, &bytes);
        }
        Ok(true)
    }

    fn add(&mut self, name: String, bytes: &[u8]) {
        let rows = match read(&self.model, bytes) {
            Ok(rows) => rows,
            Err(why) => {
                if matches!(why, Bad::Damaged) {
                    self.bad.insert(name.clone());
                }
                self.files.insert(name, None);
                return;
            }
        };
        self.files.insert(name.clone(), Some(rows.len()));
        let mut over = BTreeSet::new();
        let mut mine = Vec::new();
        for Raw { row, .. } in rows {
            if let Some((other, _)) = self.rows.get(&row.id) {
                self.double.extend([other.clone(), name.clone()]);
                if *other <= name {
                    continue;
                }
                over.insert(row.id);
            }
            self.rows.insert(row.id, (name.clone(), row.state));
            mine.push(row);
        }
        if !over.is_empty() {
            self.keep_vectors(|id| !over.contains(id));
        }
        for row in mine {
            for v in &row.looks {
                if self.many.push(v) {
                    self.who.push(row.id);
                }
            }
        }
    }

    fn keep_vectors(&mut self, keep: impl Fn(&Id) -> bool) {
        let who = std::mem::take(&mut self.who);
        self.many.keep(|i| keep(&who[i]));
        self.who = who.into_iter().filter(|id| keep(id)).collect();
    }

    // files that are gone, and with them those that had one of their pictures
    // too: `renew` reads what is left of these again
    fn forget(&mut self, names: &[String]) {
        if names.is_empty() {
            return;
        }
        let mut names: BTreeSet<&String> = names.iter().collect();
        let double = std::mem::take(&mut self.double);
        if names.iter().any(|n| double.contains(*n)) {
            names.extend(&double);
        } else {
            self.double = double.clone();
        }
        for n in &names {
            self.files.remove(*n);
            self.bad.remove(*n);
        }
        let lost: BTreeSet<Id> = self.rows.iter().filter(|(_, (n, _))| names.contains(n)).map(|(id, _)| *id).collect();
        self.rows.retain(|id, _| !lost.contains(id));
        self.keep_vectors(|id| !lost.contains(id));
    }

    fn name(&self, bytes: &[u8]) -> String {
        format!("{}/{}", self.at, hex::encode(&blake3::hash(bytes).as_bytes()[..16]))
    }

    /// Pictures just looked at, in files of their own
    pub fn write(&mut self, b: &dyn Blobs, rows: &[Row]) -> Result<(), String> {
        for rows in rows.chunks(FULL) {
            let mut bytes = head(&self.model);
            rows.iter().for_each(|r| written(r, &mut bytes));
            self.put(b, bytes)?;
        }
        Ok(())
    }

    fn put(&mut self, b: &dyn Blobs, bytes: Vec<u8>) -> Result<(), String> {
        let name = self.name(&bytes);
        b.put(&name, &bytes)?;
        if !self.files.contains_key(&name) {
            self.add(name, &bytes);
        }
        Ok(())
    }

    /// Rows that are not to be there any more are taken away: of a picture
    /// that was deleted or hidden, or is changed since. `keep` is asked with
    /// the picture and its state. What they were is out of this index at
    /// once, and out of storage when this returns without an error; after one
    /// the next sweep does it. How many went
    pub fn sweep(&mut self, b: &dyn Blobs, keep: &dyn Fn(&Id, u64) -> bool) -> Result<usize, String> {
        let out: HashMap<Id, String> = self.rows.iter().filter(|(id, (_, state))| !keep(id, *state)).map(|(id, (n, _))| (*id, n.clone())).collect();
        self.rows.retain(|id, _| !out.contains_key(id));
        self.keep_vectors(|id| !out.contains_key(id));
        let names: BTreeSet<String> = out.into_values().chain(self.double.iter().cloned()).collect();
        let mut n = 0;
        let mut wrong = None;
        for name in names {
            match self.anew(b, std::slice::from_ref(&name), keep, false) {
                Ok(went) => n += went,
                // read again, and so found again by the next sweep
                Err(e) => {
                    self.forget(std::slice::from_ref(&name));
                    wrong = Some(e);
                }
            }
        }
        if let Some(e) = wrong {
            return Err(e);
        }
        self.renew(b)?;
        Ok(n)
    }

    // `names` as one file without the rows `keep` does not want, and without
    // them where nothing is left: the new one first, so that nothing is lost
    // where this is cut off. How many rows went
    fn anew(&mut self, b: &dyn Blobs, names: &[String], keep: &dyn Fn(&Id, u64) -> bool, always: bool) -> Result<usize, String> {
        let (mut bytes, mut had, mut left) = (head(&self.model), 0, 0);
        let mut seen = BTreeSet::new();
        for n in names {
            let file = b.get(n)?;
            let Ok(rows) = read(&self.model, &file) else { continue };
            had += rows.len();
            for raw in rows.iter().filter(|r| keep(&r.row.id, r.row.state)) {
                if seen.insert(raw.row.id) {
                    bytes.extend(raw.bytes);
                    left += 1;
                }
            }
        }
        if had == left && !always {
            return Ok(0);
        }
        let new = (left > 0).then(|| self.name(&bytes));
        if new.is_some() {
            b.put(new.as_deref().unwrap_or_default(), &bytes)?;
        }
        let old: Vec<String> = names.iter().filter(|n| Some(*n) != new.as_ref()).cloned().collect();
        for n in &old {
            b.delete(n)?;
        }
        self.forget(&old);
        if let Some(n) = new.filter(|n| !self.files.contains_key(n)) {
            self.add(n, &bytes);
        }
        Ok(had - left)
    }

    /// Files that do not read deleted, and many small ones made into fewer:
    /// for the one device that does the looking, now and then
    pub fn tidy(&mut self, b: &dyn Blobs) -> Result<(), String> {
        for n in std::mem::take(&mut self.bad) {
            b.delete(&n)?;
            self.files.remove(&n);
        }
        loop {
            let mut of: Vec<(usize, String)> = self.files.iter().filter_map(|(n, rows)| rows.filter(|r| *r < FULL / 2).map(|r| (r, n.clone()))).collect();
            if of.len() < LOOSE {
                return self.renew(b).map(|_| ());
            }
            of.sort();
            let mut all = 0;
            let names: Vec<String> = of.into_iter().take_while(|(r, _)| { all += r; all <= FULL }).map(|(_, n)| n).collect();
            if names.len() < 2 {
                return self.renew(b).map(|_| ());
            }
            self.anew(b, &names, &|_, _| true, true)?;
        }
    }

    /// The pictures nearest to `v`, the nearest first, none under `least`. A
    /// video is as near as the nearest of its pictures
    pub fn near(&self, v: &Small, least: f32, threads: usize) -> Vec<(Id, f32)> {
        let mut best: HashMap<&Id, f32> = HashMap::new();
        for (near, id) in self.many.near(v, threads).into_iter().zip(&self.who).filter(|(n, _)| *n >= least) {
            let b = best.entry(id).or_insert(near);
            *b = b.max(near);
        }
        let mut out: Vec<(Id, f32)> = best.into_iter().map(|(id, n)| (*id, n)).collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        out
    }
}

/// Everything an app's index has, of every model and version: the person
/// turned it off
pub fn clear(b: &dyn Blobs, prefix: &str) -> Result<usize, String> {
    away(b, prefix, &|_| true)
}

/// What models no longer used left. Named one by one: an app may meet the numbers
/// of a model newer than itself, and those are another device's work
pub fn retired(b: &dyn Blobs, prefix: &str, models: &[[u8; 8]]) -> Result<usize, String> {
    let theirs: Vec<String> = models.iter().map(|m| format!("{prefix}/{}/", hex::encode(m))).collect();
    if theirs.is_empty() {
        return Ok(0);
    }
    away(b, prefix, &|n| theirs.iter().any(|t| n.starts_with(t)))
}

fn away(b: &dyn Blobs, prefix: &str, of: &dyn Fn(&str) -> bool) -> Result<usize, String> {
    let names: Vec<String> = b.list(&format!("{prefix}/"))?.into_iter().map(|(n, _)| n).filter(|n| of(n)).collect();
    names.iter().try_for_each(|n| b.delete(n))?;
    Ok(names.len())
}

#[cfg(test)]
mod tests;

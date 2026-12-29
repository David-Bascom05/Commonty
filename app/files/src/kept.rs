//! What was done to an Excel file and is not saved (docs/design/sheets-edit.md,
//! Not saved yet): each change is on this device's disk, sealed, when it is
//! answered (`Saves::keep_here`), and done again when the file is opened next.
//! Kept are the steps, not the file: lines of what the window asked, from the
//! version that was opened on, so that Undo goes back as far as before
use crate::APP;
use commonty_app_device::device::Device;
use commonty_app_device::files::Sheet;
use commonty_storage::client::{parse_version, show_version};
use commonty_storage::VersionId;
use serde::{Deserialize, Serialize};

/// of the lines, in one save (`saves::MOST_BYTES`, with its head)
const PART: usize = 900 << 10;
/// of all lines: past it changes are still made, and the person is told
const MOST: usize = 64 << 20;

/// One line
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Line {
    Did(Sheet),
    /// saved then, under this name as this version
    Saved(String, String),
}

/// What is being typed in a cell, and not in it yet
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Typing {
    pub sheet: String,
    pub row: u32,
    pub column: u32,
    pub text: String,
}

#[derive(Serialize, Deserialize)]
struct Head {
    /// of one opening: parts of an earlier one are none of these
    id: u64,
    /// bytes of lines in all
    len: usize,
}
#[derive(Serialize, Deserialize)]
struct Cell {
    id: u64,
    typing: Typing,
}

/// The changes of one file that is open
pub(crate) struct Journal {
    id: u64,
    name: String,
    base: Option<VersionId>,
    lines: Vec<u8>,
    /// how much of it is on the disk, None: nothing is
    there: Option<usize>,
    typing: Option<Typing>,
}

/// What was found on the disk, of the version `base` at `name`
pub(crate) struct Found {
    pub name: String,
    pub base: Option<VersionId>,
    /// of the opening that kept it
    id: u64,
    pub lines: Vec<Line>,
    /// the same as they are on the disk, and where each of them ends there
    raw: Vec<u8>,
    ends: Vec<usize>,
    /// lines that this version of the app can't read, or that are damaged
    pub short: bool,
    pub typing: Option<Typing>,
}

// By the version it was opened as, not by its name alone: that may be another's by now
fn at(name: &str, base: Option<VersionId>, part: &str) -> String {
    format!("{APP}/typed/{part}/{}/{name}", base.as_ref().map(show_version).unwrap_or_default())
}

// The files with something not saved, by the name and version each was opened
// as: a file has another name once it is renamed
const LIST: &str = "files/typed";
type Opened = (String, Option<VersionId>);

fn list(d: &Device) -> Result<Vec<Opened>, String> {
    d.saves(APP).read_here(LIST)?.map_or(Ok(vec![]), |b| list_of(&b))
}
fn list_of(b: &[u8]) -> Result<Vec<Opened>, String> {
    let all: Vec<(String, Option<String>)> = serde_json::from_slice(b).map_err(|e| e.to_string())?;
    Ok(all.into_iter().map(|(n, v)| (n, v.as_deref().and_then(parse_version))).collect())
}
fn listed(d: &Device, name: &str, base: Option<VersionId>, on: bool) -> Result<(), String> {
    // (one at a time: it is read, changed and kept)
    let turn = crate::sheets::listing(d)?;
    let _one = turn.lock().unwrap_or_else(|e| e.into_inner());
    let mut all = list(d)?;
    let had = all.iter().position(|(n, b)| n == name && *b == base);
    match (had, on) {
        (None, true) => all.push((name.into(), base)),
        (Some(i), false) => drop(all.remove(i)),
        _ => return Ok(()),
    }
    if all.is_empty() {
        return d.saves(APP).let_go_here(LIST).map(drop);
    }
    let all: Vec<(&str, Option<String>)> = all.iter().map(|(n, b)| (n.as_str(), b.as_ref().map(show_version))).collect();
    d.saves(APP).keep_here(LIST, &serde_json::to_vec(&all).map_err(|e| e.to_string())?).map_err(|e| e.to_string())
}
// what is kept of the file that has this name now, the last one opened
fn of(d: &Device, name: &str, all: Vec<Opened>) -> Result<Option<Opened>, String> {
    let c = d.read_copy()?;
    Ok(all.into_iter().rfind(|(n, b)| b.map_or(n == name, |b| c.followed(n, b).0 == name)))
}
fn head_of(b: &[u8]) -> Option<(Head, &[u8])> {
    let end = b.iter().position(|b| *b == b'\n')?;
    Some((serde_json::from_slice(&b[..end]).ok()?, &b[end + 1..]))
}

/// Whether something of this file is not saved
pub(crate) fn any(d: &Device, name: &str) -> Result<bool, String> {
    d.read_copy()?;
    // (what does not open is said when the file is)
    Ok(!matches!(list(d).and_then(|all| of(d, name, all)), Ok(None)))
}

/// What is kept of the file of this name. An error where it can't be read now,
/// for a lock or a disk that does not answer: it stays as it is, and the file is
/// not opened without it
pub(crate) fn find(d: &Device, name: &str) -> Result<Option<Found>, String> {
    let saves = d.saves(APP);
    // damaged ones are put aside: the file can be changed, and they are said to be missing
    let damaged = std::cell::Cell::new(false);
    let read = |place: &str| match saves.read_here(place) {
        Ok(b) => Ok(b),
        Err(e) if saves.set_aside_damaged_here(place)? => {
            eprintln!("files: what was not saved does not open: {e}");
            damaged.set(true);
            Ok(None)
        }
        Err(e) => Err(e),
    };
    let none = |name: &str, base, short| Found { name: name.into(), base, id: 0, lines: vec![], raw: vec![], ends: vec![], short, typing: None };
    let all = match read(LIST)? {
        None if damaged.get() => return Ok(Some(none(name, None, true))),
        None => return Ok(None),
        Some(b) => match list_of(&b) {
            Ok(all) => all,
            Err(e) => {
                eprintln!("files: the list of what was not saved is none: {e}");
                saves.set_aside_here(LIST)?;
                return Ok(Some(none(name, None, true)));
            }
        },
    };
    let Some((name, base)) = of(d, name, all)? else { return Ok(None) };
    let typing = read(&at(&name, base, "cell"))?.and_then(|b| serde_json::from_slice::<Cell>(&b).ok());
    let Some(first) = read(&at(&name, base, "0"))? else {
        let id = typing.as_ref().map_or(0, |t| t.id);
        return Ok(Some(Found { id, typing: typing.map(|t| t.typing), ..none(&name, base, damaged.get()) }));
    };
    let Some((head, lines)) = head_of(&first) else {
        saves.set_aside_here(&at(&name, base, "0"))?;
        return Ok(Some(none(&name, base, true)));
    };
    let mut raw = lines.to_vec();
    let mut n = 1;
    while raw.len() < head.len && raw.len() % PART == 0 {
        let part = read(&at(&name, base, &n.to_string()))?;
        let Some((_, more)) = part.as_deref().and_then(head_of).filter(|(h, _)| h.id == head.id) else { break };
        raw.extend_from_slice(more);
        n += 1;
    }
    let mut short = damaged.get() || raw.len() < head.len;
    let (mut lines, mut ends, mut end) = (vec![], vec![], 0);
    // the last one has its end only if it was written whole
    for line in raw.split_inclusive(|b| *b == b'\n') {
        match serde_json::from_slice(line) {
            Ok(l) if line.ends_with(b"\n") => lines.push(l),
            _ => { short = true; break }
        }
        end += line.len();
        ends.push(end);
    }
    Ok(Some(Found { base, name, id: head.id, lines, raw, ends, short, typing: typing.filter(|t| t.id == head.id).map(|t| t.typing) }))
}

impl Journal {
    pub fn new(name: &str, base: Option<VersionId>) -> Journal {
        let id = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |t| t.as_micros() as u64);
        Journal { id, name: name.into(), base, lines: vec![], there: None, typing: None }
    }
    /// Gone on with where it was kept, with the first `lines` of it: nothing of
    /// it is written again, so that nothing is lost if the app ends right here
    pub fn again(found: &Found, lines: usize) -> Journal {
        let to = lines.checked_sub(1).map_or(0, |i| found.ends[i]);
        Journal { id: found.id, name: found.name.clone(), base: found.base, lines: found.raw[..to].to_vec(), there: (!found.raw.is_empty()).then_some(found.raw.len()), typing: None }
    }
    pub fn add(&mut self, line: &Line) {
        // (a map of numbers and texts: nothing in it can't be written)
        if self.lines.len() < MOST {
            serde_json::to_writer(&mut self.lines, line).expect("a line of plain values");
            self.lines.push(b'\n');
        }
    }
    /// As it stands now, on the disk when it returns; nothing is there of a
    /// file with nothing to save. The error is for the person: the change
    /// itself is made
    pub fn keep(&mut self, d: &Device, unsaved: bool) -> Result<(), String> {
        let saves = d.saves(APP);
        if !unsaved {
            return self.let_go(d);
        }
        if self.lines.len() >= MOST {
            return Err("there are too many changes".into());
        }
        listed(d, &self.name, self.base, true)?;
        // the parts that are full stay, and the first, which says how much there is, goes last
        let from = self.there.map_or(0, |n| n.min(self.lines.len()) / PART);
        for n in (from..self.lines.len().div_ceil(PART)).filter(|n| *n > 0).chain([0]) {
            let head = Head { id: self.id, len: self.lines.len() };
            let mut part = serde_json::to_vec(&head).map_err(|e| e.to_string())?;
            part.push(b'\n');
            part.extend_from_slice(&self.lines[n * PART..self.lines.len().min((n + 1) * PART)]);
            saves.keep_here(&at(&self.name, self.base, &n.to_string()), &part).map_err(|e| e.to_string())?;
        }
        self.there = Some(self.lines.len());
        // what was typed in the cell is in the lines now, or let go of
        if self.typing.take().is_some() {
            saves.let_go_here(&at(&self.name, self.base, "cell"))?;
        }
        Ok(())
    }
    /// The file came back with this: on the disk it is what it has to be when
    /// this returns, `typing` too, and at no moment less than it was
    pub fn stands(&mut self, d: &Device, unsaved: bool, short: bool, typing: Option<Typing>) -> Result<(), String> {
        if unsaved && (short || self.there != Some(self.lines.len())) {
            self.keep(d, true)?;
        } else if !unsaved && typing.is_some() {
            drop_lines(d, &self.name, self.base)?;
            self.there = None;
        } else if !unsaved {
            self.let_go(d)?;
        }
        self.typing = typing;
        Ok(())
    }
    /// What stands in the cell being typed in, None: in none
    pub fn typed(&mut self, d: &Device, typing: Option<Typing>) -> Result<(), String> {
        let place = at(&self.name, self.base, "cell");
        match &typing {
            Some(t) => {
                // alone it is of the version that was opened
                listed(d, &self.name, self.base, true)?;
                let cell = Cell { id: self.id, typing: t.clone() };
                d.saves(APP).keep_here(&place, &serde_json::to_vec(&cell).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            }
            None => {
                d.saves(APP).let_go_here(&place)?;
                if self.there.is_none() {
                    listed(d, &self.name, self.base, false)?;
                }
            }
        }
        self.typing = typing;
        Ok(())
    }
    /// Nothing of it is wanted: it is saved, or the person let it go
    pub fn let_go(&mut self, d: &Device) -> Result<(), String> {
        self.typing = None;
        drop_of(d, &self.name, self.base)?;
        self.there = None;
        Ok(())
    }
}

/// Everything kept of a file goes, the list's line last: cut short, the rest is
/// found again and goes then
pub(crate) fn drop_of(d: &Device, name: &str, base: Option<VersionId>) -> Result<(), String> {
    d.saves(APP).let_go_here(&at(name, base, "cell"))?;
    drop_lines(d, name, base)?;
    listed(d, name, base, false)
}
fn drop_lines(d: &Device, name: &str, base: Option<VersionId>) -> Result<(), String> {
    // from the first on: without it the others are nothing
    let mut n = 0;
    while d.saves(APP).let_go_here(&at(name, base, &n.to_string()))? || n == 0 {
        n += 1;
    }
    Ok(())
}

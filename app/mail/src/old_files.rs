//! The files old mail is read out of, as they were picked (old.rs): in the
//! order of their parts, an mbox file that goes on in the next zip read as
//! the one it is; and how far they were read, sealed on this device alone, so
//! that it goes on by itself after a lock or a restart.
use crate::old::{Count, End};
use commonty_app_core::mbox;
use commonty_app_device::device::Device;
use commonty_storage::boxes::atomic_write;
use commonty_storage::kept;
use commonty_storage::keys::seal_to;
use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// a file as it was when it was picked
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Picked {
    pub path: PathBuf,
    size: u64,
    // in nanoseconds
    changed: u128,
}

impl Picked {
    pub(crate) fn of(path: PathBuf) -> io::Result<Picked> {
        let m = std::fs::metadata(&path)?;
        let changed = m.modified()?.duration_since(UNIX_EPOCH).map_or(0, |t| t.as_nanos());
        Ok(Picked { path, size: m.len(), changed })
    }

    fn name(&self) -> String {
        file_name(&self.path)
    }
}

pub(crate) fn file_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// How far it is: everything before it is in the list
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Place {
    pub files: Vec<Picked>,
    /// which of their mbox files, and where in it, unpacked
    pub run: usize,
    pub at: u64,
    /// that file has Gmail's labels
    pub gmail: bool,
    pub count: Count,
}

const FILE: &str = "mail-old-";

fn name(d: &Device) -> Result<String, String> {
    Ok(format!("{FILE}{}.sealed", hex::encode(d.account_key()?)))
}

impl Place {
    /// None: nothing was cut off. One this device cannot open (it was signed
    /// in again since) begins nothing: the file can be picked again
    pub(crate) fn read(d: &Device) -> Result<Option<Place>, String> {
        let Some(sealed) = kept::read(&d.dir.join(name(d)?)).map_err(|e| e.to_string())? else { return Ok(None) };
        let key = d.with_client(|c| Ok(c.device_key()))?;
        let place = key.unseal(&sealed).map_err(|e| e.to_string())?;
        serde_json::from_slice(&place).map(Some).map_err(|e| e.to_string())
    }

    /// Not kept, it begins at an earlier place, and nothing comes twice
    pub(crate) fn keep(&self, d: &Device) {
        let kept = || -> Result<(), String> {
            let key = d.with_client(|c| Ok(c.device_key().seal_public()))?;
            let sealed = seal_to(&key, &serde_json::to_vec(self).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
            atomic_write(&d.dir, &name(d)?, &sealed, None).map_err(|e| e.to_string())
        };
        if let Err(e) = kept() {
            eprintln!("mail: how far old mail was read is not kept: {e}");
        }
    }

    pub(crate) fn done(d: &Device) {
        if let Ok(name) = name(d) {
            gone(&d.dir.join(name));
        }
    }

    /// None of them moved or changed since
    pub(crate) fn there(&self) -> Result<(), End> {
        match self.files.iter().find(|f| Picked::of(f.path.clone()).ok().as_ref() != Some(*f)) {
            Some(f) => Err(End::File(format!("{} has moved or changed: choose it again to bring in the rest", f.name()))),
            None => Ok(()),
        }
    }
}

fn gone(file: &Path) {
    match std::fs::remove_file(file) {
        Err(e) if e.kind() != io::ErrorKind::NotFound => eprintln!("mail: how far old mail was read is still kept: {e}"),
        _ => {}
    }
}

/// This device is no longer the account's
pub(crate) fn remove(d: &Device) {
    let all = || -> io::Result<()> {
        for e in std::fs::read_dir(&d.dir)? {
            let e = e?;
            if e.file_name().to_string_lossy().starts_with(FILE) {
                gone(&e.path());
            }
        }
        Ok(())
    };
    if let Err(e) = all() {
        eprintln!("mail: how far old mail was read may still be kept: {e}");
    }
}

/// An mbox file, or a part of one: as it lies on the disk or in a zip
#[derive(Clone, Debug)]
struct Piece {
    path: PathBuf,
    // the picked file's name, and what is said of it
    name: String,
    inside: Option<usize>,
    // without `.mbox` and the number of its part
    stem: String,
    called: String,
    size: u64,
}

/// One mbox file, of as many parts as it was cut into
pub(crate) struct Run(Vec<Piece>);

// "Inbox-002" is the second part of "Inbox"
fn part(name: &str) -> (&str, Option<u32>) {
    match name.rsplit_once('-') {
        Some((stem, n)) if n.len() == 3 && !stem.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) => (stem, n.parse().ok()),
        _ => (name, None),
    }
}

fn without_end(name: &str) -> &str {
    name.rsplit_once('.').filter(|(_, end)| ["mbox", "zip"].contains(&end.to_lowercase().as_str())).map_or(name, |(n, _)| n)
}

// "takeout-9.zip" before "takeout-10.zip"
fn by_number(name: &str) -> Vec<(u64, String)> {
    let mut all = vec![(0_u64, String::new())];
    for c in name.chars() {
        let last = all.len() - 1;
        match c.to_digit(10) {
            Some(n) if all[last].1.is_empty() => all[last].0 = all[last].0.saturating_mul(10).saturating_add(n as u64),
            Some(n) => all.push((n as u64, String::new())),
            None => all[last].1.push(c),
        }
    }
    all
}

/// The files in the order of their parts
pub(crate) fn in_order(files: &mut [Picked]) {
    files.sort_by_cached_key(|f| by_number(&f.name()));
}

fn bad(name: &str, e: &dyn std::fmt::Display) -> End {
    End::File(format!("{name} cannot be read: {e}"))
}

fn archive(path: &Path, name: &str) -> Result<zip::ZipArchive<BufReader<File>>, End> {
    zip::ZipArchive::new(BufReader::new(File::open(path).map_err(|e| bad(name, &e))?)).map_err(|e| bad(name, &e))
}

/// The mbox files in what was picked
pub(crate) fn runs(files: &[Picked]) -> Result<Vec<Run>, End> {
    let mut runs: Vec<Run> = Vec::new();
    let mut without = None;
    for f in files {
        let name = f.name();
        let mut start = Vec::new();
        File::open(&f.path).and_then(|f| f.take(START).read_to_end(&mut start)).map_err(|e| bad(&name, &e))?;
        if start.starts_with(&[0x1f, 0x8b]) {
            return Err(End::File(format!("{name} is packed as .tgz: unpack it and choose the .mbox file in it, or ask Google Takeout for a .zip")));
        }
        let piece = |inside, called: &str, size| Piece { path: f.path.clone(), name: name.clone(), inside, stem: part(without_end(called)).0.into(), called: without_end(called).into(), size };
        if !start.starts_with(b"PK") {
            add(&mut runs, piece(None, &name, f.size), &start)?;
            continue;
        }
        let mut zip = archive(&f.path, &name)?;
        let mut any = false;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| bad(&name, &e))?;
            let Ok(called) = entry.name().map(|n| n.into_owned()) else { continue };
            if !called.to_lowercase().ends_with(".mbox") {
                continue;
            }
            any = true;
            let mut start = Vec::new();
            entry.by_ref().take(START).read_to_end(&mut start).map_err(|e| bad(&name, &e))?;
            add(&mut runs, piece(Some(i), &called, entry.size()), &start)?;
        }
        if !any {
            without.get_or_insert(name);
        }
    }
    match without {
        // (of several, some hold only other things)
        Some(name) if runs.is_empty() => Err(End::File(format!("{name} holds no .mbox file"))),
        _ => Ok(runs),
    }
}
const START: u64 = 4096;

fn add(runs: &mut Vec<Run>, new: Piece, start: &[u8]) -> Result<(), End> {
    if start.is_empty() {
        return Ok(());
    }
    if mbox::is_mbox(start) {
        runs.push(Run(vec![new]));
        return Ok(());
    }
    // it begins in the middle of one: the part before has to be there
    let number = |p: &Piece| part(without_end(&p.name)).1;
    let before = runs.iter_mut().rev().find(|r| r.0.iter().any(|p| p.stem == new.stem));
    match before {
        Some(run) if run.0.last().is_some_and(|last| number(last).zip(number(&new)).is_none_or(|(a, b)| a + 1 == b)) => {
            run.0.push(new);
            Ok(())
        }
        None if new.inside.is_none() && number(&new).is_none() => Err(End::File(format!("{} is not an mbox file", new.name))),
        _ => Err(End::File(format!("{} goes on from the part before it: choose all parts together", new.name))),
    }
}

impl Run {
    pub(crate) fn size(&self) -> u64 {
        self.0.iter().map(|p| p.size).sum()
    }

    /// What is said of it: the file its last part is in
    pub(crate) fn name(&self) -> &str {
        self.0.last().map_or("", |p| &p.name)
    }

    /// A folder's name out of its own: `Takeout/Mail/Inbox.mbox`
    pub(crate) fn folder(&self, all: &[Run]) -> String {
        let Some(first) = self.0.first() else { return String::new() };
        // the number is a part's only where there are others
        let parts = all.iter().flat_map(|r| &r.0).filter(|p| p.stem == first.stem).count();
        let name = if parts > 1 { &first.stem } else { &first.called };
        name.rsplit(['/', '\\']).next().unwrap_or_default().to_string()
    }

    /// Whether a last message that ends within a line was cut off there: such
    /// a file is only written by what makes parts
    pub(crate) fn in_parts(&self) -> bool {
        self.0.last().is_some_and(|p| p.inside.is_some() || part(without_end(&p.name)).1.is_some())
    }

    /// Read from there on by `f`; `went` hears how far it is while what was
    /// read before is passed over
    pub(crate) fn read<R>(&self, from: u64, went: &dyn Fn(u64) -> Result<(), End>, f: impl FnOnce(&mut dyn BufRead) -> Result<R, End>) -> Result<R, End> {
        let mut past = 0;
        let mut rest: Vec<&Piece> = Vec::new();
        for p in &self.0 {
            if rest.is_empty() && past + p.size <= from {
                past += p.size;
            } else {
                rest.push(p);
            }
        }
        let mut skip = from - past.min(from);
        let mut zips = rest.iter().filter(|p| p.inside.is_some()).map(|p| archive(&p.path, &p.name)).collect::<Result<Vec<_>, _>>()?.into_iter().map(Some).collect::<Vec<_>>();
        let mut held = zips.iter_mut();
        let mut all: Vec<Box<dyn Read + '_>> = Vec::new();
        for p in &rest {
            let Some(i) = p.inside else {
                let mut file = File::open(&p.path).map_err(|e| bad(&p.name, &e))?;
                file.seek(SeekFrom::Start(std::mem::take(&mut skip))).map_err(|e| bad(&p.name, &e))?;
                all.push(Box::new(file));
                continue;
            };
            let Some(Some(zip)) = held.next() else { return Err(bad(&p.name, &"it changed")) };
            let mut entry = zip.by_index(i).map_err(|e| bad(&p.name, &e))?;
            // packed, it is only read from its beginning
            while skip > 0 {
                went(from - skip)?;
                let n = io::copy(&mut entry.by_ref().take(skip.min(STEP)), &mut io::sink()).map_err(|e| bad(&p.name, &e))?;
                if n == 0 {
                    return Err(bad(&p.name, &"it is shorter than it says"));
                }
                skip -= n;
            }
            all.push(Box::new(entry));
        }
        let chain = all.into_iter().fold(Box::new(io::empty()) as Box<dyn Read + '_>, |a, b| Box::new(a.chain(b)) as Box<dyn Read + '_>);
        let mut from = BufReader::with_capacity(1 << 20, chain);
        f(&mut from)
    }
}
const STEP: u64 = 64 << 20;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_in_their_order() {
        let mut names = ["takeout-1-010.zip", "takeout-1-002.zip", "a.mbox", "takeout-1-001.zip"].map(|n| Picked { path: n.into(), size: 0, changed: 0 });
        in_order(&mut names);
        assert_eq!(names.map(|n| n.name()), ["a.mbox", "takeout-1-001.zip", "takeout-1-002.zip", "takeout-1-010.zip"]);
        assert_eq!((part("Inbox-002"), part("Inbox-2"), part("-002")), (("Inbox", Some(2)), ("Inbox-2", None), ("-002", None)));
    }
}

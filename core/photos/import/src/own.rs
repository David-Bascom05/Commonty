//! A library Commonty exported (photos.md, Exporting the library), read back:
//! the zips as they are, or the folder they were unpacked in. What is in them
//! may have been written by anyone, so every name, number and edit is checked
//! before it is used. Nothing is unpacked: a photo is read where it lies.
use commonty_photos_core::export::{names, Album, Library, Photo, FORM, VERSION};
use commonty_photos_core::fingerprint;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Error, Read, Result as Io, Seek, SeekFrom};
use std::path::{Path, PathBuf};

pub const FROM: &str = "Imported from Commonty";
// a library.json larger than any library's: not read into memory
const MOST_JSON: u64 = 1 << 30;

/// Where a photo's bytes are: part of a zip, or a file whole.
#[derive(Clone, Debug, PartialEq)]
pub struct Bytes {
    path: PathBuf,
    from: u64,
    pub len: u64,
}
impl Bytes {
    pub fn open(&self) -> Io<Part> {
        let mut f = File::open(&self.path)?;
        f.seek(SeekFrom::Start(self.from))?;
        Ok(Part { f, from: self.from, len: self.len, at: 0 })
    }
}

/// A part of a file, as if it were one.
pub struct Part {
    f: File,
    from: u64,
    len: u64,
    at: u64,
}
impl Read for Part {
    fn read(&mut self, buf: &mut [u8]) -> Io<usize> {
        let most = self.len.saturating_sub(self.at).min(buf.len() as u64) as usize;
        let n = self.f.read(&mut buf[..most])?;
        self.at += n as u64;
        Ok(n)
    }
}
impl Seek for Part {
    fn seek(&mut self, to: SeekFrom) -> Io<u64> {
        let to = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
            SeekFrom::End(n) => self.len.checked_add_signed(n),
        }.ok_or_else(|| Error::other("before its start"))?;
        self.f.seek(SeekFrom::Start(self.from.saturating_add(to)))?;
        self.at = to;
        Ok(to)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Own {
    pub id: [u8; 32],
    pub photo: Photo,
    pub bytes: Bytes,
}

impl Own {
    /// Whether the file is the one that was exported.
    pub fn whole(&self) -> Io<bool> {
        let (mut h, mut f) = (Sha256::new(), self.bytes.open()?);
        std::io::copy(&mut f, &mut h)?;
        Ok(hex::encode(h.finalize()) == self.photo.sha256)
    }
    /// The id to take where another photo here has its own: the same each
    /// time it is imported.
    pub fn other_id(&self) -> [u8; 32] {
        let mut h = Sha256::new();
        h.update(b"commonty photos imported beside v1");
        h.update(self.id);
        h.update(self.photo.sha256.as_bytes());
        h.finalize().into()
    }
}

#[derive(Debug, Default, PartialEq)]
pub struct Found {
    pub photos: Vec<Own>,
    /// each with the ids of its photos in order, also those not found here
    pub albums: Vec<Album>,
    /// what is named in it and cannot be brought in, and why
    pub refused: Vec<String>,
}

// one zip, or a folder
enum Source { Zip(PathBuf, BTreeMap<String, Result<(u64, u64), String>>), Folder(PathBuf) }

impl Source {
    fn zip(path: &Path) -> Result<Source, String> {
        let said = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
        let mut z = zip::ZipArchive::new(File::open(path).map_err(|e| said(&e))?).map_err(|e| said(&e))?;
        let end = std::fs::metadata(path).map_err(|e| said(&e))?.len();
        let mut files = BTreeMap::new();
        for i in 0..z.len() {
            let f = z.by_index_raw(i).map_err(|e| said(&e))?;
            let Ok(name) = f.name().map(|n| n.to_string()) else { continue };
            let at = match f.data_start() {
                _ if f.compression() != zip::CompressionMethod::Stored || f.encrypted() => Err("this zip was packed again: unpack it, and choose its folder".to_string()),
                Some(at) if at.checked_add(f.size()).is_some_and(|e| e <= end) => Ok((at, f.size())),
                _ => Err("its part of the zip is not there".into()),
            };
            files.insert(name, at);
        }
        Ok(Source::Zip(path.into(), files))
    }
    fn find(&self, name: &str) -> Result<Bytes, String> {
        // no step out of the folder, whoever wrote the list
        if name.contains(['\\', '\0', ':']) || name.split('/').any(|p| p.is_empty() || p == "." || p == "..") { return Err("not a file of this export".into()); }
        match self {
            Source::Zip(path, files) => {
                let (from, len) = files.get(name).cloned().ok_or("not in the zip")??;
                Ok(Bytes { path: path.clone(), from, len })
            }
            Source::Folder(dir) => {
                let path = dir.join(name);
                // no link, which may lead anywhere
                let (m, real, root) = (std::fs::symlink_metadata(&path), path.canonicalize(), dir.canonicalize());
                match (m, real, root) {
                    (Ok(m), Ok(real), Ok(root)) if m.is_file() && real.starts_with(&root) => Ok(Bytes { path, from: 0, len: m.len() }),
                    _ => Err("not in the folder".into()),
                }
            }
        }
    }
    // library.json, library-2.json ..
    fn lists(&self) -> Vec<String> {
        let list = |n: &str| n.strip_prefix("library").and_then(|n| n.strip_suffix(".json")).is_some_and(|n| n.is_empty() || n.strip_prefix('-').is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())));
        let mut all: Vec<String> = match self {
            Source::Zip(_, files) => files.keys().filter(|n| list(n)).cloned().collect(),
            Source::Folder(dir) => std::fs::read_dir(dir).into_iter().flatten().flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| list(n)).collect(),
        };
        all.sort_by_key(|n| (n.len(), n.clone()));
        all
    }
}

/// Whether this is an export of ours: a folder one was unpacked in, or one
/// with its zips.
pub fn is_one(dir: &Path) -> bool { !Source::Folder(dir.into()).lists().is_empty() }

/// Everything in these zips and folders.
pub fn read(paths: &[PathBuf]) -> Result<Found, String> {
    let mut sources = Vec::new();
    for p in paths {
        if !p.is_dir() { sources.push(Source::zip(p)?); continue; }
        let f = Source::Folder(p.clone());
        if !f.lists().is_empty() { sources.push(f); continue; }
        // a folder with the zips in it
        let mut zips: Vec<PathBuf> = std::fs::read_dir(p).map_err(|e| format!("{}: {e}", p.display()))?.flatten().map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"))).collect();
        zips.sort();
        for z in zips { sources.push(Source::zip(&z)?); }
    }
    let (mut out, mut seen, mut lists) = (Found::default(), BTreeSet::new(), 0);
    for s in &sources {
        for name in s.lists() {
            let b = s.find(&name)?;
            if b.len > MOST_JSON { return Err(format!("{name} is too large to be a library's")); }
            let mut text = Vec::new();
            b.open().and_then(|mut f| f.read_to_end(&mut text)).map_err(|e| format!("{name}: {e}"))?;
            let l: Library = serde_json::from_slice(&text).map_err(|e| format!("{name} does not read: {e}"))?;
            if l.form != FORM { return Err(format!("{name} is not an export of Commonty Photos")); }
            if l.version > VERSION { return Err("this export is from a later version of Commonty: update first".into()); }
            lists += 1;
            for p in l.photos { take(s, p, &mut seen, &mut out); }
            for a in l.albums { join(a, &mut out.albums); }
        }
    }
    if lists == 0 { return Err("no export of Commonty Photos is there".into()); }
    Ok(out)
}

fn take(s: &Source, mut p: Photo, seen: &mut BTreeSet<[u8; 32]>, out: &mut Found) {
    let Some(id) = fingerprint::parse(&p.id) else { out.refused.push(format!("{}: it has no id", p.file)); return };
    if !seen.insert(id) { return; }
    match s.find(&p.file) {
        Ok(bytes) => {
            if let Some(e) = p.edits.as_ref().and_then(|r| r.check().err()) { out.refused.push(format!("{}: without its edit: {e}", p.file)); p.edits = None; }
            p.place = p.place.filter(|p| p.lat.abs() <= 90.0 && p.lon.abs() <= 180.0);
            p.caption = p.caption.map(|c| names::cut(&c, 4096).to_string());
            p.offset_minutes = if p.offset_minutes.abs() <= 18 * 60 { p.offset_minutes } else { 0 };
            // its name as a file had it, never a path
            p.name = p.name.rsplit(['/', '\\']).next().unwrap_or_default().chars().filter(|c| !c.is_control()).take(255).collect();
            out.photos.push(Own { id, photo: p, bytes });
        }
        Err(e) => out.refused.push(format!("{}: {e}", p.file)),
    }
}

// the same album of several zips is one
fn join(mut a: Album, all: &mut Vec<Album>) {
    if a.id.len() != 32 || !a.id.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) || a.name.trim().is_empty() { return; }
    a.name = names::cut(a.name.trim(), 256).into();
    match all.iter_mut().find(|b| b.id == a.id) {
        Some(b) => for p in a.photos { if !b.photos.contains(&p) { b.photos.push(p); } },
        None => all.push(a),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_photos_core::export::{side_files, zip::Zip, LIBRARY};
    use commonty_photos_core::library::Place;
    use serde_json::json;

    fn sha(b: &[u8]) -> String { hex::encode(Sha256::digest(b)) }
    fn photo(n: u8, file: &str, bytes: &[u8]) -> Photo {
        Photo { id: hex::encode([n; 32]), file: file.into(), name: format!("{n}.jpg"), bytes: bytes.len() as u64, sha256: sha(bytes), taken_seconds: 1_700_000_000, offset_minutes: -210, ..Photo::default() }
    }
    fn album(n: u8, photos: &[u8]) -> Album { Album { id: hex::encode([n; 16]), name: format!("Album {n}"), photos: photos.iter().map(|p| hex::encode([*p; 32])).collect(), ..Album::default() } }
    fn library(zip: u32, photos: Vec<Photo>, albums: Vec<Album>) -> Library { Library { form: FORM.into(), version: VERSION, zip, photos, albums, ..Library::default() } }
    fn zip_of(path: &Path, files: &[(&str, &[u8])], l: &Library) {
        let mut z = Zip::begin(File::options().create(true).truncate(true).read(true).write(true).open(path).unwrap());
        for (n, b) in files { z.add(n, 0, 0, b.len() as u64, &mut &b[..]).unwrap(); }
        for (n, b) in side_files(l, &|_| None).unwrap() { z.add(&n, 0, 0, b.len() as u64, &mut &b[..]).unwrap(); }
        z.finish().unwrap();
    }
    fn bytes(o: &Own) -> Vec<u8> { let mut b = Vec::new(); o.bytes.open().unwrap().read_to_end(&mut b).unwrap(); b }

    #[test]
    fn what_was_exported_is_read_back_from_zips_and_from_their_folder() {
        let d = tempfile::tempdir().unwrap();
        let mut one = photo(1, "Photos/a.jpg", b"one");
        one.place = Some(Place { lat: -42.5, lon: 71.25 });
        one.caption = Some("a <day>\n日本".into());
        one.favourite = true;
        one.edits = Some(serde_json::from_value(json!({ "turns": 1, "brightness": 0.25 })).unwrap());
        one.edited = Some("Photos/a-edited.jpg".into());
        let two = photo(2, "Photos/b.jpg", b"second");
        let (x, y) = (album(1, &[2, 1]), album(2, &[1]));
        zip_of(&d.path().join("x-1.zip"), &[("Photos/a.jpg", b"one"), ("Photos/a-edited.jpg", b"drawn")], &library(1, vec![one.clone()], vec![x.clone(), y.clone()]));
        zip_of(&d.path().join("x-2.zip"), &[("Photos/b.jpg", b"second")], &library(2, vec![two.clone()], vec![x.clone(), y.clone()]));
        let all = read(&[d.path().to_path_buf()]).unwrap();
        assert_eq!(all.photos.iter().map(|o| o.photo.clone()).collect::<Vec<_>>(), [one.clone(), two], "the edited copy is no photo of its own");
        assert_eq!((all.albums.clone(), all.refused.len()), (vec![x, y], 0));
        assert_eq!((bytes(&all.photos[0]), bytes(&all.photos[1])), (b"one".to_vec(), b"second".to_vec()));
        assert!(all.photos.iter().all(|o| o.whole().unwrap()));
        // any part of it, as a film's date is looked for
        let mut f = all.photos[1].bytes.open().unwrap();
        f.seek(SeekFrom::End(-3)).unwrap();
        let mut end = String::new();
        f.read_to_string(&mut end).unwrap();
        assert_eq!(end, "ond");
        // one zip alone
        assert_eq!(read(&[d.path().join("x-2.zip")]).unwrap().photos.len(), 1);
        // both unpacked into one folder
        let u = tempfile::tempdir().unwrap();
        for n in ["x-1.zip", "x-2.zip"] { zip::ZipArchive::new(File::open(d.path().join(n)).unwrap()).unwrap().extract(u.path()).unwrap(); }
        assert!(is_one(u.path()));
        let folder = read(&[u.path().to_path_buf()]).unwrap();
        assert_eq!((folder.photos.iter().map(|o| &o.photo).collect::<Vec<_>>(), &folder.albums), (all.photos.iter().map(|o| &o.photo).collect(), &all.albums));
    }

    #[test]
    fn a_list_that_names_a_file_outside_its_export_is_not_followed() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("secret"), b"mine").unwrap();
        let inside = d.path().join("in");
        std::fs::create_dir(&inside).unwrap();
        let mut photos: Vec<Photo> = ["../secret", "a/../../secret", "..\\secret"].iter().enumerate().map(|(n, f)| photo(n as u8, f, b"mine")).collect();
        photos.push(photo(9, d.path().join("secret").to_str().unwrap(), b"mine"));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(d.path().join("secret"), inside.join("link")).unwrap();
            std::os::unix::fs::symlink(d.path(), inside.join("up")).unwrap();
            photos.extend([photo(10, "link", b"mine"), photo(11, "up/secret", b"mine")]);
        }
        let n = photos.len();
        std::fs::write(inside.join(LIBRARY), serde_json::to_vec(&library(1, photos, vec![])).unwrap()).unwrap();
        let f = read(&[inside]).unwrap();
        assert_eq!((f.photos.len(), f.refused.len()), (0, n), "{:?}", f.refused);
    }

    #[test]
    fn one_made_by_hand_or_damaged_is_refused_and_said() {
        let d = tempfile::tempdir().unwrap();
        let z = d.path().join("x.zip");
        let mut bad = photo(1, "a", b"one");
        bad.edits = Some(serde_json::from_value(json!({ "turns": 9 })).unwrap());
        bad.place = Some(Place { lat: 900.0, lon: 0.0 });
        bad.name = "../../x\n.jpg".into();
        bad.sha256 = sha(b"another");
        let none = Photo { id: "no".into(), ..photo(2, "a", b"one") };
        zip_of(&z, &[("a", b"one")], &library(1, vec![bad, none, photo(3, "gone", b"")], vec![Album { id: "../x".into(), name: "A".into(), ..Album::default() }]));
        let f = read(std::slice::from_ref(&z)).unwrap();
        assert_eq!((f.photos.len(), f.refused.len(), f.albums.len()), (1, 3, 0), "{:?}", f.refused);
        let p = &f.photos[0];
        assert!(p.photo.edits.is_none() && p.photo.place.is_none() && p.photo.name == "x.jpg" && !p.whole().unwrap());
        // a later version's, another program's, and none at all
        zip_of(&z, &[], &Library { version: VERSION + 1, ..library(1, vec![], vec![]) });
        assert!(read(std::slice::from_ref(&z)).unwrap_err().contains("later version"));
        zip_of(&z, &[], &Library { form: "other".into(), ..library(1, vec![], vec![]) });
        assert!(read(std::slice::from_ref(&z)).is_err());
        assert!(read(&[d.path().join("none.zip")]).is_err());
        std::fs::write(&z, b"not a zip").unwrap();
        assert!(read(&[z]).is_err());
    }

    #[test]
    fn one_packed_again_by_another_program_says_what_to_do() {
        use std::io::Write;
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("x.zip");
        let mut z = zip::ZipWriter::new(File::create(&path).unwrap());
        let (stored, pressed) = (zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored), zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated));
        z.start_file(LIBRARY, stored).unwrap();
        z.write_all(&serde_json::to_vec(&library(1, vec![photo(1, "a", b"one")], vec![])).unwrap()).unwrap();
        z.start_file("a", pressed).unwrap();
        z.write_all(b"one").unwrap();
        z.finish().unwrap();
        let f = read(&[path]).unwrap();
        assert!(f.photos.is_empty() && f.refused[0].contains("unpack it"), "{:?}", f.refused);
    }
}

//! What an import brings, file by file, before any of it is stored: each
//! file found on this computer with the date, place, caption, albums and
//! favourite its source kept for it. Nothing found is left out: a file the
//! source has no record of still comes, with its own file's date.
use crate::ente::{Opened, Record};
use commonty_photos_core::takeout;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Found {
    pub path: PathBuf,
    pub name: String,
    pub taken: Option<i64>,
    // the file's own time when nothing better is known
    pub modified: i64,
    pub place: Option<(f64, f64)>,
    pub caption: Option<String>,
    pub albums: Vec<String>,
    pub favourite: bool,
    pub from: String,
}

/// Every file under these folders, in a steady order (hidden files and
/// folders left out).
pub fn files(dirs: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut todo: Vec<PathBuf> = dirs.to_vec();
    while let Some(d) = todo.pop() {
        let meta = std::fs::symlink_metadata(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        if meta.is_file() { out.push(d); continue; }
        if !meta.is_dir() { continue; }
        for e in std::fs::read_dir(&d).map_err(|e| format!("{}: {e}", d.display()))? {
            let p = e.map_err(|e| e.to_string())?.path();
            if p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.')) { continue; }
            todo.push(p);
        }
    }
    out.sort();
    Ok(out)
}

fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p).and_then(|m| m.modified()).ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64)
}

fn name_of(p: &Path) -> String { p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default() }

pub fn sha256(p: &Path) -> Result<String, String> {
    let mut f = std::fs::File::open(p).map_err(|e| format!("{}: {e}", p.display()))?;
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    loop {
        let n = f.read(&mut buf).map_err(|e| format!("{}: {e}", p.display()))?;
        if n == 0 { break; }
        h.update(&buf[..n]);
    }
    Ok(hex::encode(h.finalize()))
}

/// The Ente library's files found in these folders, matched to the rescue's
/// records by their bytes (and, for a rescued file named "<id>-<title>", by
/// its id), with what the key opened when it was given.
pub fn ente(dirs: &[PathBuf], records: &BTreeMap<String, Record>, opened: Option<&Opened>) -> Result<Vec<Found>, String> {
    let by_id: BTreeMap<&str, &Record> = records.values().map(|r| (r.file_id.as_str(), r)).collect();
    let mut albums: BTreeMap<&str, Vec<String>> = BTreeMap::new();
    if let Some(o) = opened {
        for (name, ids) in &o.albums { for id in ids { albums.entry(id.as_str()).or_default().push(name.clone()); } }
    }
    let mut out = Vec::new();
    for path in files(dirs)? {
        let name = name_of(&path);
        let sha = sha256(&path)?;
        let record = records.get(&sha).or_else(|| name.split_once('-').and_then(|(id, _)| by_id.get(id).copied()));
        let mut f = Found { modified: mtime(&path), name: name.clone(), from: "Imported from Ente".into(), ..Found::default() };
        if let Some(r) = record {
            if !r.title.is_empty() { f.name = r.title.clone(); }
            f.taken = r.taken;
            if let Some(m) = r.modified { f.modified = m; }
            if let Some(o) = opened {
                if let Some(d) = o.details.get(&r.file_id) {
                    if let Some(t) = &d.title { f.name = t.clone(); }
                    f.taken = d.taken.or(f.taken);
                    f.place = d.place;
                    f.caption = d.caption.clone();
                }
                f.favourite = o.favourites.contains(&r.file_id);
                f.albums = albums.get(r.file_id.as_str()).cloned().unwrap_or_default();
            }
        }
        f.path = path;
        out.push(f);
    }
    Ok(out)
}

/// A Google Takeout folder: each photo with its sidecar's date, place,
/// description and favourite; an album folder (its metadata.json names it)
/// adds the album. Takeout's year folders are not albums.
pub fn takeout(dir: &Path) -> Result<Vec<Found>, String> {
    let all = files(&[dir.to_path_buf()])?;
    let rel: Vec<String> = all.iter().map(|p| p.strip_prefix(dir).unwrap_or(p).to_string_lossy().replace('\\', "/")).collect();
    let pairs = takeout::pair(&rel);
    let mut album_names: BTreeMap<String, String> = BTreeMap::new();
    for (r, p) in rel.iter().zip(&all) {
        if let Some(folder) = r.strip_suffix("/metadata.json") {
            #[derive(serde::Deserialize)]
            struct Album { title: Option<String> }
            if let Some(t) = std::fs::read(p).ok().and_then(|b| serde_json::from_slice::<Album>(&b).ok()).and_then(|a| a.title).filter(|t| !t.trim().is_empty()) {
                album_names.insert(folder.to_string(), t);
            }
        }
    }
    let year = |folder: &str| folder.rsplit('/').next().is_some_and(|n| n.starts_with("Photos from ") && n[12..].chars().all(|c| c.is_ascii_digit()));
    let mut out = Vec::new();
    for (r, p) in rel.iter().zip(&all) {
        if r.ends_with(".json") || r.ends_with(".html") { continue; }
        let folder = r.rsplit_once('/').map_or("", |(d, _)| d);
        let mut f = Found { path: p.clone(), name: name_of(p), modified: mtime(p), from: "Imported from Google Takeout".into(), ..Found::default() };
        if let Some(s) = pairs.get(r.as_str()).and_then(|j| std::fs::read(dir.join(j)).ok()).and_then(|b| takeout::parse(&b)) {
            f.taken = s.taken;
            f.place = s.lat.zip(s.lon);
            f.caption = s.description;
            f.favourite = s.favourite;
        }
        if !folder.is_empty() && !year(folder) {
            f.albums.push(album_names.get(folder).cloned().unwrap_or_else(|| folder.rsplit('/').next().unwrap_or(folder).to_string()));
        }
        out.push(f);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write(p: &Path, b: &[u8]) { std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, b).unwrap(); }

    #[test]
    fn ente_files_take_their_records_and_what_the_key_opened() {
        let d = tempfile::tempdir().unwrap();
        write(&d.path().join("a/DSC_1.JPG"), b"photo one");
        write(&d.path().join("b/5002-clip.mp4"), b"video two, not as it was hashed");
        write(&d.path().join("b/stray.png"), b"no record");
        write(&d.path().join(".hidden"), b"left out");
        let records = crate::ente::manifest(include_bytes!("../tests/ente-results.jsonl")).unwrap();
        let no_key = ente(&[d.path().to_path_buf()], &records, None).unwrap();
        assert_eq!(no_key.len(), 3, "nothing found is left out");
        let one = no_key.iter().find(|f| f.path.ends_with("DSC_1.JPG")).unwrap();
        assert_eq!((one.name.as_str(), one.taken, one.place, one.albums.len()), ("IMG_0001.JPG", Some(1_665_117_712), None, 0));
        let clip = no_key.iter().find(|f| f.path.ends_with("5002-clip.mp4")).unwrap();
        assert_eq!((clip.name.as_str(), clip.taken), ("clip.mp4", Some(1_600_000_000)), "matched by its id");
        let stray = no_key.iter().find(|f| f.path.ends_with("stray.png")).unwrap();
        assert_eq!((stray.name.as_str(), stray.taken), ("stray.png", None));
        let opened = crate::ente::open(include_bytes!("../tests/ente-dump.sql"), "1000000000000001", &[9; 32]).unwrap();
        let with_key = ente(&[d.path().to_path_buf()], &records, Some(&opened)).unwrap();
        let one = with_key.iter().find(|f| f.path.ends_with("DSC_1.JPG")).unwrap();
        assert_eq!(one.place, Some((10.5, 20.25)));
        assert_eq!(one.caption.as_deref(), Some("The long walk\twith a tab"));
        assert_eq!(one.albums, vec!["Birthday 90".to_string()]);
        assert!(one.favourite);
    }

    #[test]
    fn takeout_photos_take_their_sidecars_and_album_folders() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("Takeout/Google Photos");
        write(&t.join("Photos from 2023/IMG_1.JPG"), b"one");
        write(&t.join("Photos from 2023/IMG_1.JPG.supplemental-metadata.json"), br#"{"photoTakenTime":{"timestamp":"1688501712"},"geoData":{"latitude":1.5,"longitude":2.5},"description":"a day","favorited":true}"#);
        write(&t.join("Trip/IMG_1.JPG"), b"one");
        write(&t.join("Trip/IMG_1.JPG.json"), br#"{"photoTakenTime":{"timestamp":"1688501712"}}"#);
        write(&t.join("Trip/metadata.json"), br#"{"title":"Summer trip"}"#);
        write(&t.join("Untitled(2)/IMG_9.PNG"), b"nine");
        write(&t.join("print-subscriptions.json"), b"{}");
        let f = takeout(&t).unwrap();
        assert_eq!(f.len(), 3);
        let year = f.iter().find(|x| x.path.ends_with("Photos from 2023/IMG_1.JPG")).unwrap();
        assert_eq!((year.taken, year.place, year.caption.as_deref(), year.favourite, year.albums.len()), (Some(1_688_501_712), Some((1.5, 2.5)), Some("a day"), true, 0));
        let trip = f.iter().find(|x| x.path.ends_with("Trip/IMG_1.JPG")).unwrap();
        assert_eq!(trip.albums, vec!["Summer trip".to_string()]);
        let nine = f.iter().find(|x| x.path.ends_with("IMG_9.PNG")).unwrap();
        assert_eq!((nine.taken, nine.albums.clone()), (None, vec!["Untitled(2)".to_string()]));
    }
}

//! A Google Photos export as it comes: the .zip or .tgz parts, several at
//! once, or folders they were unpacked to. A photo and its JSON may be in
//! different parts. The same bytes in a year's folder and in albums are one
//! photo in those albums: that is settled here, before anything is stored,
//! and nothing already in the library is touched by it.
use crate::packed::{Inside, Parts, HEAD};
use crate::plan::{files, Found};
use commonty_photos_core::exif::{self, Details};
use commonty_photos_core::takeout::{self, Json, Sidecar, Special};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

pub const FROM: &str = "Imported from Google Takeout";
/// Names kept of each kind in a report; all are counted
const MOST: usize = 500;

/// What is brought only if it is asked for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choose {
    pub trash: bool,
    pub partner: bool,
}

/// What an export held besides the photos found.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Report {
    /// photos and videos looked at: as many as were found, were left out,
    /// are copies or failed
    pub files: usize,
    /// other apps' files, in an export of more than Photos
    pub elsewhere: usize,
    /// left out: in Google's trash, or a partner's
    pub trash: usize,
    pub partner: usize,
    /// copies of a photo that is found once
    pub copies: usize,
    /// parts that are not among those picked
    pub missing: Vec<String>,
    /// parts that could not be read to their end, and why
    pub broken: Vec<(String, String)>,
    /// details of photos whose file is in none of the parts
    pub no_file: usize,
    pub no_file_names: Vec<String>,
    /// photos that came without Google's details
    pub bare: usize,
    /// files that could not be read, and why
    pub failed: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Export { pub found: Vec<Found>, pub report: Report }

struct One {
    export: usize,
    rel: String,
    path: PathBuf,
    inside: Option<Inside>,
    size: u64,
    modified: i64,
    hash: Option<[u8; 32]>,
    json: Option<Vec<u8>>,
    details: Option<Details>,
}

fn name(path: &str) -> &str { path.rsplit('/').next().unwrap_or(path) }
fn folder(path: &str) -> &str { path.rsplit_once('/').map_or("", |(d, _)| d) }
fn said(p: &Path) -> String { p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()) }
// what Takeout puts beside the photos for a person or a program to read
fn words(name: &str) -> bool { let n = name.to_lowercase(); [".json", ".html", ".csv", ".txt", "/thumbs.db", "desktop.ini"].iter().any(|e| n.ends_with(e)) }

// files unpacked already, each with its path in the export
type Loose = Vec<(PathBuf, String)>;

// the picked files and folders as archives, and folders' files
fn expand(picked: &[PathBuf]) -> Result<(Vec<PathBuf>, Loose), String> {
    let (mut archives, mut loose): (BTreeSet<PathBuf>, BTreeMap<PathBuf, String>) = Default::default();
    let mut tree = |dir: &Path, top: &Path| -> Result<(), String> {
        for p in files(&[dir.to_path_buf()])? {
            let rel = p.strip_prefix(top).unwrap_or(&p).to_string_lossy().replace('\\', "/");
            loose.insert(p, rel);
        }
        Ok(())
    };
    for p in picked {
        let p = std::fs::canonicalize(p).map_err(|e| format!("{}: {e}", p.display()))?;
        if p.is_file() {
            if takeout::is_archive(&said(&p)) { archives.insert(p); continue; }
            tree(&p, p.parent().unwrap_or(&p))?;
            continue;
        }
        let top: Vec<PathBuf> = std::fs::read_dir(&p).map_err(|e| format!("{}: {e}", p.display()))?.filter_map(|e| Some(e.ok()?.path())).collect();
        // a folder the parts were downloaded to: they, and what was unpacked beside them
        let parts: Vec<&PathBuf> = top.iter().filter(|f| f.is_file() && takeout::part(&said(f)).is_some()).collect();
        if parts.is_empty() { tree(&p, if said(&p) == "Takeout" { p.parent().unwrap_or(&p) } else { &p })?; continue; }
        archives.extend(parts.into_iter().cloned());
        for d in top.iter().filter(|f| f.is_dir() && said(f).to_lowercase().starts_with("takeout")) { tree(d, &p)?; }
    }
    Ok((archives.into_iter().collect(), loose.into_iter().collect()))
}

#[derive(Default)]
struct Folder { title: Option<String>, album: bool, year: bool, special: Option<Special> }

/// Every photo of an export, from what was picked. `told` hears how many
/// files were looked at, and ends it by answering false. `here`: how far this
/// computer's clock is from UTC at a time, in minutes.
pub fn read(picked: &[PathBuf], choose: Choose, parts: &Parts, here: &dyn Fn(i64) -> i16, told: &dyn Fn(usize) -> bool) -> Result<Export, String> {
    let (archives, loose) = expand(picked)?;
    let mut report = Report::default();
    let seen = std::cell::Cell::new(0usize);
    let going = || { seen.set(seen.get() + 1); told(seen.get()) };

    let named: Vec<Option<takeout::Part>> = archives.iter().map(|a| takeout::part(&said(a))).collect();
    report.missing = takeout::missing(&named.iter().flatten().cloned().collect::<Vec<_>>());
    let exports: Vec<&str> = named.iter().flatten().map(|p| p.export.as_str()).collect::<BTreeSet<_>>().into_iter().collect();
    // one export, whatever its parts were renamed to; of several, each alone
    let export = |p: &Option<takeout::Part>| if exports.len() < 2 { 0 } else { p.as_ref().and_then(|p| exports.iter().position(|e| *e == p.export)).unwrap_or(exports.len()) };

    let named_export = |n: usize| exports.get(n).map(|e| e.to_string()).unwrap_or_default();

    let mut all: Vec<One> = Vec::new();
    let mut unread: Vec<(String, String)> = Vec::new();
    for (path, rel) in loose {
        if !going() { return Err("stopped".into()); }
        let m = match std::fs::metadata(&path) { Ok(m) => m, Err(e) => { unread.push((name(&rel).into(), e.to_string())); continue; } };
        let modified = m.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs() as i64);
        let json = if rel.to_lowercase().ends_with(".json") && m.len() < 4 << 20 { match std::fs::read(&path) { Ok(b) => Some(b), Err(e) => { unread.push((name(&rel).into(), e.to_string())); continue; } } } else { None };
        let details = crate::packed::picture(&rel).then(|| { let mut h = Vec::new(); File::open(&path).ok()?.take(HEAD as u64).read_to_end(&mut h).ok()?; Some(exif::read(&h)) }).flatten();
        all.push(One { export: export(&None), rel, path, inside: None, size: m.len(), modified, hash: None, json, details });
    }
    for (a, part) in archives.iter().zip(&named) {
        let index = match parts.index(a, &going) { Ok(i) => i, Err(e) if e == "stopped" => return Err(e), Err(e) => { report.broken.push((said(a), e)); continue; } };
        if let Some(why) = index.broken { report.broken.push((said(a), why.into())); }
        unread.extend(index.unread.into_iter().map(|(at, why)| (name(&at).to_string(), why.to_string())));
        for e in index.entries {
            all.push(One { export: export(part), rel: e.inside.at.replace('\\', "/"), path: a.clone(), size: e.inside.len, modified: e.modified, hash: e.hash, json: e.json, details: e.details, inside: Some(e.inside) });
        }
    }

    // the same part twice: a browser's second download
    let mut once = BTreeSet::new();
    all.retain(|o| o.inside.as_ref().is_none_or(|i| once.insert((o.export, o.rel.clone(), o.size, i.crc, o.hash))));

    // what each JSON says, then only the folders that hold Photos: an export may have Drive and Mail in it too
    let mut details: HashMap<(usize, String), Sidecar> = HashMap::new();
    let mut folders: BTreeMap<(usize, String), Folder> = BTreeMap::new();
    let service = |rel: &str| -> Option<String> {
        let mut c = rel.split('/').skip_while(|c| *c != "Takeout");
        c.next()?;
        let s = c.next()?;
        c.next().map(|_| s.to_string())
    };
    let mut ours: BTreeSet<(usize, String)> = BTreeSet::new();
    let mut served: BTreeSet<usize> = BTreeSet::new();
    for o in &mut all {
        let at = (o.export, folder(&o.rel).to_string());
        let f = folders.entry(at.clone()).or_default();
        let mut photos = takeout::year(name(&at.1)).is_some_and(|(p, _)| takeout::known_year(&p));
        match o.json.take().map(|j| takeout::read(&j)) {
            Some(Json::Photo(s)) => { photos = true; details.insert((o.export, o.rel.clone()), *s); }
            Some(Json::Album { title, .. }) => { f.album = true; if !title.is_empty() { f.title = Some(title); } }
            _ => {}
        }
        if photos { if let Some(s) = service(&o.rel) { served.insert(o.export); ours.insert((o.export, s)); } }
    }
    all.retain(|o| {
        let here = !served.contains(&o.export) || service(&o.rel).is_none_or(|s| ours.contains(&(o.export, s)));
        if words(&o.rel) { return false; }
        if !here { report.elsewhere += 1; }
        here
    });
    report.files = all.len() + unread.len();
    report.failed = unread;

    // a year's folder is no album, in any language: known by its name, or by
    // another of the same name but for the year, neither with an album's details
    let mut alike: HashMap<(usize, String), BTreeSet<i32>> = HashMap::new();
    let plain = |at: &(usize, String), f: &Folder| !f.album || f.title.as_deref().is_some_and(|t| t.eq_ignore_ascii_case(name(&at.1)));
    for (at, f) in &folders {
        if let Some((p, y)) = takeout::year(name(&at.1)).filter(|_| !f.album) { alike.entry((at.0, p)).or_default().insert(y); }
    }
    for (at, f) in &mut folders {
        // whatever else is said of it: what was locked is never shown
        let locked = |n: &str| takeout::special(n) == Some(Special::Locked);
        if at.1.split('/').any(locked) || f.title.as_deref().is_some_and(locked) { f.special = Some(Special::Locked); continue; }
        if !plain(at, f) { continue; }
        f.year = takeout::year(name(&at.1)).is_some_and(|(p, _)| takeout::known_year(&p) || (!f.album && alike.get(&(at.0, p)).is_some_and(|y| y.len() > 1)));
        if !f.album { f.special = takeout::special(name(&at.1)); }
    }
    let album = |at: &(usize, String)| -> Option<String> {
        let f = folders.get(at)?;
        if f.year || f.special.is_some() || at.1.is_empty() || (!f.album && service(&format!("{}/x/y", at.1)).is_some_and(|s| at.1.ends_with(&format!("Takeout/{s}")))) { return None; }
        Some(f.title.clone().unwrap_or_else(|| name(&at.1).to_string()))
    };

    // which belong together, an export at a time
    let mut found: Vec<Found> = Vec::new();
    let (mut in_year, mut stills, mut originals): (Vec<bool>, Vec<Option<usize>>, Vec<Option<usize>>) = Default::default();
    let mut by_details: HashMap<(usize, String, Option<i64>), Vec<usize>> = HashMap::new();
    let mut orphans: Vec<(usize, String)> = Vec::new();
    for n in all.iter().map(|o| o.export).chain(details.keys().map(|k| k.0)).collect::<BTreeSet<_>>() {
        let paths: Vec<String> = all.iter().filter(|o| o.export == n).map(|o| o.rel.clone()).chain(details.keys().filter(|k| k.0 == n).map(|k| k.1.clone())).collect();
        let pairs = takeout::pair(&paths);
        let used: BTreeSet<&str> = pairs.sidecar.values().copied().collect();
        orphans.extend(details.keys().filter(|k| k.0 == n && !used.contains(k.1.as_str())).cloned());
        let mut at: HashMap<&str, usize> = HashMap::new();
        for o in all.iter().filter(|o| o.export == n) {
            let dir = (n, folder(&o.rel).to_string());
            let special = folders.get(&dir).and_then(|f| f.special);
            let sidecar = pairs.sidecar.get(o.rel.as_str()).and_then(|j| details.get(&(n, j.to_string())));
            let moving = pairs.still.contains_key(o.rel.as_str());
            let s = sidecar.cloned().unwrap_or_default();
            if (s.trashed || (sidecar.is_none() && special == Some(Special::Trash))) && !choose.trash { report.trash += 1; continue; }
            if s.partner && !choose.partner { report.partner += 1; continue; }
            if o.size == 0 { report.failed.push((name(&o.rel).into(), "the file is empty".into())); continue; }
            if sidecar.is_none() { report.bare += 1; }
            let file = name(&o.rel).to_string();
            // Google cuts long names and numbers the same ones: the title has it whole
            let ends = |n: &str| n.rsplit_once('.').map(|(_, e)| e.to_lowercase());
            let whole = s.title.as_ref().filter(|t| !moving && !pairs.edited.contains(o.rel.as_str()) && ends(t).is_some() && ends(t) == ends(&file) && t.len() <= 255).map(|t| t.replace(['/', '\\'], "_"));
            if let (Some(t), false) = (&s.title, moving) { by_details.entry((n, t.clone(), s.taken)).or_default().push(found.len()); }
            at.insert(o.rel.as_str(), found.len());
            stills.push(None);
            originals.push(None);
            in_year.push(folders.get(&dir).is_some_and(|f| f.year));
            found.push(Found {
                export: named_export(n),
                path: o.path.clone(), inside: o.inside.clone(), size: o.size, hash: o.hash, name: whole.unwrap_or(file), modified: o.modified, from: FROM.into(),
                taken: s.taken, place: s.lat.zip(s.lon), caption: s.description, favourite: s.favourite, people: s.people, bare: sidecar.is_none(),
                once: true, archived: s.archived || (sidecar.is_none() && special == Some(Special::Archive)), hidden: s.locked || special == Some(Special::Locked),
                trashed: s.trashed, offset: s.taken.zip(o.details.as_ref()).and_then(|(t, d)| takeout::zone(t, d)), albums: album(&dir).into_iter().collect(), still: None, original: None,
            });
        }
        for (v, s) in &pairs.still { if let (Some(v), Some(s)) = (at.get(v), at.get(s)) { stills[*v] = Some(*s); } }
        for (c, o) in &pairs.original { if let (Some(c), Some(o)) = (at.get(c), at.get(o)) { originals[*c] = Some(*o); } }
    }

    // an album may hold only a photo's JSON, its file being in the year's folder
    orphans.sort();
    for at in orphans {
        let Some(s) = details.get(&at) else { continue };
        if (s.trashed && !choose.trash) || (s.partner && !choose.partner) { continue; }
        let locked = s.locked || folders.get(&(at.0, folder(&at.1).to_string())).is_some_and(|f| f.special == Some(Special::Locked));
        let title = s.title.clone().unwrap_or_else(|| name(&at.1).trim_end_matches(".json").to_string());
        match by_details.get(&(at.0, title.clone(), s.taken)).map(Vec::as_slice) {
            Some(there) if locked => for i in there { found[*i].hidden = true; },
            Some(there) => if let (Some(a), [one]) = (album(&(at.0, folder(&at.1).to_string())), there) { if !found[*one].albums.contains(&a) { found[*one].albums.push(a); } },
            None => {
                report.no_file += 1;
                if report.no_file_names.len() < MOST { report.no_file_names.push(title); }
            }
        }
    }

    same_bytes(&mut found, [&mut stills, &mut originals], &in_year, parts, &mut report, &going)?;
    for f in &mut found {
        // a moving half, or an edited copy, is as its picture is; what is hidden is named in no album
        f.hidden |= [&f.still, &f.original].into_iter().flatten().any(|s| s.hidden);
        if f.hidden { f.albums.clear(); }
    }
    zones(&mut found, here);
    Ok(Export { found, report })
}

// Google's times are in UTC. Where a file's own clock does not say how far
// off it was (a video's, a screenshot's), the photo nearest in time does, and
// with none within a day this computer's zone
fn zones(found: &mut [Found], here: &dyn Fn(i64) -> i16) {
    let known: BTreeMap<i64, i16> = found.iter().filter_map(|f| f.taken.zip(f.offset)).collect();
    for f in found.iter_mut().filter(|f| f.offset.is_none()) {
        let Some(t) = f.taken else { continue };
        let near = [known.range(..=t).next_back(), known.range(t..).next()].into_iter().flatten().map(|(at, o)| (at.abs_diff(t), *o)).min_by_key(|(d, _)| *d);
        f.offset = Some(near.filter(|(d, _)| *d <= 86_400).map_or_else(|| here(t), |(_, o)| o));
    }
}

// Copies of one photo, by their every byte, become the first of them: in all
// their albums, with what any of them says
fn same_bytes(found: &mut Vec<Found>, mut links: [&mut Vec<Option<usize>>; 2], in_year: &[bool], parts: &Parts, report: &mut Report, going: &dyn Fn() -> bool) -> Result<(), String> {
    let mut alike: BTreeMap<u64, Vec<usize>> = BTreeMap::new();
    for (i, f) in found.iter().enumerate() { alike.entry(f.size).or_default().push(i); }
    let mut into: Vec<usize> = (0..found.len()).collect();
    for group in alike.into_values().filter(|g| g.len() > 1) {
        let crcs: Vec<Option<u32>> = group.iter().map(|i| found[*i].inside.as_ref().and_then(|x| x.crc)).collect();
        let mut times: HashMap<Option<u32>, usize> = HashMap::new();
        for c in &crcs { *times.entry(*c).or_default() += 1; }
        let mut by: HashMap<[u8; 32], Vec<usize>> = HashMap::new();
        for (i, crc) in group.iter().zip(&crcs) {
            // a .zip's own checksum already tells most apart, with nothing read
            if crc.is_some() && times[crc] == 1 && !times.contains_key(&None) { continue; }
            if !going() { return Err("stopped".into()); }
            let hash = match found[*i].hash {
                Some(h) => h,
                // it is said when it is brought in
                None => match hash(&found[*i], parts) { Ok(h) => h, Err(_) => continue },
            };
            found[*i].hash = Some(hash);
            by.entry(hash).or_default().push(*i);
        }
        for mut same in by.into_values().filter(|s| s.len() > 1) {
            same.sort_by_key(|i| (found[*i].bare, !in_year[*i], *i));
            let first = same[0];
            for i in &same[1..] {
                into[*i] = first;
                let f = std::mem::take(&mut found[*i]);
                let to = &mut found[first];
                for a in f.albums { if !to.albums.contains(&a) { to.albums.push(a); } }
                for p in f.people { if !to.people.contains(&p) { to.people.push(p); } }
                to.caption = match (to.caption.take(), f.caption) {
                    (Some(a), Some(b)) if !a.contains(&b) => Some(format!("{a}\n{b}")),
                    (a, b) => a.or(b),
                };
                to.taken = to.taken.or(f.taken);
                to.place = to.place.or(f.place);
                to.offset = to.offset.or(f.offset);
                to.favourite |= f.favourite;
                to.archived |= f.archived;
                to.hidden |= f.hidden;
                to.trashed &= f.trashed;
                report.copies += 1;
                for l in &mut links { l[first] = l[first].or(l[*i]); }
                if f.bare { report.bare -= 1; }
            }
        }
    }
    // in the order they lie in their parts: a .tgz is gone through once
    let mut order: Vec<usize> = (0..found.len()).filter(|i| into[*i] == *i).collect();
    order.sort_by(|a, b| {
        let key = |i: usize| (&found[i].path, found[i].inside.as_ref().map_or(0, |x| x.start));
        key(*a).cmp(&key(*b))
    });
    let out = order.iter().map(|i| {
        let linked = |l: &[Option<usize>]| l[*i].map(|s| into[s]).filter(|s| s != i).map(|s| Box::new(found[s].clone()));
        Found { still: linked(links[0]), original: linked(links[1]), ..found[*i].clone() }
    }).collect();
    *found = out;
    Ok(())
}

/// Its hash (blake3), read where it is.
pub fn hash(f: &Found, parts: &Parts) -> Result<[u8; 32], String> {
    let it = match &f.inside {
        Some(i) => parts.hash(i),
        None => std::fs::File::open(&f.path).and_then(|file| { let mut h = blake3::Hasher::new(); h.update_reader(file)?; Ok(*h.finalize().as_bytes()) }),
    };
    it.map_err(|e| format!("{}: {e}", f.name))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::packed::tests::pack;

    const ALL: Choose = Choose { trash: true, partner: true };
    const G: &str = "Takeout/Google Photos";

    fn side(title: &str, taken: i64, more: &str) -> Vec<u8> { format!(r#"{{"title":"{title}","photoTakenTime":{{"timestamp":"{taken}"}}{more}}}"#).into_bytes() }
    fn part(n: u32, end: &str) -> String { format!("takeout-20260102T030405Z-{n:03}.{end}") }
    // every file is somewhere in the report, in each of these tests
    fn from(picked: &[PathBuf], choose: Choose) -> Export {
        let e = read(picked, choose, &Parts::default(), &|_| 60, &|_| true).unwrap();
        assert_eq!(e.report.files, e.found.len() + e.report.trash + e.report.partner + e.report.copies + e.report.failed.len(), "{:?}", e.report);
        e
    }
    fn one<'a>(e: &'a Export, name: &str) -> &'a Found {
        let all: Vec<&Found> = e.found.iter().filter(|f| f.name == name).collect();
        assert_eq!(all.len(), 1, "{name}: {all:?}");
        all[0]
    }
    fn album(f: &str) -> Vec<u8> { format!(r#"{{"title":"{f}","description":"","access":"protected"}}"#).into_bytes() }

    // one export, its parts of both kinds: a photo's JSON in another part, its copy in an album
    fn parts(d: &Path, end: &str) -> Vec<PathBuf> {
        let g = |p: &str| format!("{G}/{p}");
        let (a, b, c) = (d.join(part(1, end)), d.join(part(2, end)), d.join(part(3, end)));
        pack(&a, &[
            (&g("Photos from 2023/IMG_1.JPG"), b"one"), (&g("Photos from 2023/IMG_2.HEIC"), b"two"), (&g("Photos from 2023/IMG_2.MP4"), b"two moves"),
            (&g("Photos from 2023/IMG_3.JPG"), b"three"), (&g("Trip/IMG_1.JPG"), b"one"), ("Takeout/Drive/holiday.jpg", b"a file of Drive's"), ("Takeout/archive_browser.html", b"<p>"),
        ]);
        pack(&b, &[
            (&g("Photos from 2023/IMG_1.JPG.supplemental-metadata.json"), &side("IMG_1.JPG", 1_688_501_712, r#","favorited":true,"description":"a day""#)),
            (&g("Photos from 2023/IMG_2.HEIC.supplemental-metadata.json"), &side("IMG_2.HEIC", 1_688_501_800, r#","people":[{"name":"Ana"}]"#)),
            (&g("Trip/metadata.json"), &album("Summer trip")), (&g("Trip/IMG_1.JPG.supplemental-metadata.json"), &side("IMG_1.JPG", 1_688_501_712, "")),
            (&g("Trip/IMG_2.HEIC.supplemental-metadata.json"), &side("IMG_2.HEIC", 1_688_501_800, "")),
            (&g("Trip/IMG_8.JPG.supplemental-metadata.json"), &side("IMG_8.JPG", 7, "")), (&g("print-subscriptions.json"), b"{}"),
        ]);
        pack(&c, &[
            (&g("Trash/IMG_4.JPG"), b"four"), (&g("Trash/IMG_4.JPG.json"), &side("IMG_4.JPG", 4, r#","trashed":true"#)),
            (&g("Photos from 2023/IMG_5.JPG"), b"five"), (&g("Photos from 2023/IMG_5.JPG.json"), &side("IMG_5.JPG", 5, r#","googlePhotosOrigin":{"fromPartnerSharing":{}}"#)),
            (&g("Archive/IMG_6.JPG"), b"six"), (&g("Archive/IMG_6.JPG.json"), &side("IMG_6.JPG", 6, r#","archived":true"#)), (&g("Locked Folder/IMG_7.JPG"), b"seven"),
        ]);
        vec![a, b, c]
    }

    #[test]
    fn parts_of_either_kind_are_one_export_each_photo_once() {
        for end in ["zip", "tgz"] {
            let d = tempfile::tempdir().unwrap();
            let p = parts(d.path(), end);
            let e = from(&p, Choose { trash: false, partner: true });
            assert_eq!(e.found.len(), 7, "{:?}", e.found.iter().map(|f| &f.name).collect::<Vec<_>>());
            let img1 = one(&e, "IMG_1.JPG");
            assert_eq!((img1.taken, img1.favourite, img1.caption.as_deref(), &img1.albums[..]), (Some(1_688_501_712), true, Some("a day"), &["Summer trip".to_string()][..]));
            // only its JSON is in the album
            let img2 = one(&e, "IMG_2.HEIC");
            assert_eq!((&img2.albums[..], &img2.people[..]), (&["Summer trip".to_string()][..], &["Ana".to_string()][..]));
            let moves = one(&e, "IMG_2.MP4");
            assert_eq!((moves.still.as_ref().map(|s| s.name.as_str()), moves.taken), (Some("IMG_2.HEIC"), Some(1_688_501_800)));
            assert_eq!((one(&e, "IMG_3.JPG").bare, one(&e, "IMG_6.JPG").archived, one(&e, "IMG_7.JPG").hidden), (true, true, true));
            assert!(e.found.iter().all(|f| f.name == "IMG_1.JPG" || f.name == "IMG_2.HEIC" || f.albums.is_empty()));
            assert_eq!((e.report.trash, e.report.partner, e.report.copies, e.report.bare, e.report.no_file, &e.report.no_file_names[..]), (1, 0, 1, 2, 1, &["IMG_8.JPG".to_string()][..]));
            assert!(e.report.missing.is_empty() && e.report.broken.is_empty() && e.report.failed.is_empty());
            let e = from(&p, Choose { trash: true, partner: false });
            assert_eq!((e.report.trash, e.report.partner, one(&e, "IMG_4.JPG").trashed), (0, 1, true));
            // the folder they were downloaded to, with other things in it and a part twice
            std::fs::write(d.path().join("report.pdf"), b"no photo").unwrap();
            std::fs::copy(&p[0], d.path().join(part(1, end).replace("-001.", "-001 (1)."))).unwrap();
            assert_eq!(from(&[d.path().to_path_buf()], ALL).found.len(), 8);
        }
    }

    #[test]
    fn a_missing_or_broken_part_is_named_and_the_rest_comes() {
        let d = tempfile::tempdir().unwrap();
        let p = parts(d.path(), "zip");
        let e = from(&[p[0].clone(), p[2].clone()], ALL);
        assert_eq!((&e.report.missing[..], e.found.len()), (&[part(2, "zip")][..], 8));
        assert!(one(&e, "IMG_1.JPG").bare && one(&e, "IMG_1.JPG").taken.is_none());
        assert_eq!(one(&e, "IMG_2.MP4").still.as_ref().map(|s| s.name.as_str()), Some("IMG_2.HEIC"));
        let whole = std::fs::read(&p[2]).unwrap();
        std::fs::write(&p[2], &whole[..whole.len() - 30]).unwrap();
        let e = from(&p, ALL);
        assert_eq!(e.report.broken, [(part(3, "zip"), crate::packed::CUT_OFF.to_string())]);
        assert_eq!(e.found.len(), 4);
    }

    #[test]
    fn years_in_a_language_not_known_here_are_no_albums_and_an_album_with_a_year_is() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("export.zip");
        let g = |p: &str| format!("Takeout/Google Foto/{p}");
        pack(&p, &[
            (&g("Potret 2019/a.jpg"), b"a"), (&g("Potret 2019/a.jpg.json"), &side("a.jpg", 1, "")), (&g("Potret 2020/b.jpg"), b"b"),
            (&g("Rome 2019/c.jpg"), b"c"), (&g("Rome 2019/metadati.json"), &album("Rome 2019")), (&g("Rome 2020/d.jpg"), b"d"), (&g("Rome 2020/metadati.json"), &album("Rome 2020")),
            (&g("Nameless/e.jpg"), b"e"), (&g("Nameless/metadati.json"), &album("")),
        ]);
        let e = from(&[p], ALL);
        // an album's details name it as its folder is named: so do a year's in old exports, which are known by name
        let albums: Vec<(&str, &[String])> = e.found.iter().map(|f| (f.name.as_str(), &f.albums[..])).collect();
        assert_eq!(albums, [("a.jpg", &[][..]), ("b.jpg", &[]), ("c.jpg", &["Rome 2019".to_string()]), ("d.jpg", &["Rome 2020".to_string()]), ("e.jpg", &["Nameless".to_string()])]);
    }

    #[test]
    fn copies_keep_what_each_of_them_says_and_others_of_the_same_size_stay() {
        let d = tempfile::tempdir().unwrap();
        let t = d.path().join("Takeout/Google Photos");
        let w = |p: &str, b: &[u8]| { let p = t.join(p); std::fs::create_dir_all(p.parent().unwrap()).unwrap(); std::fs::write(p, b).unwrap(); };
        for (f, b) in [("Photos from 2023/a.jpg", b"same"), ("One/a.jpg", b"same"), ("Two/b.jpg", b"same"), ("Two/c.jpg", b"else")] { w(f, b); }
        w("One/a.jpg.json", &side("a.jpg", 9, r#","description":"in one","people":[{"name":"Ben"}]"#));
        w("Two/b.jpg.json", &side("b.jpg", 9, r#","description":"in two","favorited":true"#));
        w("Two/empty.jpg", b"");
        for picked in [d.path().to_path_buf(), d.path().join("Takeout"), t.clone()] {
            let e = from(&[picked], ALL);
            assert_eq!(e.found.len(), 2);
            let a = e.found.iter().find(|f| f.name != "c.jpg").unwrap();
            assert_eq!((a.taken, a.caption.as_deref(), a.favourite, &a.people[..], a.bare), (Some(9), Some("in one\nin two"), true, &["Ben".to_string()][..], false));
            assert_eq!(a.albums, ["One", "Two"]);
            assert_eq!((e.report.copies, e.report.bare, &e.report.failed[..]), (2, 1, &[("empty.jpg".to_string(), "the file is empty".to_string())][..]));
        }
    }

    #[test]
    fn a_time_is_shown_as_it_was_where_it_was_taken() {
        let f = |taken, offset| Found { taken, offset, ..Default::default() };
        let mut all = [f(Some(1_000_000), Some(540)), f(Some(1_050_000), None), f(Some(1_100_000), Some(-300)), f(Some(1_099_000), None), f(Some(9_000_000), None), f(None, None)];
        zones(&mut all, &|t| if t == 9_000_000 { 120 } else { 0 });
        assert_eq!(all.map(|f| f.offset), [Some(540), Some(540), Some(-300), Some(-300), Some(120), None]);
    }

    #[test]
    fn what_google_had_locked_is_hidden_wherever_it_lies_and_makes_no_album() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("export.zip");
        let g = |p: &str| format!("{G}/{p}");
        pack(&p, &[
            // the folder by its name, whatever its details call it
            (&g("Locked Folder/a.jpg"), b"a"), (&g("Locked Folder/metadata.json"), &album("My things")),
            (&g("Locked Folder/b.jpg"), b"b"), (&g("Locked Folder/b.jpg.json"), &side("b.jpg", 2, "")),
            // the photo by its own details, in a year's folder and in an album
            (&g("Photos from 2023/c.jpg"), b"c"), (&g("Photos from 2023/c.jpg.json"), &side("c.jpg", 3, r#","inLockedFolder":true"#)),
            (&g("Trip/d.jpg"), b"d"), (&g("Trip/d.jpg.json"), &side("d.jpg", 4, r#","inLockedFolder":true"#)), (&g("Trip/metadata.json"), &album("Trip")),
            // a copy elsewhere, and details alone in another folder
            (&g("Photos from 2023/e.jpg"), b"a"),
            (&g("Photos from 2023/f.jpg"), b"f"), (&g("Photos from 2023/f.jpg.json"), &side("f.jpg", 6, "")), (&g("Locked Folder/f.jpg.json"), &side("f.jpg", 6, "")),
            (&g("Photos from 2023/seen.jpg"), b"seen"),
        ]);
        let e = from(&[p], ALL);
        for f in &e.found { assert_eq!((f.hidden, &f.albums[..]), (f.name != "seen.jpg", &[][..]), "{}", f.name); }
        assert_eq!(e.found.len(), 6);
    }

    #[test]
    fn a_locked_photo_s_details_in_another_part_hide_it() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join(part(1, "zip")), d.path().join(part(2, "zip")));
        let g = |p: &str| format!("{G}/Photos from 2023/{p}");
        pack(&a, &[(&g("IMG_1.HEIC"), b"one"), (&g("IMG_1.MOV"), b"moves")]);
        pack(&b, &[(&g("IMG_1.HEIC.json"), &side("IMG_1.HEIC", 3, r#","inLockedFolder":true"#))]);
        assert!(from(&[a, b], ALL).found.iter().all(|f| f.hidden));
    }

    #[test]
    fn an_edited_copy_knows_its_original_and_is_hidden_with_it() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("export.zip");
        let g = |p: &str| format!("{G}/{p}");
        pack(&p, &[
            (&g("Photos from 2023/a.jpg"), b"a"), (&g("Photos from 2023/a-edited.jpg"), b"a, brighter"), (&g("Photos from 2023/a.jpg.json"), &side("a.jpg", 1, "")),
            (&g("Trip/a.jpg"), b"a"), (&g("Trip/a-edited.jpg"), b"a, brighter"), (&g("Trip/metadata.json"), &album("Trip")),
            (&g("Photos from 2023/b.jpg"), b"b"), (&g("Photos from 2023/b-edited.jpg"), b"b, brighter"), (&g("Locked Folder/b2.jpg"), b"b"),
        ]);
        let e = from(&[p], ALL);
        assert_eq!(e.found.len(), 4);
        let of = |n: &str| one(&e, n).original.as_ref().map(|o| o.name.clone());
        assert_eq!((of("a-edited.jpg").as_deref(), of("a.jpg"), of("b-edited.jpg").is_some()), (Some("a.jpg"), None, true));
        assert_eq!(one(&e, "a-edited.jpg").albums, ["Trip"]);
        assert_eq!((one(&e, "a-edited.jpg").hidden, one(&e, "b-edited.jpg").hidden), (false, true));
    }

    #[test]
    fn two_exports_are_not_mixed_and_a_stop_is_heard() {
        let d = tempfile::tempdir().unwrap();
        let (a, b) = (d.path().join("takeout-20260102T030405Z-001.zip"), d.path().join("takeout-20270102T030405Z-001.zip"));
        pack(&a, &[(&format!("{G}/Photos from 2023/x.jpg"), b"x of one")]);
        pack(&b, &[(&format!("{G}/Photos from 2023/x.jpg.json"), &side("x.jpg", 5, "")), (&format!("{G}/Photos from 2023/y.jpg"), b"y")]);
        let e = from(&[a.clone(), b], ALL);
        assert!(one(&e, "x.jpg").bare);
        assert_eq!(e.report.no_file, 1);
        assert_eq!(read(&[a], ALL, &Parts::default(), &|_| 60, &|_| false).err().as_deref(), Some("stopped"));
    }
}

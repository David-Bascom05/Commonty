//! An iPhone's photo library as the backup's `Phone` (photos_phone.rs): what
//! Apple's PhotoKit lists (app/ios/Sources/Library.swift), given the folders
//! and names a gallery has, and one file at a time to read.
//!
//! - iOS has no folders and does not say which app saved a photo. Screenshots
//!   and screen recordings are told apart, and everything else is Photos,
//!   which is backed up from the start, as the camera's folder is elsewhere.
//! - A photo changed in Apple's Photos has two files, and both are kept: as it
//!   was taken, and as it looks (`IMG_E0001`, Apple's own name for it).
//! - A Live Photo's picture and film keep one name, and share it with no other.
//! - It goes up while Commonty is open and unlocked, and a locked iPhone keeps
//!   nothing for it (`Phone::keys` is none).
//! - A file is read from a copy in the app's temporary folder, one at a time,
//!   which is gone when the next is read or the pass ends.
use crate::photos_adding::{say_later, PhotosAddingExt};
use crate::photos_import::Pending;
#[allow(unused_imports)]
use crate::prelude::*;
use crate::photos_phone::Listed;
use commonty_app_device::device::Device;
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

// PHAssetResourceType's numbers for what is as it looks now, not as it was taken
const EDITED: [u64; 3] = [5, 6, 10];
// the picture or the film a photo is named after
const FIRST: [u64; 2] = [1, 2];

struct Row { id: String, kind: u64, name: String, size: u64, made: i64, changed: i64, screenshot: bool }

fn rows(v: &Value) -> Result<Vec<Row>, String> {
    Ok(v.as_array().ok_or("an odd answer from the phone")?.iter().filter_map(|f| {
        Some(Row { id: f[0].as_str()?.into(), kind: f[1].as_u64()?, name: f[2].as_str()?.into(), size: f[3].as_u64()?,
            made: f[4].as_i64()?, changed: f[5].as_i64()?, screenshot: f[6].as_bool()? })
    }).collect())
}

fn parts(name: &str) -> (&str, &str) { name.rsplit_once('.').filter(|(s, _)| !s.is_empty()).unwrap_or((name, "")) }

fn folder(first: &Row) -> &'static str {
    let recorded = |n: &str| n.starts_with("RPReplay") || n.starts_with("ScreenRecording");
    if first.screenshot { "DCIM/Screenshots" } else if recorded(&first.name) { "DCIM/Screen recordings" } else { "DCIM/Photos" }
}

// IMG_0001 as Apple names its changed one; another name says it in words
fn edited(stem: &str) -> String {
    match stem.strip_prefix("IMG_").filter(|n| n.starts_with(|c: char| c.is_ascii_digit())) {
        Some(n) => format!("IMG_E{n}"),
        None => format!("{stem} edited"),
    }
}

/// What the library lists, as a gallery: each file at a place no other has,
/// which stays its own as others come and go
fn listed(v: &Value) -> Result<Vec<Listed>, String> {
    let rows = rows(v)?;
    // PhotoKit has no public call for a file's size: without it nothing can be
    // told from what was sent, and that is said, never passed over
    if !rows.is_empty() && rows.iter().all(|r| r.size == 0) { return Err("this iOS does not say how large a photo is".into()); }
    let mut photos: Vec<Vec<Row>> = Vec::new();
    let mut at: HashMap<String, usize> = HashMap::new();
    for r in rows {
        let i = *at.entry(r.id.clone()).or_insert_with(|| { photos.push(Vec::new()); photos.len() - 1 });
        photos[i].push(r);
    }
    let first = |p: &[Row]| p.iter().position(|r| FIRST.contains(&r.kind)).unwrap_or(0);
    // the camera's numbers begin again after 9999: the oldest of a name keeps
    // it, the others say when they were taken
    let mut order: Vec<usize> = (0..photos.len()).collect();
    order.sort_by(|a, b| { let r = |i: usize| &photos[i][first(&photos[i])]; (r(*a).made, &r(*a).id).cmp(&(r(*b).made, &r(*b).id)) });
    let mut had: HashSet<String> = HashSet::new();
    let mut stems: BTreeMap<usize, String> = BTreeMap::new();
    for i in order {
        let r = &photos[i][first(&photos[i])];
        let stem = parts(&r.name).0.replace('/', "_");
        let free = |s: &String, had: &HashSet<String>| !had.contains(&format!("{}/{}", folder(r), s.to_lowercase()));
        let mut mine = stem.clone();
        if !free(&mine, &had) { mine = format!("{stem}-{}", r.made); }
        // two of one name in one second: by the phone's own mark for it
        if !free(&mine, &had) { mine = format!("{stem}-{}-{}", r.made, r.id.chars().filter(char::is_ascii_alphanumeric).take(32).collect::<String>()); }
        had.insert(format!("{}/{}", folder(r), mine.to_lowercase()));
        stems.insert(i, mine);
    }
    let mut out = Vec::new();
    for (i, photo) in photos.iter().enumerate() {
        let (to, stem) = (PathBuf::from(folder(&photo[first(photo)])), &stems[&i]);
        for r in photo {
            let changed = EDITED.contains(&r.kind);
            let (stem, end) = (if changed { edited(stem) } else { stem.clone() }, parts(&r.name).1);
            out.push(Listed {
                folder: to.clone(),
                name: if end.is_empty() { stem } else { format!("{stem}.{end}") },
                uri: serde_json::json!([r.id, r.kind]).to_string(),
                size: Some(r.size).filter(|n| *n > 0),
                // a heart or an album changes a photo's date of change and not its file
                modified: if changed { r.changed } else { r.made },
            });
        }
    }
    Ok(out)
}

/// The one file being read, as a copy: gone with the next, and at the end
#[derive(Default)]
struct Copy(Mutex<Option<(String, PathBuf)>>);

impl Copy {
    fn open(&self, uri: &str, dir: &Path, export: impl FnOnce(&Path) -> Result<(), String>) -> std::io::Result<std::fs::File> {
        let mut now = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((_, path)) = now.as_ref().filter(|(u, _)| u == uri) { return std::fs::File::open(path); }
        *now = None;
        // what a pass cut short left too
        gone(dir)?;
        std::fs::create_dir_all(dir)?;
        let path = dir.join("photo");
        export(&path).map_err(std::io::Error::other)?;
        let file = std::fs::File::open(&path)?;
        *now = Some((uri.into(), path));
        Ok(file)
    }
    fn end(&self, dir: &Path) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        if let Err(e) = gone(dir) { eprintln!("photos: a copy of a photo is not gone yet: {e}"); }
    }
}

fn gone(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_dir_all(dir) { Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e), _ => Ok(()) }
}

// Every file is in the library, each with its entry's id: a file that failed has
// none, and no answer is no yes
fn all_in(became: &[Value]) -> bool { !became.is_empty() && became.iter().all(|r| r["id"].is_string()) }

/// Photos and videos another app's share sheet gave Commonty: iOS puts a copy
/// of each in `inbox`, locked or not. They go into the library once Photos is
/// open to it. A copy is gone once the library holds its photo; one that did
/// not go in stays, is said, and is tried again after the next unlock
pub fn shared_in(device: &Device, inbox: &Path) {
    if device.photos_unlocked().is_err() || !crate::photos::used_here(device) { return; }
    let files: Vec<PathBuf> = match std::fs::read_dir(inbox) {
        Ok(dir) => dir.flatten().filter(|e| e.file_type().is_ok_and(|t| t.is_file())).map(|e| e.path()).collect(),
        // nothing was ever shared
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
        Err(e) => return eprintln!("photos: what was shared with Commonty does not read: {e}"),
    };
    for f in files {
        // in already, and stopped before its copy was gone
        let there = Pending::added(&f).and_then(|p| device.already_in(&p)).is_some();
        if !there {
            let became = match device.photos_add_paths(vec![f.clone()]) {
                Ok(v) => v.as_array().cloned().unwrap_or_default(),
                // locked meanwhile, or the library does not open: after the next unlock
                Err(e) => return eprintln!("photos: what was shared with Commonty waits: {e}"),
            };
            let went = all_in(&became);
            say_later(device, became);
            if !went { continue; }
        }
        if let Err(e) = std::fs::remove_file(&f) { eprintln!("photos: a shared photo's copy is not gone yet: {e}"); }
    }
}

#[cfg(target_os = "ios")]
pub use here::{send, ThisPhone};
#[cfg(target_os = "ios")]
mod here {
    use super::*;
    use crate::photos_phone::{Now, Phone, PhotosPhoneExt, Picking};
    use commonty_app_device::ios;
    use std::sync::Arc;

    static COPY: Copy = Copy(Mutex::new(None));
    fn dir() -> PathBuf { std::env::temp_dir().join("photo-going-up") }

    /// A pass on a thread of its own
    pub fn send(device: &Device) {
        // what an app stopped in the middle left
        static SWEPT: std::sync::Once = std::sync::Once::new();
        SWEPT.call_once(|| COPY.end(&dir()));
        device.behind("photos", |s| {
            if let Some(inbox) = ios::inbox() { shared_in(s.device(), &inbox); }
            s.device().phone_backup_pass(&ThisPhone, commonty_app_device::device::now() as i64);
            COPY.end(&dir());
        });
    }

    pub struct ThisPhone;
    impl Phone for ThisPhone {
        fn now(&self) -> Result<Now, String> {
            let v = ios::gallery_now()?;
            Ok(Now { allowed: v["allowed"].as_str().unwrap_or("none").into(), unmetered: !ios::metered(), charging: v["charging"] == true,
                mark: v["mark"].as_str().unwrap_or_default().into(), whole: true })
        }
        fn list(&self) -> Result<Vec<Listed>, String> { listed(&ios::gallery()?) }
        fn open(&self, uri: &str) -> Picking {
            let uri = uri.to_string();
            Arc::new(move || COPY.open(&uri, &dir(), |to| ios::gallery_export(&uri, to)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::photos_phone::camera;
    use serde_json::json;
    use std::io::Read;

    fn places(v: Value) -> Vec<String> { listed(&v).unwrap().iter().map(|l| l.folder.join(&l.name).display().to_string()).collect() }

    #[test]
    fn a_live_photo_s_two_files_keep_one_name_that_no_other_has() {
        let v = json!([
            ["B", 1, "IMG_0001.HEIC", 7, 2000, 2000, false], ["B", 9, "IMG_0001.MOV", 8, 2000, 2000, false],
            ["A", 1, "IMG_0001.HEIC", 5, 1000, 1000, false], ["A", 9, "IMG_0001.MOV", 6, 1000, 1000, false],
            ["C", 2, "img_0001.mov", 9, 2000, 2000, false],
        ]);
        assert_eq!(places(v), ["DCIM/Photos/IMG_0001-2000.HEIC", "DCIM/Photos/IMG_0001-2000.MOV", "DCIM/Photos/IMG_0001.HEIC", "DCIM/Photos/IMG_0001.MOV", "DCIM/Photos/img_0001-2000-C.mov"]);
    }

    #[test]
    fn a_changed_photo_goes_as_it_was_taken_and_as_it_looks() {
        let v = json!([["A", 1, "IMG_0002.HEIC", 5, 10, 99, false], ["A", 5, "FullSizeRender.jpg", 6, 10, 99, false], ["B", 2, "Trip.mov", 7, 10, 99, false], ["B", 6, "FullSizeRender.mov", 8, 10, 99, false]]);
        let got = listed(&v).unwrap();
        assert_eq!(got.iter().map(|l| (l.name.as_str(), l.modified)).collect::<Vec<_>>(), [("IMG_0002.HEIC", 10), ("IMG_E0002.jpg", 99), ("Trip.mov", 10), ("Trip edited.mov", 99)]);
    }

    #[test]
    fn screenshots_and_recordings_are_folders_of_their_own_and_not_the_camera_s() {
        let v = json!([["A", 1, "IMG_1.PNG", 5, 1, 1, true], ["B", 2, "RPReplay_Final1.MP4", 5, 1, 1, false], ["C", 1, "IMG_2.JPG", 5, 1, 1, false]]);
        let got = listed(&v).unwrap();
        assert_eq!(got.iter().map(|l| camera(&l.folder)).collect::<Vec<_>>(), [false, false, true]);
    }

    #[test]
    fn a_library_without_sizes_is_said_and_one_photo_without_waits() {
        assert!(listed(&json!([["A", 1, "a.jpg", 0, 1, 1, false]])).is_err());
        assert!(listed(&json!({})).is_err());
        let got = listed(&json!([["A", 1, "a.jpg", 0, 1, 1, false], ["B", 1, "b.jpg", 3, 1, 1, false]])).unwrap();
        assert_eq!(got.iter().map(|l| l.size).collect::<Vec<_>>(), [None, Some(3)]);
        assert!(listed(&json!([])).unwrap().is_empty());
    }

    #[test]
    fn a_shared_photo_waits_for_the_unlock_goes_in_once_and_its_copy_is_gone() {
        use commonty_app_core::lock::Why;
        use commonty_app_device::testing::{alone, PIN};
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(&tmp.path().join("phone"));
        d.unlock(Some(PIN)).unwrap();
        let inbox = tmp.path().join("Inbox");
        std::fs::create_dir(&inbox).unwrap();
        let photo = |n: u8| {
            let mut out = Vec::new();
            image::RgbImage::from_pixel(64, 48, image::Rgb([n, 120, 30])).write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Jpeg).unwrap();
            out
        };
        std::fs::write(inbox.join("shared.jpg"), photo(9)).unwrap();
        shared_in(&d, &inbox);
        assert!(inbox.join("shared.jpg").exists(), "Photos is not used here yet: it waits");
        // it is, once something is in it
        std::fs::write(tmp.path().join("first.jpg"), photo(200)).unwrap();
        d.photos_add_paths(vec![tmp.path().join("first.jpg")]).unwrap();
        d.lock(Why::SystemLocked);
        shared_in(&d, &inbox);
        assert!(inbox.join("shared.jpg").exists(), "locked, nothing is taken and nothing lost");
        d.unlock(Some(PIN)).unwrap();
        shared_in(&d, &inbox);
        let said = d.photos_added_later();
        assert_eq!(std::fs::read_dir(&inbox).unwrap().count(), 0, "{said}");
        assert_eq!(said.as_array().unwrap().len(), 1, "{said}");
        assert!(said[0]["id"].is_string(), "{said}");
        // stopped after it went in and before its copy was gone: no second one
        std::fs::write(inbox.join("shared.jpg"), photo(9)).unwrap();
        shared_in(&d, &inbox);
        let many = crate::photos::library_of(&d).unwrap().read().library().items.len();
        assert_eq!((many, std::fs::read_dir(&inbox).unwrap().count()), (2, 0));
    }

    #[test]
    fn a_shared_photo_s_copy_goes_only_once_the_library_holds_it() {
        assert!(all_in(&[json!({ "id": "ab", "shared": false })]));
        for not in [vec![], vec![json!({ "error": "no room", "name": "a.jpg" })], vec![json!({ "id": null })], vec![json!({ "id": "ab" }), json!({ "error": "no room" })]] {
            assert!(!all_in(&not), "{not:?}");
        }
    }

    #[test]
    fn one_copy_at_a_time_is_on_the_disk_and_none_after() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("copies");
        let copy = Copy::default();
        let read = |uri: &str, times: &mut usize| {
            let mut s = String::new();
            copy.open(uri, &dir, |to| { *times += 1; std::fs::write(to, uri).map_err(|e| e.to_string()) }).unwrap().read_to_string(&mut s).unwrap();
            assert_eq!(s, uri);
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        };
        let mut times = 0;
        read("one", &mut times);
        read("one", &mut times);
        assert_eq!(times, 1, "read again from its start, not taken out again");
        read("two", &mut times);
        assert_eq!(times, 2);
        // one that could not be taken out leaves nothing, nor the one before
        assert!(copy.open("three", &dir, |_| Err("gone".into())).is_err());
        assert!(!dir.join("photo").exists());
        read("two", &mut times);
        copy.end(&dir);
        assert!(!dir.exists());
    }
}

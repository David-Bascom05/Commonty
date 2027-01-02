use super::*;
use crate::photos_import::PhotosImportExt;
use commonty_app_device::testing::{alone, PIN};
use commonty_photos_core::dates::{self, Change};
use commonty_photos_core::facts::{As, Facts, With};
use commonty_photos_store::library::Upload;
use commonty_photos_store::Given;
use std::io::{Seek, SeekFrom, Write};
use std::path::Path;

const T: i64 = 1_700_000_000;
fn open_at(dir: &Path) -> Device {
    crate::register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d.photos(&json!({ "do": "session" })).unwrap();
    d
}
fn bytes(n: u8) -> Vec<u8> { if n == 9 { crate::e2e_takeout::video(2, n) } else { crate::e2e_filing::jpeg(n) } }
fn bring(d: &Device, all: &[u8]) {
    let files = all.iter().map(|n| crate::photos::Bring::Whole(Upload {
        name: if *n == 9 { "IMG.MOV".into() } else { "IMG.JPG".into() }, bytes: bytes(*n), from: None, modified: T,
        given: Given { taken: Some(T + i64::from(*n) * 86_400 * 40), id: Some([*n; 32]), offset: Some(-210), ..Given::default() },
    })).collect();
    assert!(d.photos_bring(files).unwrap().0.iter().all(|a| matches!(a.0, commonty_photos_store::Added::Entry { .. })));
}
fn change(d: &Device, n: u8, f: impl FnOnce(&mut commonty_photos_core::library::Library) -> Result<(), String>) {
    library_of(d).unwrap().write().change(&Store(d), &[n; 32], now() as i64, f).unwrap();
}
fn edit(d: &Device, n: u8) {
    let r = serde_json::from_value(json!({ "turns": 1, "brightness": 0.25 })).unwrap();
    library_of(d).unwrap().write().edit(&Store(d), &[n; 32], now() as i64, Some(r)).unwrap();
}
const ALBUM: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
fn album(d: &Device, ids: &[u8]) {
    let ids: Vec<Id> = ids.iter().map(|n| [*n; 32]).collect();
    library_of(d).unwrap().write().album(&Store(d), ALBUM, |l| { l.album_new(ALBUM, "Trip: one/two", 5)?; l.album_add(ALBUM, &ids) }).unwrap();
}
fn ask(to: &Path) -> Ask { Ask { to: to.into(), ..Ask::default() } }
fn export(d: &Device, a: Ask) -> Value { begin(d, a, &None).unwrap(); go(d) }
fn go(d: &Device) -> Value { run(d, &d.this_sitting().unwrap()); state(d).unwrap() }
fn files(to: &Path) -> Vec<String> {
    let mut f: Vec<String> = std::fs::read_dir(to).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    f.sort();
    f
}
// every file of every zip, as another program reads them
fn unpacked(to: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    for f in files(to) {
        let mut z = ::zip::ZipArchive::new(File::open(to.join(f)).unwrap()).unwrap();
        for i in 0..z.len() {
            let mut f = z.by_index(i).unwrap();
            let mut b = Vec::new();
            f.read_to_end(&mut b).unwrap();
            out.insert(f.name().unwrap().into_owned(), b);
        }
    }
    out
}
fn items(d: &Device) -> Vec<Item> {
    // (when it was last changed, and by which import, is each library's own)
    library_of(d).unwrap().read().library().items.values().cloned().map(|mut i| {
        i.changed = 0;
        i.from = None;
        i.fp = [0; 32];
        i.content = Default::default();
        i.set_facts(&Facts { import: None, touched: false, ..i.facts() });
        i
    }).collect()
}

#[test]
fn photos_a_library_exported_and_imported_is_the_same_library() {
    let (a, b, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2, 3, 4, 9]);
    change(&d, 1, |l| l.caption(&[1; 32], Some("=SUM(a) <day>\n日本".into())));
    change(&d, 2, |l| l.favourite(&[2; 32], true));
    change(&d, 3, |l| { let i = l.get(&[3; 32]).unwrap().clone(); l.set_details(&[3; 32], &Item { place: Some(library::Place { lat: -42.5, lon: 71.25 }), ..i }) });
    change(&d, 3, |l| l.set_facts(&[3; 32], &Facts { people: vec!["Ana".into()], archived: true, ..Facts::default() }));
    change(&d, 9, |l| l.set_facts(&[9; 32], &Facts { with: Some(With { of: [4; 32], part: As::Motion }), ..Facts::default() }));
    change(&d, 4, |l| l.hide(&[4; 32], true));
    change(&d, 9, |l| l.hide(&[9; 32], true));
    // a date known by its season, a place for another, and one taken away
    change(&d, 1, |l| l.correct(&[1; 32], &Change::At(dates::read("summer 1974").unwrap()), T));
    change(&d, 2, |l| { let i = l.get(&[2; 32]).unwrap().clone(); l.set_details(&[2; 32], &Item { place: Some(library::Place { lat: 47.56, lon: 13.65 }), ..i }) });
    change(&d, 2, |l| l.correct(&[2; 32], &Change::NoPlace, T));
    change(&d, 3, |l| l.correct(&[3; 32], &Change::Place(library::Place { lat: 1.0, lon: 2.0 }), T));
    change(&d, 4, |l| l.correct(&[4; 32], &Change::Right, T));
    edit(&d, 2);
    album(&d, &[3, 1, 2]);
    let all = Ask { hidden: true, people: true, size: 30_000, ..ask(to.path()) };
    // hidden ones only after the device's own check
    assert!(begin(&d, all.clone(), &Some("000000".to_string().into())).is_err());
    assert!(files(to.path()).is_empty());
    begin(&d, all, &Some(PIN.to_string().into())).unwrap();
    let st = go(&d);
    assert_eq!((st["over"].as_bool(), st["written"].as_u64(), st["total"].as_u64(), st["missed"].as_u64()), (Some(true), Some(5), Some(5), Some(0)), "{st}");
    assert!(files(to.path()).len() > 1 && files(to.path()).iter().all(|f| f.ends_with(".zip")), "{:?}", files(to.path()));
    let u = unpacked(to.path());
    assert!(u.keys().any(|k| k.starts_with("Hidden/")) && u.keys().filter(|k| k.ends_with("-edited.jpg")).count() == 1);
    // byte for byte
    for n in [1, 2, 3, 4, 9] { assert!(u.values().any(|f| *f == bytes(n)), "{n}"); }
    let e = open_at(b.path());
    e.photos_import_picked("own", vec![to.path().into()]);
    crate::photos_import_own::start(&e);
    // the place taken away is said nowhere, so it is not said again either
    assert!(!u.values().any(|f| String::from_utf8_lossy(f).contains("47.56")));
    let mut was = items(&d);
    for i in &mut was {
        let mut dates = i.dates();
        if i.id == [2; 32] { dates.own.as_mut().unwrap().place = None; }
        i.set_dates(&dates);
    }
    assert_eq!(was, items(&e));
    let of = |n: u8| library_of(&e).unwrap().read().library().get(&[n; 32]).unwrap().clone();
    assert_eq!((dates::words(&dates::date(&of(1))), dates::file_date(&of(1)).taken), ("Summer 1974".into(), T + 86_400 * 40));
    assert!(u.keys().any(|k| k.starts_with("Photos/1974/")), "{:?}", u.keys());
    assert_eq!(of(3).dates().own.unwrap().place, Some(library::Place { lat: -42.5, lon: 71.25 }));
    let of = |d: &Device| library_of(d).unwrap().read().album_kept(ALBUM).unwrap().unwrap();
    assert_eq!(of(&d).0.items, of(&e).0.items);
    assert_eq!((of(&d).0.name, of(&d).0.created), (of(&e).0.name, of(&e).0.created));
}

#[test]
fn photos_an_export_goes_on_where_it_stopped() {
    let (a, to, once) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2, 3, 4]);
    edit(&d, 2);
    let plan = begin(&d, ask(to.path()), &None).unwrap();
    // as the app's end leaves it: two whole, the third half written
    let albums = Albums::of(&d, &plan).unwrap();
    let mut plan_then = plan.clone();
    let mut open = resume(&d, &plan, &albums).map_err(|e| e.0).unwrap();
    for n in 0..3 { One::of(&d, &plan, &albums, n).map_err(|e| e.0).unwrap().unwrap().write(&d, &mut plan_then, &albums, n, &mut open).map_err(|_| "no").unwrap(); }
    let third = open.zip.entries()[5].at;
    drop(open);
    let path = part(&plan);
    assert!(files(to.path()) == [path.file_name().unwrap().to_str().unwrap()], "no zip has its name before it is whole");
    File::options().write(true).open(&path).unwrap().set_len(third + 100).unwrap();
    // the second is not as it was written: it is written again, the first stays
    change(&d, 2, |l| l.caption(&[2; 32], Some("since".into())));
    let again = resume(&d, &plan, &albums).map_err(|e| e.0).unwrap();
    assert_eq!(again.photos.iter().map(|p| p.0).collect::<Vec<_>>(), [0]);
    drop(again);
    // after a lock it goes on by itself, and is as if it had never stopped
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    d.photos(&json!({ "do": "session" })).unwrap();
    assert_eq!(state(&d).unwrap()["over"], false);
    let st = go(&d);
    assert_eq!((st["over"].as_bool(), st["written"].as_u64()), (Some(true), Some(4)), "{st}");
    export(&d, ask(once.path()));
    let (x, y) = (unpacked(to.path()), unpacked(once.path()));
    assert!(x.keys().eq(y.keys()) && x.iter().all(|(k, v)| k == form::LIBRARY || y[k] == *v));
    // the app ended between a zip's end and its note: it is not written twice
    let mut p = kept(&d).unwrap().unwrap();
    p.zips.clear();
    p.over = false;
    keep(&d, Some(&p)).unwrap();
    assert_eq!((go(&d)["written"].as_u64(), files(once.path()).len()), (Some(4), 1));
}

#[test]
fn photos_an_export_holds_no_trash_and_no_hidden_ones_unasked() {
    let (a, to, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2, 3, 4, 9]);
    album(&d, &[1, 2, 3]);
    change(&d, 1, |l| l.trash(&[1; 32], T));
    change(&d, 2, |l| l.hide(&[2; 32], true));
    // a moving half is where its photo is
    change(&d, 9, |l| l.set_facts(&[9; 32], &Facts { with: Some(With { of: [2; 32], part: As::Motion }), ..Facts::default() }));
    // nor is it said how many are hidden
    assert_eq!(look(&d, &Ask { hidden: true, ..ask(to.path()) }).unwrap()["photos"], 2);
    begin(&d, ask(to.path()), &None).unwrap();
    // and one put in Trash since it began is left out
    change(&d, 4, |l| l.trash(&[4; 32], T));
    let st = go(&d);
    assert_eq!((st["written"].as_u64(), st["gone"].as_u64(), st["over"].as_bool()), (Some(1), Some(1), Some(true)), "{st}");
    let of = |to: &Path| {
        let u = unpacked(to);
        // in no list either
        for n in [1u8, 2, 9] { assert!(!u.values().any(|f| String::from_utf8_lossy(f).contains(&hex::encode([n; 32]))), "{n}"); }
        u.values().filter(|f| f.starts_with(&[0xff, 0xd8]) || f.get(4..8) == Some(b"ftyp")).count()
    };
    assert_eq!(of(to.path()), 1);
    // nor by choosing them one by one
    assert!(begin(&d, Ask { ids: vec![hex::encode([1; 32]), hex::encode([2; 32])], ..ask(two.path()) }, &None).is_err());
}

#[test]
fn photos_an_export_names_what_it_could_not_read() {
    let (a, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2, 3]);
    let at = library_of(&d).unwrap().read().original_at(&[2; 32], false).unwrap();
    Store(&d).delete(&at).unwrap();
    let st = export(&d, ask(to.path()));
    assert_eq!((st["written"].as_u64(), st["total"].as_u64(), st["missed"].as_u64()), (Some(2), Some(3), Some(1)), "{st}");
    let (u, file) = (unpacked(to.path()), st["missing"][0]["file"].as_str().unwrap().to_string());
    assert!(String::from_utf8_lossy(&u[form::MISSING]).contains(&file) && !u.contains_key(&file));
}

#[test]
fn photos_an_export_is_read_back_before_it_has_its_name() {
    let (a, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1]);
    let mut plan = begin(&d, ask(to.path()), &None).unwrap();
    let albums = Albums::of(&d, &plan).unwrap();
    let mut open = begin_zip(&plan, &albums).map_err(|e| e.0).unwrap();
    One::of(&d, &plan, &albums, 0).map_err(|e| e.0).unwrap().unwrap().write(&d, &mut plan, &albums, 0, &mut open).map_err(|_| "no").unwrap();
    // the disk kept something else
    let mut f = File::options().write(true).open(part(&plan)).unwrap();
    f.seek(SeekFrom::Start(200)).unwrap();
    f.write_all(b"other").unwrap();
    assert!(finish(&d, &mut plan, &albums, open).is_err_and(|e| e.0.contains("did not keep")));
    assert!(plan.zips.is_empty() && !files(to.path()).iter().any(|f| f.ends_with(".zip")));
    // and it is written again
    assert_eq!(go(&d)["written"], 1);
    assert!(unpacked(to.path()).values().any(|b| *b == bytes(1)));
}

#[test]
fn photos_an_export_is_of_an_album_or_a_year_and_writes_over_nothing() {
    let (a, to) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2, 3, 4]);
    album(&d, &[3, 1]);
    change(&d, 1, |l| l.set_facts(&[1; 32], &Facts { people: vec!["Ana Who".into()], ..Facts::default() }));
    let st = export(&d, Ask { album: Some(ALBUM.into()), folders: true, ..ask(to.path()) });
    assert_eq!(st["written"], 2);
    let u = unpacked(to.path());
    assert_eq!(u.keys().filter(|k| k.starts_with("Albums/Trip- one_two/") && k.to_lowercase().ends_with(".jpg")).count(), 2, "{:?}", u.keys());
    // names of people only where they were ticked
    assert!(!u.values().any(|f| String::from_utf8_lossy(f).contains("Ana Who")));
    // (1 and up are forty days apart, from the middle of November 2023)
    let st = export(&d, Ask { year: Some(2023), ..ask(to.path()) });
    assert_eq!((st["written"].as_u64(), files(to.path()).len()), (Some(1), 2), "{st}");
}

// of e2e_album.rs: what its owner alone knows of the photo, and the member's export
pub(crate) fn with_a_place(d: &Device, id: &str) {
    let id = fingerprint::parse(id).unwrap();
    library_of(d).unwrap().write().change(&Store(d), &id, now() as i64, |l| {
        let i = Item { place: Some(library::Place { lat: 42.5, lon: 71.25 }), caption: Some("at home".into()), ..l.get(&id).unwrap().clone() };
        l.set_details(&id, &i)
    }).unwrap();
}
pub(crate) fn an_album_s_photo_comes_along(d: &Device, id: &str, photo: &[u8]) {
    let to = tempfile::tempdir().unwrap();
    let st = export(d, ask(to.path()));
    assert_eq!((st["written"].as_u64(), st["missed"].as_u64()), (Some(1), Some(0)), "{st}");
    let u = unpacked(to.path());
    assert!(u.values().any(|b| b == photo));
    let l: Library = serde_json::from_slice(&u[form::LIBRARY]).unwrap();
    assert_eq!((l.photos[0].id.as_str(), l.photos[0].shared_by.as_deref(), l.albums[0].name.as_str()), (id, Some("ann"), "Lake"));
    for (n, b) in u.iter().filter(|(_, b)| *b != photo) {
        let t = String::from_utf8_lossy(b);
        assert!(!t.contains("42.5") && !t.contains("42,30") && !t.contains("at home"), "{n}");
    }
}

#[test]
fn photos_anothers_photo_has_neither_its_place_nor_its_edits_beside_it() {
    // what an album shows of it is all there is: whatever else came with it is not said
    let e: Their = serde_json::from_value(json!({ "id": hex::encode([5; 32]), "by": "Ann", "taken": T, "kind": "jpeg", "place": { "lat": 42.5, "lon": 71.25 }, "edits": { "turns": 1 }, "caption": "mine" })).unwrap();
    let p = their(&e);
    assert_eq!((p.place.is_none(), p.edits.is_none(), p.caption.is_none(), p.shared_by.as_deref()), (true, true, true, Some("Ann")));
    let x = String::from_utf8(xmp::of(&p)).unwrap();
    assert!(!x.contains("GPS") || x.contains("GPSVersionID") && !x.contains("GPSLatitude"));
}

#[test]
fn photos_an_export_from_the_page_goes_only_where_the_person_picked() {
    let (a, to, other) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1]);
    let begin = json!({ "do": "exportStart", "to": other.path(), "size": 0 });
    assert!(asked(&d, "exportStart", &begin, &None).is_err());
    picked(&d, Some(to.path().into())).unwrap();
    // the dialog closed again changes nothing
    assert_eq!(picked(&d, None).unwrap()["folder"], json!(to.path()));
    assert_eq!(asked(&d, "exportStart", &begin, &None).unwrap()["photos"], 1);
    let st = (0..200).map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); state(&d).unwrap() }).find(|s| s["over"] == true).unwrap();
    assert_eq!((st["written"].as_u64(), files(to.path()).len(), files(other.path()).len()), (Some(1), 1, 0));
}

#[test]
fn photos_a_program_exports_only_with_all_of_photos_and_never_the_hidden_ones() {
    use crate::photos_agent::PhotosAgentExt;
    use commonty_agent::proto::{Grant, Request};
    use commonty_agent::server::Reply;
    let (a, to, two) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = open_at(a.path());
    bring(&d, &[1, 2]);
    album(&d, &[1]);
    change(&d, 2, |l| l.hide(&[2; 32], true));
    change(&d, 1, |l| l.set_facts(&[1; 32], &Facts { people: vec!["Ana Who".into()], ..Facts::default() }));
    let asks = |r: Request, g: &Grant| d.photos_agent(r, "p", g, None, &mut |_| Ok(true));
    let zips = || Request::PhotosExportZips { to: to.path().to_str().unwrap().into(), album: Some(ALBUM.into()), year: None, size: 0 };
    let some = Grant { write: true, edit: false, albums: Some(vec![ALBUM.into()]), people: false };
    assert!(asks(zips(), &some).is_err() && asks(Request::PhotosExportState, &some).is_err());
    assert!(files(to.path()).is_empty());
    let all = Grant::read_only();
    asks(Request::PhotosExportZips { to: to.path().to_str().unwrap().into(), album: None, year: None, size: 0 }, &all).unwrap();
    let told = || match asks(Request::PhotosExportState, &all) { Ok(Reply::Json(v)) => v, _ => panic!("no answer") };
    let st = (0..200).map(|_| { std::thread::sleep(std::time::Duration::from_millis(50)); told() }).find(|s| s["over"] == true).unwrap();
    assert_eq!((st["written"].as_u64(), st["total"].as_u64()), (Some(1), Some(1)));
    assert!(!unpacked(to.path()).values().any(|f| String::from_utf8_lossy(f).contains("Ana Who")));
    // nor does it learn of one the person makes with them
    begin(&d, Ask { hidden: true, ..ask(two.path()) }, &Some(PIN.to_string().into())).unwrap();
    assert!(asks(Request::PhotosExportState, &all).is_err());
}

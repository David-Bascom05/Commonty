//! Every way to hide, trash or delete a photo tells every part, and after it
//! nothing of a hidden photo is where none may be. A part that keeps something
//! and forgot its line fails here: what this device keeps and answers is
//! looked through whole, not part by part.
use super::*;
use crate::photos::{PhotosExt, parts};
use crate::photos_agent::PhotosAgentExt;
use crate::photos_import::PhotosImportExt;
use crate::photos_parts::Part;
use crate::photos_undo::tests::device;
use base64::Engine;
use commonty_agent::proto::Request;
use commonty_app_device::testing::PIN;
use commonty_app_core::lock::Why;
use serde_json::{json, Value};
use std::sync::Mutex;

// What a part was told
#[derive(Default)]
struct Told(Mutex<Vec<(Now, Vec<Id>)>>);
impl Part for Told {
    fn locked(&self) { self.0.lock().unwrap().clear(); }
    fn hidden_closed(&self) {}
    fn holds(&self, _: &Id) -> bool { false }
}
pub(super) fn told(a: &After) -> Result<(), String> {
    // no change is held: a part may make one
    drop(a.lib.write());
    parts(a.device)?.of::<Told>().0.lock().unwrap().push((a.now, a.ids.to_vec()));
    Ok(())
}
fn heard(d: &Device) -> Vec<(Now, Vec<Id>)> { std::mem::take(&mut *parts(d).unwrap().of::<Told>().0.lock().unwrap()) }

pub(crate) fn ids(of: &[Value]) -> Vec<Id> { of.iter().map(|v| commonty_photos_core::fingerprint::parse(v.as_str().unwrap()).unwrap()).collect() }
fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap() }
fn program(d: &Device, r: Request) { d.photos_agent(r, "a", &commonty_agent::proto::Grant::all(), None, &mut |_| Ok(true)).unwrap(); }
fn hex_of(ids: &[Value]) -> Vec<String> { ids.iter().map(|i| i.as_str().unwrap().to_string()).collect() }
fn open_hidden(d: &Device) { d.photos_open_hidden(&Some(zeroize::Zeroizing::new(PIN.into()))).unwrap(); }

// another device of the person's makes this change, and this one reads it
fn elsewhere(d: &Device, ids: &[Value], f: impl Fn(&mut commonty_photos_core::library::Library, &Id) -> Result<(), String>) {
    let dir = tempfile::tempdir().unwrap();
    let mut other = Photos::open(dir.path(), [1; 32], library_of(d).unwrap().read().fp_key(), commonty_photos_store::facts::Facts::new(d.records_lent(commonty_photos_store::facts::APP))).unwrap();
    other.refresh(&Store(d)).unwrap();
    for i in self::ids(ids) { other.change(&Store(d), &i, commonty_app_device::device::now() as i64 + 1, |l| f(l, &i)).unwrap(); }
    ask(d, json!({ "do": "refresh" }));
}

fn import(d: &Device, src: &std::path::Path) -> Value {
    let path = src.join("scan.jpg");
    if !path.exists() { image::RgbImage::from_pixel(64, 48, image::Rgb([9, 90, 200])).save(&path).unwrap(); }
    d.photos_import_run(vec![commonty_photos_import::plan::Found { name: "scan.jpg".into(), path, from: "Imported from Ente".into(), modified: 1_798_135_325, ..Default::default() }]);
    let st = d.photos_import_state();
    assert_eq!((&st["stage"], &st["failed"]), (&"Done".into(), &0.into()), "{st}");
    let lib = library_of(d).unwrap().read();
    let id = lib.library().items.values().find(|i| i.name == "scan.jpg").unwrap().id;
    json!(hex::encode(id))
}

type Way = (&'static str, fn(&Device, &[Value]));
/// Every way in that hides photos. A part with something to let go of where
/// another has its own test (a shared album's) runs that over these too.
pub(crate) const HIDES: &[Way] = &[
    ("one", |d, ids| for i in ids { ask(d, json!({ "do": "hide", "id": i })); }),
    ("many", |d, ids| { ask(d, json!({ "do": "many", "what": "hide", "ids": ids })); }),
    ("a program", |d, ids| program(d, Request::PhotosHide { ids: hex_of(ids) })),
    ("another device", |d, ids| elsewhere(d, ids, |l, i| l.hide(i, true))),
    ("unhiding taken back", |d, ids| {
        ask(d, json!({ "do": "many", "what": "hide", "ids": ids }));
        open_hidden(d);
        let shown = ask(d, json!({ "do": "many", "what": "hide", "on": false, "ids": ids }));
        d.photos_close_hidden().unwrap();
        d.photos_prefetch(&json!({ "view": "timeline" }));
        ask(d, json!({ "do": "undo", "of": shown["undo"] }));
    }),
];

// Whether these bytes name the photo: its id as it is, in hex, or in base64
// wherever it stands in there
fn names(bytes: &[u8], id: &Id) -> bool {
    let has = |what: &[u8]| bytes.windows(what.len()).any(|w| w == what);
    let in_64 = |skip: usize| {
        // the letters that are the id's alone, with `skip` bytes before it
        let all = [vec![0; skip], id.to_vec(), vec![0; 3]].concat();
        let text = base64::engine::general_purpose::STANDARD.encode(all);
        text.as_bytes()[(skip * 8).div_ceil(6)..(skip + 32) * 8 / 6].to_vec()
    };
    has(id) || has(hex::encode(id).as_bytes()) || (0..3).any(|n| has(&in_64(n)))
}

// Every record a part keeps on this device, in the clear. They are found as
// files, so that one nobody thought of here is among them; its name is part of
// its seal, and what does not open fails the test
fn kept(d: &Device) -> Vec<(String, Vec<u8>)> {
    let key = crate::photos::cache_key(&d.dir.join("photos"), d.with_client(|c| Ok(c.device_key())).unwrap().as_ref()).unwrap();
    std::fs::read_dir(d.dir.join("photos/cache")).unwrap().filter_map(|f| {
        let path = f.unwrap().path();
        let file = path.file_name()?.to_str()?.to_string();
        // (the other of the two each is written as)
        if !file.starts_with("local_") || file.ends_with(".twin") { return None; }
        let bytes = std::fs::read(&path).unwrap();
        let (flat, sealed) = match file.strip_suffix(".kept") { Some(f) => (f, &bytes[40..]), None => (file.as_str(), &bytes[..]) };
        // '/' and '.' are '_' in a file's name
        let parts: Vec<&str> = flat.split('_').collect();
        let all = (0..2u32.pow(parts.len() as u32 - 1)).map(|n| parts.iter().enumerate().map(|(i, p)| match i { 0 => p.to_string(), _ => format!("{}{p}", if n >> (i - 1) & 1 == 0 { '/' } else { '.' }) }).collect::<String>());
        let open = all.filter_map(|name| Some((commonty_storage::crypto::open(&key, name.as_bytes(), sealed).ok()?, name))).next();
        let (clear, name) = open.unwrap_or_else(|| panic!("{file} does not open, so nobody knows what it says"));
        Some((name.trim_start_matches("local/").to_string(), clear.to_vec()))
    }).collect()
}
// what may name a hidden photo, sealed on this device, and why
const MAY: &[(&str, &str)] = &[("drafts", "an edit not saved yet: lost if it went, and only Hidden opens it")];

/// Nothing of these is where a hidden photo may not be, with Hidden closed
pub(crate) fn nowhere(d: &Device, ids: &[Id], way: &str) {
    for id in ids {
        for (name, bytes) in kept(d) {
            assert!(!names(&bytes, id) || MAY.iter().any(|(n, _)| *n == name), "hidden by {way}, and kept in {name}");
        }
        assert!(!parts(d).unwrap().holds(id), "hidden by {way}, and held in memory");
    }
    let mut asks: Vec<Value> = ["open", "summary"].iter().flat_map(|a| ["timeline", "favourites", "trash"].map(|v| json!({ "do": a, "view": v }))).collect();
    asks.extend(["named", "places", "albums"].map(|a| json!({ "do": a })));
    for a in ask(d, json!({ "do": "albums" })).as_array().unwrap() { asks.push(json!({ "do": "album", "album": a["id"] })); }
    for v in ["timeline", "favourites"] {
        for m in ask(d, json!({ "do": "summary", "view": v })).as_array().unwrap() { asks.push(json!({ "do": "month", "view": v, "month": m["month"] })); }
    }
    for a in asks {
        let said = ask(d, a.clone()).to_string();
        for id in ids { assert!(!said.contains(&hex::encode(id)), "hidden by {way}, and in the answer to {a}"); }
    }
    for id in ids { assert!(d.photos(&json!({ "do": "details", "id": hex::encode(id) })).is_err(), "hidden by {way}, and shown"); }
}

// three photos that are everywhere a photo can be: glances made, a favourite,
// in an album, with a draft
fn everywhere(dir: &std::path::Path) -> (Device, Vec<Value>) {
    let (d, of) = device(dir, 3);
    ask(&d, json!({ "do": "many", "what": "favourite", "ids": of }));
    let album = "ab".repeat(16);
    ask(&d, json!({ "do": "albumNew", "album": album, "name": "Trip" }));
    ask(&d, json!({ "do": "albumAdd", "album": album, "ids": of }));
    ask(&d, json!({ "do": "draft", "id": of[0], "recipe": { "turns": 1 }, "over": null }));
    d.photos_prefetch(&json!({ "view": "timeline" }));
    (d, of)
}

#[test]
fn a_hidden_photo_is_kept_nowhere_however_it_was_hidden() {
    for (way, hide) in HIDES {
        let tmp = tempfile::tempdir().unwrap();
        let (d, of) = everywhere(tmp.path());
        let hidden = ids(&of[..2]);
        for id in &hidden {
            let (here, held) = (kept(&d), parts(&d).unwrap().holds(id));
            assert!(here.iter().any(|(n, b)| n == "glances" && names(b, id)) && held, "nothing to let go of, and nothing is tested: {:?} {held}", here.iter().map(|(n, b)| (n, b.len())).collect::<Vec<_>>());
        }
        hide(&d, &of[..2]);
        nowhere(&d, &hidden, way);
        // nor does a pass behind the window bring it back
        d.photos_prefetch(&json!({ "view": "timeline" }));
        nowhere(&d, &hidden, way);
        let still = ids(&of[2..]);
        assert!(kept(&d).iter().any(|(n, b)| n == "glances" && names(b, &still[0])), "{way}: the others stay");
        // the edit nobody saved is there when Hidden is opened
        open_hidden(&d);
        assert!(ask(&d, json!({ "do": "edits", "id": of[0] }))["draft"]["recipe"]["turns"] == 1, "{way}");
    }
}

// A photo that was hidden, and in Trash, and is imported once more: out of
// Trash it comes, and hidden it stays
#[test]
fn an_import_shows_nothing_of_a_hidden_photo() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (d, _) = everywhere(tmp.path());
    let one = import(&d, src.path());
    d.photos_prefetch(&json!({ "view": "timeline" }));
    for what in ["trash", "hide"] { ask(&d, json!({ "do": "many", "what": what, "ids": [one] })); }
    heard(&d);
    assert_eq!(import(&d, src.path()), one);
    let id = ids(std::slice::from_ref(&one));
    assert_eq!(heard(&d), [(Now::Restored, id.clone())]);
    d.photos_prefetch(&json!({ "view": "timeline" }));
    nowhere(&d, &id, "an import");
}

#[test]
fn every_way_in_tells_which_photos_and_what_was_done() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let (d, of) = device(tmp.path(), 3);
    let (one, all) = (ids(&of[..1]), ids(&of));
    let many = |what: &str, on: bool| ask(&d, json!({ "do": "many", "what": what, "on": on, "ids": of }));
    open_hidden(&d);
    for (what, on, now) in [("hide", true, Now::Hidden), ("hide", false, Now::Shown), ("trash", true, Now::Trashed), ("restore", true, Now::Restored)] {
        ask(&d, json!({ "do": what, "on": on, "id": of[0] }));
        assert_eq!(heard(&d), [(now, one.clone())], "one: {what} {on}");
    }
    for (what, on, now, back) in [("hide", true, Now::Hidden, Now::Shown), ("trash", true, Now::Trashed, Now::Restored)] {
        let done = many(what, on);
        assert_eq!(heard(&d), [(now, all.clone())], "many: {what}");
        ask(&d, json!({ "do": "undo", "of": done["undo"] }));
        assert_eq!(heard(&d), [(back, all.clone())], "{what} taken back");
    }
    many("favourite", true);
    ask(&d, json!({ "do": "favourite", "id": of[0], "on": false }));
    assert_eq!(heard(&d), [], "a favourite is nobody's concern");
    // those it was done to, not those asked for
    ask(&d, json!({ "do": "trash", "id": of[0] }));
    many("trash", true);
    assert_eq!(heard(&d), [(Now::Trashed, one.clone()), (Now::Trashed, all[1..].to_vec())]);
    many("restore", true);
    heard(&d);

    program(&d, Request::PhotosTrash { ids: hex_of(&of) });
    program(&d, Request::PhotosRestore { ids: hex_of(&of) });
    program(&d, Request::PhotosHide { ids: hex_of(&of) });
    assert_eq!(heard(&d), [(Now::Trashed, all.clone()), (Now::Restored, all.clone()), (Now::Hidden, all.clone())], "a program");

    // (told in the order the library lists them)
    let mut sorted = all.clone();
    sorted.sort_unstable();
    elsewhere(&d, &of, |l, i| { l.hide(i, false)?; l.trash(i, 5) });
    assert_eq!(heard(&d), [(Now::Shown, sorted.clone()), (Now::Trashed, sorted.clone())], "another device");
    ask(&d, json!({ "do": "refresh" }));
    assert_eq!(heard(&d), [], "nothing changed since");

    ask(&d, json!({ "do": "restore", "id": of[0] }));
    heard(&d);
    ask(&d, json!({ "do": "emptyTrash" }));
    let mut gone = all[1..].to_vec();
    gone.sort_unstable();
    assert_eq!(heard(&d), [(Now::Gone, gone)], "Trash emptied");

    let scan = import(&d, src.path());
    ask(&d, json!({ "do": "trash", "id": scan }));
    heard(&d);
    import(&d, src.path());
    assert_eq!(heard(&d), [(Now::Restored, ids(&[scan]))], "an import");
}

#[test]
fn what_a_part_holds_is_one_while_the_library_is_open_and_gone_at_a_lock() {
    let tmp = tempfile::tempdir().unwrap();
    let (d, of) = everywhere(tmp.path());
    heard(&d);
    let held = parts(&d).unwrap();
    assert!(std::sync::Arc::ptr_eq(&held.of::<Told>(), &parts(&d).unwrap().of::<Told>()));
    ask(&d, json!({ "do": "trash", "id": of[0] }));
    let (told, one) = (held.of::<Told>(), ids(&of)[1]);
    assert!(told.0.lock().unwrap().len() == 1 && held.holds(&one));
    d.lock(Why::Asked);
    // also for who still holds them, as a pass behind the window does
    assert!(told.0.lock().unwrap().is_empty() && !held.holds(&one));
    assert!(parts(&d).is_err());
    d.unlock(Some(PIN)).unwrap();
    assert!(!std::sync::Arc::ptr_eq(&held, &parts(&d).unwrap()));
}

// The files that change photos themselves, and tell the parts themselves
// (`after`, `around`). One is added only where a change says more than
// photos_many.rs does, in the same write; it has a test that it tells
const TELL: &[&str] = &["photos_many.rs", "photos_after.rs", "photos_compare.rs", "photos_import.rs"];

// A new way in that changes photos by itself is found here
#[test]
fn nothing_else_hides_trashes_or_deletes_photos() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut read = 0;
    for f in std::fs::read_dir(src).unwrap() {
        let path = f.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if !name.ends_with(".rs") || name.starts_with("e2e") || name == "photos_after_tests.rs" { continue; }
        read += 1;
        let text = std::fs::read_to_string(&path).unwrap();
        if TELL.contains(&name.as_str()) { assert!(text.contains("after(") || text.contains("around("), "{name} tells nobody"); continue; }
        // (a file's tests stand at its end)
        for (n, line) in text.split("#[test]").next().unwrap().lines().enumerate() {
            let does = [".hide(", ".trash(", ".restore(", ".purge(", ".daily(", ".refresh(&"].iter().find(|w| line.contains(**w));
            assert!(does.is_none() || line.contains("photos_after::around("), "{name}:{}: goes through photos_many::each, photos_after::refresh or around, so that every part is told: {}", n + 1, line.trim());
        }
    }
    assert!(read > 20, "the files were not read");
}

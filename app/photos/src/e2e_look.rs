//! The look at the library and what is found by it, on made-up devices, with
//! a model made up by hand (commonty_looks::made_up) in the engine's own
//! process: it knows red, green and blue.
use crate::e2e_filing::{two, Two};
use crate::photos::{PhotosExt, Store};
use crate::photos_after::tests::{nowhere, HIDES};
use crate::photos_by_look;
use commonty_ai_runtime::store::Store as Models;
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::find::{find, Asked, Chip, Found, How};
use commonty_app_device::testing::{alone, PIN};
use commonty_app_looks as looks;
use commonty_photos_store::Blobs;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub(crate) const RED: [u8; 3] = [230, 20, 20];
pub(crate) const GREEN: [u8; 3] = [20, 220, 30];
pub(crate) const BLUE: [u8; 3] = [20, 30, 230];

/// The look comes again as seldom as in the app, not as often as the tests want it
pub(crate) static AS_IN_THE_APP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const ENGINE: &str = "e2e_look::the_engine";
/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() { looks::testing::engine(); }

/// The model is on this device, and the look begins
pub(crate) fn looking(d: &Device) {
    looks::testing::made_up(&d.dir, ENGINE);
    photos_by_look::watch(d);
}

fn jpeg(c: [u8; 3]) -> Vec<u8> {
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 95).encode_image(&image::RgbImage::from_pixel(160, 120, image::Rgb(c))).unwrap();
    out
}
const DAY: i64 = 86_400;
pub(crate) fn add(d: &Device, photos: &[(&str, [u8; 3])]) -> Vec<Value> {
    // (each its own bytes: the same twice is one photo)
    static N: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
    let files = photos.iter().enumerate().map(|(i, (name, c))| {
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst) % 20;
        (format!("{name}.jpg"), jpeg([c[0].saturating_add(n), c[1].saturating_add(n / 2), c[2]]), 1_735_000_000 + i as i64 * 200 * DAY)
    }).collect();
    d.photos_add(files).unwrap().as_array().unwrap().iter().map(|a| a["id"].clone()).collect()
}
pub(crate) fn ask(d: &Device, v: Value) -> Value { d.photos(&v).unwrap_or_else(|e| panic!("{v}: {e}")) }
pub(crate) fn until(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(40), "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
fn search(d: &Device, words: &str, chips: Vec<Chip>) -> Found {
    find(d, Asked { app: "photos".into(), words: words.into(), chips, by: "t".into(), turn: 1, ..Asked::default() }).unwrap()
}
pub(crate) fn ids(f: &Found) -> Vec<Value> { f.hits.iter().map(|h| json!(h.id)).collect() }
fn seen(d: &Device) -> (Value, Value) {
    let s = photos_by_look::state(d).unwrap();
    (s["seen"].clone(), s["of"].clone())
}
fn all_seen(d: &Device, n: usize) { until("all looked at", || seen(d) == (json!(n), json!(n))); }
/// Whether what is kept of looks, in storage, names this photo
fn kept(d: &Device, id: &Value) -> bool {
    let id = hex::decode(id.as_str().unwrap()).unwrap();
    let b = Store(d);
    b.list("photos/l/").unwrap().iter().any(|(n, _)| b.get(n).is_ok_and(|f| f.windows(32).any(|w| w == id)))
}
fn device(dir: &std::path::Path) -> Device {
    crate::register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d
}

#[test]
fn photos_are_found_by_what_they_show_under_those_found_by_name() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of = add(&d, &[("a", RED), ("b", GREEN), ("red car", BLUE), ("c", RED)]);
    assert_eq!(ids(&search(&d, "red", vec![])), [of[2].clone()], "by its name alone, before anything was looked at");
    looking(&d);
    all_seen(&d, 4);
    let f = search(&d, "red", vec![]);
    assert_eq!(f.n, Some(3));
    assert_eq!((f.hits[0].id.as_str(), f.hits[0].how), (of[2].as_str().unwrap(), How::Named));
    assert!(f.hits[1..].iter().all(|h| h.how == How::Looks) && ids(&f).contains(&of[0]) && ids(&f).contains(&of[3]));
    // German too, and a word the model does not know finds nothing
    assert_eq!(ids(&search(&d, "grün", vec![])), [of[1].clone()]);
    assert_eq!(search(&d, "xylophone", vec![]).n, Some(0));
    // a year narrows what looks like the rest, typed or chosen
    let year = |y: &str| vec![Chip { kind: "year".into(), value: y.into(), n: None }];
    assert_eq!(ids(&search(&d, "rot 2024", vec![])), [of[0].clone()]);
    assert_eq!(ids(&search(&d, "rot", year("2024"))), [of[0].clone()]);
    // one that comes in is found soon, by itself
    let new = add(&d, &[("d", GREEN)]);
    until("the new photo", || ids(&search(&d, "green", vec![])).contains(&new[0]));
    // and in Photos' own view of a search: under the months, with no month of its own
    let o = ask(&d, json!({ "do": "open", "view": "search/red" }));
    assert_eq!(o["summary"].as_array().unwrap().iter().map(|m| m["count"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2], "{o}");
    assert_eq!(o["summary"][1]["month"], 0);
    assert_eq!(ask(&d, json!({ "do": "month", "view": "search/red", "month": 0 })).as_array().unwrap().len(), 2);
}

/// The threat: a hidden or deleted photo is found still, or its numbers stay
#[test]
fn photos_a_hidden_or_deleted_photo_is_found_by_nothing_and_its_numbers_go() {
    for (way, hide) in HIDES {
        let dir = tempfile::tempdir().unwrap();
        let d = device(dir.path());
        let of = add(&d, &[("a", RED), ("b", RED), ("c", GREEN)]);
        looking(&d);
        all_seen(&d, 3);
        assert!(kept(&d, &of[0]) && search(&d, "red", vec![]).n == Some(2), "{way}");
        hide(&d, &of[..1]);
        nowhere(&d, &crate::photos_after::tests::ids(&of[..1]), way);
        assert_eq!(ids(&search(&d, "red", vec![])), [of[1].clone()], "{way}");
        until(way, || !kept(&d, &of[0]));
        // the look goes on, and not at that one
        let new = add(&d, &[("new", GREEN)]);
        until("a new one", || kept(&d, &new[0]));
        assert!(!kept(&d, &of[0]), "{way}");
    }
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of = add(&d, &[("a", RED), ("b", RED)]);
    looking(&d);
    all_seen(&d, 2);
    ask(&d, json!({ "do": "trash", "id": of[0], "on": true }));
    assert_eq!(ids(&search(&d, "red", vec![])), [of[1].clone()]);
    until("Trash", || !kept(&d, &of[0]));
    ask(&d, json!({ "do": "restore", "id": of[0] }));
    until("looked at again", || search(&d, "red", vec![]).n == Some(2));
}

/// A program lists by looks too, of what it may see alone
#[test]
fn photos_a_program_finds_by_looks_only_in_the_albums_it_was_given() {
    use crate::photos_agent::PhotosAgentExt;
    use commonty_agent::proto::{Grant, Request};
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of = add(&d, &[("a", RED), ("b", GREEN), ("c", RED)]);
    let album = "a".repeat(32);
    ask(&d, json!({ "do": "albumNew", "album": album, "name": "One" }));
    ask(&d, json!({ "do": "albumAdd", "album": album, "ids": of[..2] }));
    looking(&d);
    all_seen(&d, 3);
    let say = |grant: &Grant, req: Value| match d.photos_agent(serde_json::from_value::<Request>(req).unwrap(), "p", grant, None, &mut |_| Ok(true)).unwrap() { commonty_agent::server::Reply::Json(v) => v, _ => panic!() };
    let red = json!({ "do": "photos.list", "looks_like": "red" });
    let n = |v: &Value| v["photos"].as_array().unwrap().len();
    assert_eq!(n(&say(&Grant::read_only(), red.clone())), 2);
    let some = Grant { write: false, edit: false, albums: Some(vec![album]), people: false };
    let one = say(&some, red.clone());
    assert!(n(&one) == 1 && one["photos"][0]["id"] == of[0], "{one}");
    assert_eq!(say(&some, json!({ "do": "find", "app": "photos", "words": "red" }))["n"], 1);
    ask(&d, json!({ "do": "hide", "id": of[0], "on": true }));
    assert_eq!(n(&say(&some, red)), 0);
}

/// Cropped or coloured anew, it is another picture
#[test]
fn photos_an_edited_photo_is_found_by_what_it_shows_now() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    // red on the left and green on the right
    let img = image::RgbImage::from_fn(200, 100, |x, _| image::Rgb(if x < 100 { RED } else { GREEN }));
    let mut both = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut both, 95).encode_image(&img).unwrap();
    let id = d.photos_add(vec![("x.jpg".into(), both, 1_735_000_000)]).unwrap()[0]["id"].clone();
    looking(&d);
    all_seen(&d, 1);
    let recipe = serde_json::to_value(commonty_photos_core::recipe::Recipe { crop: Some(commonty_photos_core::recipe::Rect { x: 0.0, y: 0.0, w: 0.45, h: 1.0 }), ..Default::default() }).unwrap();
    ask(&d, json!({ "do": "edit", "id": id, "recipe": recipe }));
    until("the crop", || !ids(&search(&d, "red", vec![])).is_empty() && ids(&search(&d, "green", vec![])).is_empty());
}

/// The threats: what the lock leaves in memory; what the switch leaves anywhere
#[test]
fn photos_a_lock_ends_the_look_and_the_switch_takes_all_of_it() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of = add(&d, &[("a", RED), ("b", GREEN)]);
    looking(&d);
    all_seen(&d, 2);
    let s = d.this_sitting().unwrap();
    assert!(!photos_by_look::like(&s, "red").is_empty());
    // whoever still holds it holds nothing after the lock
    let here = crate::photos::parts(&d).unwrap().of::<photos_by_look::Here>();
    assert!(here.index().is_some());
    d.lock(Why::Asked);
    assert!(here.index().is_none());
    assert!(photos_by_look::like(&s, "red").is_empty() && looks::words(&s, "red").is_err());
    d.unlock(Some(PIN)).unwrap();
    photos_by_look::watch(&d);
    // what was learned is read, and not learned again
    until("as before", || ids(&search(&d, "red", vec![])) == [of[0].clone()]);
    ask(&d, json!({ "do": "switch", "key": "looks", "on": false }));
    assert_eq!(search(&d, "red", vec![]).n, Some(0));
    assert!(Store(&d).list("photos/l/").unwrap().is_empty() && !looks::here(&d));
    std::thread::sleep(Duration::from_millis(300));
    assert!(Store(&d).list("photos/l/").unwrap().is_empty(), "nothing looks any more");
    ask(&d, json!({ "do": "switch", "key": "looks", "on": true }));
    looking(&d);
    until("made anew", || ids(&search(&d, "red", vec![])) == [of[0].clone()]);
}

/// One device looks, the other finds: it has read the numbers, sealed, from the box, which learns nothing of them
#[test]
fn photos_one_device_looks_and_the_other_finds_and_a_box_sees_only_sealed_bytes() {
    let Two { _w, laptop, other, store } = two();
    let of = add(&laptop, &[("a", RED), ("b", GREEN)]);
    looking(&laptop);
    all_seen(&laptop, 2);
    // (the other has the model, and no reason to look)
    looking(&other);
    let heard = || other.sync_on_signal(&commonty_app_device::feed::Pending { gap: true, ..Default::default() }, &|| {});
    until("the other finds it", || { heard(); ids(&search(&other, "red", vec![])) == [of[0].clone()] });
    use commonty_storage::boxes::PieceStore;
    let id = hex::decode(of[0].as_str().unwrap()).unwrap();
    let names = |b: &[u8]| b.windows(32).any(|w| w == id) || b.windows(8).any(|w| w == b"photos/l");
    let all = store.list("").unwrap();
    assert!(!all.is_empty());
    for n in all { assert!(!names(n.as_bytes()) && !store.get(&n).is_ok_and(|b| names(&b)), "{n}"); }
    // hidden on one, its numbers go from both
    ask(&laptop, json!({ "do": "hide", "id": of[0], "on": true }));
    until("gone from the other", || { heard(); ids(&search(&other, "red", vec![])).is_empty() && !kept(&other, &of[0]) });
}

/// A phone in place of this computer, for a test in a process of its own: whether the file named here is there is whether it charges
const PHONE: &str = "COMMONTY_TEST_PHONE";
pub(crate) fn phone() -> Option<photos_by_look::Phone> {
    std::env::var_os(PHONE).map(|at| photos_by_look::Phone { charging: std::path::Path::new(&at).exists(), hot: false })
}

/// The threat: a phone's battery is spent on it
#[test]
fn a_phone_looks_only_while_it_charges_and_finds_what_is_known_without() {
    let Some(power) = std::env::var_os(PHONE) else {
        let tmp = tempfile::tempdir().unwrap();
        let me = "e2e_look::a_phone_looks_only_while_it_charges_and_finds_what_is_known_without";
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", me, "--nocapture"]).env(PHONE, tmp.path().join("power")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    add(&d, &[("a", RED), ("b", GREEN)]);
    looking(&d);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!((seen(&d), photos_by_look::state(&d).unwrap()["charge"].clone()), ((json!(0), json!(2)), json!(true)));
    // (nor does it say to the others that it looks)
    assert!(Store(&d).get("photos/looking").is_err());
    std::fs::write(&power, b"").unwrap();
    all_seen(&d, 2);
    std::fs::remove_file(&power).unwrap();
    add(&d, &[("c", RED)]);
    std::thread::sleep(Duration::from_secs(1));
    assert_eq!(seen(&d), (json!(2), json!(3)));
    assert_eq!(search(&d, "red", vec![]).n, Some(1), "the search asks for no power");
}

/// The threat: on a phone just updated, every short video of the library is downloaded at once, on its battery
#[test]
fn a_phone_asks_an_old_librarys_files_of_live_photos_only_while_it_charges() {
    let Some(power) = std::env::var_os(PHONE) else {
        let tmp = tempfile::tempdir().unwrap();
        let me = "e2e_look::a_phone_asks_an_old_librarys_files_of_live_photos_only_while_it_charges";
        let out = std::process::Command::new(std::env::current_exe().unwrap()).args(["--exact", me, "--nocapture"]).env(PHONE, tmp.path().join("power")).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        return;
    };
    use crate::photos_mend::{mending_now, PhotosMendExt};
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let id = add(&d, &[("PXL_1.MP", RED)])[0].as_str().unwrap().to_string();
    until("the unlock's own mending is over", || !mending_now(&d.dir));
    // as an earlier version left it: nothing asked
    let p = crate::photos::library_of(&d).unwrap();
    p.write().change(&Store(&d), &hex::decode(&id).unwrap().try_into().unwrap(), 1, |l| { l.items.get_mut(&id).unwrap().other.remove("looked"); Ok(()) }).unwrap();
    let left = || p.read().library().unasked().len();
    d.photos_mend();
    assert_eq!(left(), 1, "not on its battery");
    std::fs::write(&power, b"").unwrap();
    d.photos_mend();
    assert_eq!(left(), 0);
}

static BREAKS: std::sync::Mutex<std::collections::BTreeSet<[u8; 32]>> = std::sync::Mutex::new(std::collections::BTreeSet::new());
/// What happens while one photo is looked at
type Meanwhile = Box<dyn FnOnce() + Send>;
static MEANWHILE: std::sync::Mutex<std::collections::BTreeMap<[u8; 32], Meanwhile>> = std::sync::Mutex::new(std::collections::BTreeMap::new());
pub(crate) fn broken(id: &[u8; 32]) -> Option<Vec<u8>> {
    let meanwhile = MEANWHILE.lock().unwrap().remove(id);
    if let Some(f) = meanwhile { f(); }
    BREAKS.lock().unwrap().contains(id).then(|| b"no picture".to_vec())
}

/// A photo that comes in during a long look is looked at next, and then the others' turn is: it waits for hours otherwise
#[test]
fn photos_one_that_comes_in_during_a_long_look_goes_first_and_ends_the_turn() {
    let dir = tempfile::tempdir().unwrap();
    let d = std::sync::Arc::new(device(dir.path()));
    let of = add(&d, &[("a", RED), ("b", RED), ("c", RED), ("d", RED), ("e", RED)]);
    looks::testing::made_up(&d.dir, ENGINE);
    let key = |v: &Value| <[u8; 32]>::try_from(hex::decode(v.as_str().unwrap()).unwrap()).unwrap();
    // the newest is the first
    let (then, new) = (d.clone(), std::sync::Arc::new(std::sync::Mutex::new(Value::Null)));
    let put = new.clone();
    MEANWHILE.lock().unwrap().insert(key(&of[4]), Box::new(move || {
        *put.lock().unwrap() = add(&then, &[("new", GREEN)])[0].clone();
        std::thread::sleep(Duration::from_millis(100));
    }));
    let (s, here) = (d.this_sitting().unwrap(), crate::photos::parts(&d).unwrap().of::<photos_by_look::Here>());
    assert_eq!(photos_by_look::turn(&s, &here), Ok(true), "there is more to do");
    assert_eq!(seen(&d), (json!(2), json!(6)));
    let new = new.lock().unwrap().clone();
    assert!(kept(&d, &new) && ids(&search(&d, "green", vec![])) == [new]);
    assert_eq!(photos_by_look::turn(&s, &here), Ok(false));
    assert_eq!(seen(&d), (json!(6), json!(6)));
}

/// The threat: one photo that cannot be read, and the rest is never looked at
#[test]
fn photos_a_picture_that_cannot_be_read_stops_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let of = add(&d, &[("old", RED), ("new", RED)]);
    // the newest is looked at first: its tile is no picture any more
    let id: [u8; 32] = hex::decode(of[1].as_str().unwrap()).unwrap().try_into().unwrap();
    BREAKS.lock().unwrap().insert(id);
    looking(&d);
    all_seen(&d, 2);
    assert_eq!(ids(&search(&d, "red", vec![])), [of[0].clone()]);
}

/// How long a search takes with the real model, over a library of so many photos: by hand, in a release build, with
/// COMMONTY_LOOKS_MODEL (the folder `core/looks/convert.py` wrote) and COMMONTY_LOOKS_MANY (how many photos)
#[test]
#[ignore = "needs the model's files"]
fn how_long_a_search_takes() {
    let folder = PathBuf::from(std::env::var_os("COMMONTY_LOOKS_MODEL").expect("COMMONTY_LOOKS_MODEL"));
    let many: usize = std::env::var("COMMONTY_LOOKS_MANY").ok().and_then(|n| n.parse().ok()).unwrap_or(20_000);
    looks::testing::runs_as(ENGINE);
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let s = Models::new(&d.dir.join("models")).unwrap();
    let f = looks::files();
    for (f, name) in [(&f.pictures, "pictures.gguf"), (&f.words, "words.gguf")] { s.receive(f, &mut std::fs::File::open(folder.join(name)).unwrap(), &mut |_| ()).unwrap(); }
    let tiny = |n: usize| {
        let mut out = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_fn(8, 8, |x, y| image::Rgb([n as u8, (n >> 8) as u8, (x * y) as u8])).write_to(&mut out, image::ImageFormat::Jpeg).unwrap();
        // (the same picture twice would be one photo)
        [out.into_inner(), n.to_le_bytes().to_vec()].concat()
    };
    for from in (0..many).step_by(5_000) {
        d.photos_add((from..many.min(from + 5_000)).map(|n| (format!("IMG_{n}.jpg"), tiny(n), 1_400_000_000 + n as i64 * 15_000)).collect()).unwrap();
    }
    // numbers of no picture, as many as there are photos
    let lib = crate::photos::library_of(&d).unwrap().read();
    let mut at = commonty_looks::index::Index::new("photos/l", f.model());
    let mut seed = 1u64;
    let mut next = || { seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407); (seed >> 33) as f32 / 1e9 - 1.0 };
    let all: Vec<_> = lib.timeline().into_iter().map(|i| commonty_looks::index::Row { id: i.id, state: 0, looks: vec![commonty_looks::vectors::small(&(0..768).map(|_| next()).collect::<Vec<f32>>()).unwrap()] }).collect();
    assert_eq!(all.len(), many);
    for rows in all.chunks(512) { at.write(&Store(&d), rows).unwrap(); }
    photos_by_look::watch(&d);
    until("the index read", || seen(&d).0 == json!(many));
    AS_IN_THE_APP.store(true, std::sync::atomic::Ordering::SeqCst);
    std::thread::sleep(Duration::from_secs(2));
    let began = Instant::now();
    looks::ready(&d);
    until("the words read", || looks::words(&d.this_sitting().unwrap(), "a first line").is_ok_and(|v| v.is_some()));
    eprintln!("{many} photos; what reads the words ready after {:.0} ms", began.elapsed().as_secs_f64() * 1000.0);
    let time = |line: &str| { let t = Instant::now(); let f = search(&d, line, vec![]); (t.elapsed().as_secs_f64() * 1000.0, f.n) };
    let mut new: Vec<f64> = ["dog", "dog on", "dog on a", "dog on a beach", "a red car in the snow", "two children by a lake", "birthday cake", "mountains at night", "ein Hund am Strand", "沙滩上的狗"].iter().map(|l| time(l).0).collect();
    new.sort_by(f64::total_cmp);
    eprintln!("words not asked before: {:.0} ms the middle one, {:.0} ms the longest", new[new.len() / 2], new[new.len() - 1]);
    let s = d.this_sitting().unwrap();
    let mut read: Vec<f64> = ["cat", "cat on", "cat on a sofa", "the sea at night", "eine Katze"].iter().map(|l| { let t = Instant::now(); looks::words(&s, l).unwrap(); t.elapsed().as_secs_f64() * 1000.0 }).collect();
    read.sort_by(f64::total_cmp);
    let t = Instant::now();
    let n = photos_by_look::like(&s, "cat").len();
    eprintln!("of it the words: {:.0} ms; comparing: {:.1} ms ({n} near)", read[2], t.elapsed().as_secs_f64() * 1000.0);
    eprintln!("asked again: {:.0} ms; a name alone, two letters: {:.0} ms", time("dog on a beach").0, time("im").0);
}

/// How long the look takes with the real model on real pictures (COMMONTY_LOOKS_PICTURES, a folder of JPEGs), without its rests:
/// by hand, as above
#[test]
#[ignore = "needs the model's files"]
fn how_long_the_look_takes() {
    let folder = PathBuf::from(std::env::var_os("COMMONTY_LOOKS_MODEL").expect("COMMONTY_LOOKS_MODEL"));
    looks::testing::runs_as(ENGINE);
    let dir = tempfile::tempdir().unwrap();
    let d = device(dir.path());
    let s = Models::new(&d.dir.join("models")).unwrap();
    let f = looks::files();
    for (f, name) in [(&f.pictures, "pictures.gguf"), (&f.words, "words.gguf")] { s.receive(f, &mut std::fs::File::open(folder.join(name)).unwrap(), &mut |_| ()).unwrap(); }
    let mut all: Vec<_> = std::fs::read_dir(std::env::var_os("COMMONTY_LOOKS_PICTURES").expect("COMMONTY_LOOKS_PICTURES")).unwrap().map(|e| e.unwrap().path()).collect();
    all.sort();
    all.truncate(400);
    d.photos_add(all.iter().enumerate().map(|(n, p)| (format!("{n}.jpg"), std::fs::read(p).unwrap(), 1_700_000_000 + n as i64 * 5000)).collect()).unwrap();
    let began = Instant::now();
    photos_by_look::watch(&d);
    while seen(&d).0 != json!(all.len()) { std::thread::sleep(Duration::from_millis(500)); }
    let each = began.elapsed().as_secs_f64() / all.len() as f64;
    eprintln!("{} photos, {:.0} ms each; 20,000 in {:.0} minutes, and {:.0} with the rests", all.len(), each * 1000.0, each * 20_000.0 / 60.0, each * 30_000.0 / 60.0);
    let (s, lib) = (d.this_sitting().unwrap(), crate::photos::library_of(&d).unwrap());
    let eyes = looks::eyes(&s).unwrap().unwrap();
    let (mut tile, mut look) = (0.0, 0.0);
    for i in lib.read().timeline().into_iter().take(100) {
        let t = Instant::now();
        let p = crate::photos::tile(&d, &lib, commonty_photos_core::pack::Size::Grid, &i.id, false).unwrap();
        tile += t.elapsed().as_secs_f64() * 10.0;
        let t = Instant::now();
        eyes.look(&p).ok().unwrap();
        look += t.elapsed().as_secs_f64() * 10.0;
    }
    eprintln!("one after the other: a tile {tile:.1} ms, its look {look:.1} ms");
}

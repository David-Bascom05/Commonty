//! A device off for 200 days comes back, while the person went on elsewhere.
//! Two devices show the same; one goes offline, is changed in every app, and
//! is put away. The other changes the same things later, for 200 days. Back
//! online, nothing the first did unsent is lost, and nothing old takes the
//! place of something newer; both show the same again.
//!
//! Not yet, and so not among what is changed offline: a photo added (Photos
//! refuses it), an issue (Git finds no repository), and a page's title, a
//! table's cell or an issue's title that the other device changes too (the
//! older may win)
//!
//! The days pass for everyone: every process of this test has its clock set
//! on (`clock_gettime` below, and `clock.mjs` for the mail Worker)
use super::*;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicUsize, Ordering};

const DAYS: &str = "COMMONTY_LOST_DAYS";
const CLOCK: &str = "COMMONTY_LOST_CLOCK";

static AHEAD: AtomicI64 = AtomicI64::new(0);
static OFFLINE: AtomicBool = AtomicBool::new(false);

/// The C library's function that one here stands before
fn behind(name: &std::ffi::CStr, kept: &AtomicUsize) -> usize {
    extern "C" {
        fn dlsym(library: *mut std::ffi::c_void, name: *const std::ffi::c_char) -> *mut std::ffi::c_void;
    }
    if kept.load(Ordering::Relaxed) == 0 {
        // -1: RTLD_NEXT
        kept.store(unsafe { dlsym(-1isize as _, name.as_ptr()) } as usize, Ordering::Relaxed);
    }
    kept.load(Ordering::Relaxed)
}

/// The C library's own, for this test program: the date `AHEAD` seconds on
#[no_mangle]
unsafe extern "C" fn clock_gettime(clock: std::ffi::c_int, to: *mut [i64; 2]) -> std::ffi::c_int {
    static REAL: AtomicUsize = AtomicUsize::new(0);
    let real: unsafe extern "C" fn(std::ffi::c_int, *mut [i64; 2]) -> std::ffi::c_int = std::mem::transmute(behind(c"clock_gettime", &REAL));
    let r = real(clock, to);
    // CLOCK_REALTIME alone: what was waited is not longer
    if r == 0 && clock == 0 {
        (*to)[0] += AHEAD.load(Ordering::Relaxed);
    }
    r
}

/// The C library's own, for this test program: no way out while `OFFLINE`
#[no_mangle]
unsafe extern "C" fn connect(socket: std::ffi::c_int, to: *const u16, len: u32) -> std::ffi::c_int {
    extern "C" {
        fn __errno_location() -> *mut std::ffi::c_int;
    }
    // to another program of this machine still (AF_UNIX)
    if OFFLINE.load(Ordering::Relaxed) && *to != 1 {
        *__errno_location() = 101; // ENETUNREACH
        return -1;
    }
    static REAL: AtomicUsize = AtomicUsize::new(0);
    let real: unsafe extern "C" fn(std::ffi::c_int, *const u16, u32) -> std::ffi::c_int = std::mem::transmute(behind(c"connect", &REAL));
    real(socket, to, len)
}

/// A part of this test's, in a process of its own `days` on
fn part(name: &str, at: &Path, days: u32) {
    // read by others meanwhile: whole at every moment
    std::fs::write(at.join("clock.new"), days.to_string()).unwrap();
    std::fs::rename(at.join("clock.new"), at.join("clock")).unwrap();
    // the fleet's process looks every 20 ms
    std::thread::sleep(Duration::from_millis(100));
    play_with(&format!("away-{name}"), at, &[(DAYS, days.to_string())]);
}

/// Each part's own process
pub(super) fn plays(part: &str, at: &Path) {
    if part == "world" {
        return world(at);
    }
    let days: i64 = std::env::var(DAYS).unwrap().parse().unwrap();
    AHEAD.store(days * 86_400, Ordering::SeqCst);
    assert_eq!(commonty_app_device::device::now() / 86_400, days as u64 + began(at), "the clock is not set on");
    OFFLINE.store(part == "laptop-off", Ordering::SeqCst);
    let fleet: Fleet = serde_json::from_slice(&std::fs::read(at.join("fleet.json")).unwrap()).unwrap();
    let d = fleet.device(&at.join(part.split('-').next().unwrap()));
    commonty_app_passwords::passwords::start(&d, Arc::new(Window(d.clone())));
    match part {
        "home-1" => {
            d.sign_in(&SignIn::Hold { invite: fleet.invite.clone(), name: "ann".into() }).unwrap();
            std::fs::write(at.join("recovery-key"), d.test_sign_up(pin()).unwrap().recovery.unwrap()).unwrap();
        }
        "laptop-1" => {
            let key = Zeroizing::new(std::fs::read_to_string(at.join("recovery-key")).unwrap());
            d.sign_in(&SignIn::Recovery { name: "ann".into(), key, pin: pin() }).unwrap();
        }
        _ => d.unlock(Some(PIN)).unwrap_or_else(|e| panic!("{part}: the unlock: {e:?}")),
    }
    goes_on(&d);
    if part == "home-1" {
        known(&d, &fleet);
    }
    match part {
        "home-1" => fill(&d, &fleet, at),
        "laptop-off" => {
            unsent(&d);
            // put away as a lid is closed
            d.lock(Why::Asked);
            return;
        }
        "home-100" => goes_on_working(&d),
        "home-200" => later(&d),
        _ => {}
    }
    sent(&d);
    if matches!(part, "laptop-1" | "laptop-2" | "laptop-back" | "home-end") {
        std::fs::write(at.join(format!("{part}.json")), serde_json::to_vec(&screens(&d)).unwrap()).unwrap();
        sent(&d);
    }
    d.lock(Why::Asked);
}

fn began(at: &Path) -> u64 {
    std::fs::read_to_string(at.join("began")).unwrap().parse().unwrap()
}

// the fleet, its clock set on as the parts' is, until they are over
fn world(at: &Path) {
    let _stands = stands(at, 2);
    std::fs::write(at.join("ready"), "").unwrap();
    while !at.join("over").exists() {
        let days: i64 = std::fs::read_to_string(at.join("clock")).unwrap().parse().unwrap();
        AHEAD.store(days * 86_400, Ordering::SeqCst);
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn named<'a>(list: &'a Value, key: &str, name: &str) -> &'a Value {
    list.as_array().unwrap().iter().find(|e| e[key] == name).unwrap_or_else(|| panic!("no {name}: {list}"))
}

/// What of each app the parts change, by what it is called
struct Things { photos: Vec<String>, trip: String, trains: String, costs: String, door: Value }
fn things(d: &Device) -> Things {
    let mut all = Vec::new();
    for view in ["timeline", "trash"] {
        for m in photos(d, json!({ "do": "summary", "view": view })).as_array().unwrap() {
            all.extend(photos(d, json!({ "do": "month", "view": view, "month": m["month"] })).as_array().unwrap().iter().map(|e| (e["taken"].as_i64().unwrap_or_else(|| panic!("{e}")), id(e))));
        }
    }
    all.sort();
    let open = pages(d, json!({ "do": "open" }));
    let page = |t: &str| id(named(&open["tree"], "title", t));
    let home = projects(d, json!({ "do": "home" }));
    let list = projects(d, json!({ "do": "list", "team": home["teams"][0]["id"] }));
    let door = list["rows"].as_object().unwrap().keys().next().unwrap().clone().into();
    Things { photos: all.into_iter().map(|(_, i)| i).collect(), trip: page("Trip"), trains: page("Trains"), costs: id(named(&open["tree"], "kind", "database")), door }
}

fn password(d: &Device, of: &str) -> Value {
    named(&passwords(d, json!({ "do": "items" }))["items"], "name", of).clone()
}

// every app's part, also when one of them refuses: then all that do are said
fn each(apps: &[&dyn Fn()]) {
    let refused = apps.iter().filter(|f| std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).is_err()).count();
    assert_eq!(refused, 0, "refused, as said above");
}

/// Offline, in every app: some of it to what `later` changes too
fn unsent(d: &Arc<Device>) {
    let t = things(d);
    each(&[
        &|| {
            d.save_file("notes.txt", b"ann's notes, from the laptop").unwrap();
            d.upload_bytes(vec![("laptop.txt".into(), b"written on the laptop".to_vec())], "").unwrap();
            until("not in", || d.things().unwrap().iter().any(|f| f.name == "laptop.txt"));
            files(d, json!({ "do": "delete", "names": ["empty"] }));
        },
        &|| {
            photos(d, json!({ "do": "caption", "id": t.photos[0], "text": "captioned on the laptop" }));
            photos(d, json!({ "do": "caption", "id": t.photos[1], "text": "said on the laptop alone" }));
        },
        &|| {
            pages(d, json!({ "do": "edit", "page": t.trip, "edits": [{ "do": "add_block", "after": "a", "new": "l", "type": "text" }, { "do": "set_text", "block": "l", "text": "Line from the laptop" }] }));
            pages(d, json!({ "do": "db_edit", "page": t.costs, "edits": [{ "do": "add_row", "row": "r2" }, { "do": "set_cell", "row": "r2", "prop": "name", "value": "Ferry" }] }));
            // changed more often than the other device will
            for title in ["Trains?", "Trains!", "Trains, says the laptop"] {
                pages(d, json!({ "do": "edit", "page": t.trains, "edits": [{ "do": "set_title", "title": title }] }));
            }
            for price in [121, 122, 123] {
                pages(d, json!({ "do": "db_edit", "page": t.costs, "edits": [{ "do": "set_cell", "row": "r1", "prop": "c1", "value": price }] }));
            }
            let new = id(&pages(d, json!({ "do": "add_page", "section": "private" })));
            pages(d, json!({ "do": "edit", "page": new, "edits": [{ "do": "set_title", "title": "Begun on the laptop" }] }));
        },
        &|| {
            passwords(d, json!({ "do": "start", "pin": PIN }));
            let mut bank = password(d, "Bank");
            bank["login"]["password"] = "made-up-laptop".into();
            passwords(d, json!({ "do": "save", "item": bank }));
            passwords(d, json!({ "do": "save", "item": { "type": 2, "name": "Laptop's note", "notes": "only here", "secureNote": { "type": 0 } } }));
        },
        &|| {
            projects(d, json!({ "do": "comment", "id": t.door, "text": "Said on the laptop" }));
            let team = projects(d, json!({ "do": "home" }))["teams"][0]["id"].clone();
            projects(d, json!({ "do": "create", "team": team, "title": "Found on the laptop" }));
        },
        &|| {
            let lib = music(d, json!({ "do": "open" }));
            music(d, json!({ "do": "playlistSave", "name": "Laptop's list", "tracks": [lib["songs"][0]["id"]] }));
        },
        &|| {
            let text = DraftText { to: "bob".into(), subject: "Laptop's draft".into(), body: "never sent".into(), files: vec![] };
            d.mail(&Mail::DraftSave { id: "1".repeat(32), text, on: None, now: true }).unwrap();
            let inbox = mail(d, json!({ "do": "list", "filter": {} }));
            mail(d, json!({ "do": "label", "ids": [named(&inbox["entries"], "subject", "Order")["id"]], "label": "Laptop", "on": true }));
        },
    ]);
}

/// The other device a hundred days on: a page grows until it is written whole
fn goes_on_working(d: &Arc<Device>) {
    let t = things(d);
    for n in 0..14 {
        let (block, text) = (format!("g{n}"), hex::encode(noise(45_000 + n)));
        pages(d, json!({ "do": "edit", "page": t.trip, "edits": [{ "do": "add_block", "after": "a", "new": block, "type": "text" }, { "do": "set_text", "block": block, "text": text }] }));
        sent(d);
    }
    for n in 0..14 {
        pages(d, json!({ "do": "edit", "page": t.trip, "edits": [{ "do": "delete_block", "block": format!("g{n}") }] }));
    }
}

/// And two hundred days on, before the laptop is back
fn later(d: &Arc<Device>) {
    let t = things(d);
    each(&[
        &|| {
            d.save_file("notes.txt", b"ann's notes, 200 days later").unwrap();
            d.save_file("empty", b"not empty any more").unwrap();
            d.upload_bytes(vec![("later.txt".into(), b"written later".to_vec())], "").unwrap();
            until("not in", || d.things().unwrap().iter().any(|f| f.name == "later.txt"));
        },
        &|| {
            photos(d, json!({ "do": "caption", "id": t.photos[0], "text": "captioned later" }));
            photos(d, json!({ "do": "favourite", "id": t.photos[2], "on": true }));
            d.photos_add(vec![("later.jpg".into(), jpeg(133), 1_700_200_000)]).unwrap();
        },
        &|| {
            pages(d, json!({ "do": "edit", "page": t.trip, "edits": [{ "do": "add_block", "after": "a", "new": "h", "type": "text" }, { "do": "set_text", "block": "h", "text": "Line from later" }] }));
            pages(d, json!({ "do": "edit", "page": t.trains, "edits": [{ "do": "set_title", "title": "Trains, later" }] }));
            pages(d, json!({ "do": "db_edit", "page": t.costs, "edits": [{ "do": "set_cell", "row": "r1", "prop": "c1", "value": 200 }] }));
        },
        &|| {
            passwords(d, json!({ "do": "start", "pin": PIN }));
            let mut bank = password(d, "Bank");
            bank["login"]["password"] = "made-up-later".into();
            passwords(d, json!({ "do": "save", "item": bank }));
        },
        &|| {
            projects(d, json!({ "do": "set", "id": t.door, "field": "title", "value": "Paint the door, later" }));
            projects(d, json!({ "do": "comment", "id": t.door, "text": "Said later" }));
            let lib = music(d, json!({ "do": "open" }));
            music(d, json!({ "do": "playlistSave", "name": "Evening", "tracks": [lib["songs"][1]["id"]] }));
            git(d, json!({ "do": "newIssue", "repo": "garden", "title": "Seen later", "body": "all along" }));
        },
    ]);
}

/// What the laptop shows once it is back, and what the other device then does
fn back() -> &'static (Value, Value) {
    static BACK: OnceLock<Result<(Value, Value), String>> = OnceLock::new();
    once(&BACK, || {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path().to_path_buf();
        std::fs::write(at.join("clock.mjs"), r#"import { readFileSync } from "node:fs";
const Real = Date, now = Real.now;
const ahead = () => { try { return Number(readFileSync(process.env.COMMONTY_LOST_CLOCK, "utf8")) * 864e5; } catch { return 0; } };
globalThis.Date = class extends Real { constructor(...a) { a.length ? super(...a) : super(now() + ahead()); } static now() { return now() + ahead(); } };
"#).unwrap();
        let today = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() / 86_400;
        std::fs::write(at.join("began"), today.to_string()).unwrap();
        std::fs::write(at.join("clock"), "0").unwrap();
        let world = {
            let at = at.clone();
            std::thread::spawn(move || play_with("away-world", &at, &[("NODE_OPTIONS", format!("--import={}", at.join("clock.mjs").display())), (CLOCK, at.join("clock").display().to_string())]))
        };
        let parts = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            until("no fleet", || at.join("ready").exists() || world.is_finished());
            for (name, days) in [("home-1", 0), ("laptop-1", 0), ("laptop-2", 0), ("laptop-off", 0), ("home-100", 100), ("home-200", 200), ("laptop-back", 200), ("home-end", 200)] {
                part(name, &at, days);
            }
        }));
        std::fs::write(at.join("over"), "").unwrap();
        let world = world.join();
        parts.unwrap_or_else(|e| std::panic::resume_unwind(e));
        world.unwrap_or_else(|e| std::panic::resume_unwind(e));
        (read(&at, "laptop-back.json"), read(&at, "home-end.json"))
    })
}

#[test]
fn both_devices_show_the_same_again() {
    let (laptop, home) = back();
    let (mut laptop, mut home) = (laptop.clone(), home.clone());
    // the page last looked at is each device's own
    [&mut laptop, &mut home].into_iter().for_each(|all| { all["Pages"]["open"].as_object_mut().unwrap().remove("last"); });
    let mut out = Vec::new();
    differs("", &laptop, &home, &mut out);
    assert!(out.is_empty(), "the laptop shows, and the other device:\n{}", out.join("\n"));
}

// each app shows what `kept` says, on both devices
fn shows(app: &str, kept: &[&str]) {
    let (laptop, home) = back();
    for (whose, all) in [("the laptop", laptop), ("the other device", home)] {
        let text = all[app].to_string();
        let gone: Vec<_> = kept.iter().filter(|k| !text.contains(**k)).collect();
        assert!(gone.is_empty(), "{app} on {whose} shows no {gone:?}: {text}");
    }
}

/// What was changed on both: the later change is what it is now, and the older
/// one is beside it (a file, a password) or gave way
#[test]
fn nothing_old_takes_the_place_of_something_newer() {
    let (laptop, home) = back();
    for all in [laptop, home] {
        assert_eq!(all["Files"]["notes.txt"], hash(b"ann's notes, 200 days later"));
        assert_eq!(all["Files"]["empty"], hash(b"not empty any more"));
        let bank = named(&all["Passwords"]["items"]["items"], "name", "Bank");
        assert_eq!(bank["login"]["password"], "made-up-later", "{bank}");
        let beside = all["Passwords"]["items"]["items"].as_array().unwrap().iter().find(|i| i["login"]["password"] == "made-up-laptop").unwrap();
        assert!(beside["name"].as_str().unwrap().starts_with("Bank (conflict"), "{beside}");
        assert!(!all["Photos"].to_string().contains("captioned on the laptop"), "{}", all["Photos"]);
        // gone from Trash for good a hundred days before the laptop was back
        assert!(!all["Photos"].as_object().unwrap().keys().any(|k| k.starts_with("trash ")), "{}", all["Photos"]);
    }
}

#[test]
fn files_keep_both() {
    shows("Files", &["laptop.txt", "later.txt", &hash(b"ann's notes, 200 days later"), &hash(b"ann's notes, from the laptop"), &hash(b"not empty any more")]);
    assert!(back().1["Files"].to_string().contains("notes.txt"));
}
#[test]
fn photos_keep_both() { shows("Photos", &["captioned later", "said on the laptop alone", &hash(&jpeg(133))]) }
#[test]
fn pages_keep_both() { shows("Pages", &["Line from the laptop", "Line from later", "Ferry", "Begun on the laptop"]) }
/// A title and a table's cell hold one value: the one written last, however
/// often the device that was away had changed it before
#[test]
fn a_page_keeps_the_later_title_and_the_later_cell() {
    let (laptop, home) = back();
    for all in [laptop, home] {
        let pages = all["Pages"].as_object().unwrap();
        let titles: Vec<_> = pages["open"]["tree"].as_array().unwrap().iter().map(|n| n["title"].as_str().unwrap()).filter(|t| t.starts_with("Trains")).collect();
        let hotel = pages.values().find_map(|p| p["table"]["rows"].as_array()).unwrap().iter().find(|r| r["id"] == "r1").unwrap()["cells"]["c1"].clone();
        assert_eq!((titles, hotel.as_f64()), (vec!["Trains, later"], Some(200.0)));
    }
}
#[test]
fn passwords_keep_both() { shows("Passwords", &["made-up-later", "made-up-laptop", "only here"]) }
#[test]
fn projects_keep_both() { shows("Projects", &["Said on the laptop", "Said later", "Paint the door, later", "Found on the laptop"]) }
#[test]
fn mail_keeps_both() { shows("Mail", &["Laptop's draft", "never sent", "Laptop"]) }
#[test]
fn music_keeps_both() { shows("Music", &["Laptop's list", "Evening"]) }
#[test]
fn git_keeps_both() { shows("Git", &["Seen later"]) }

//! A person loses every device. On a new one, with the recovery key and
//! nothing else, each app shows what it showed before, by content
//! (docs/design/storage.md, Testing a restore). Three processes, as nothing in one's
//! memory may help the other: the fleet's stand-ins (users service, mail
//! Worker, two boxes), the device that is lost, and the new one. Each app is
//! asked what its screen asks, before the loss and after it.
//!
//! What is shared among several people: `shared`. The new device an Android
//! phone: `phone`.
//!
//! Videos, in Photos and as films in Movies, on Linux alone: ffmpeg makes them.
//!
//! Left out: series and shared films, podcasts, Git's caches and runs, saved
//! Sends, and what was not on the boxes yet when the device was lost (nothing
//! can bring that back). `sent` waits until all is. Music's queue needs its
//! player: `app/music/src/e2e_queue.rs`.
//!
//! Needs what the app's other end-to-end tests need: the `commonty` command,
//! node with workers/mail, git
#[cfg(target_os = "linux")]
mod away;
#[cfg(target_os = "linux")]
mod phone;
mod chats;
mod shared;

use crate::services::prelude::*;
use base64::{engine::general_purpose::STANDARD, Engine as _};
use commonty_accounts::transport::Http;
use commonty_accounts_core::log::Key;
use commonty_accounts_worker::local::{pump_forever, serve};
use commonty_accounts_worker::mailside::MailSide;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::{DraftFile, DraftText, Mail, MailFilter, SignIn};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{commonty, pin, place_id, runtime, ssh_key, PIN};
use commonty_app_keystore::FileStore;
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const PART: &str = "COMMONTY_LOST_PART";
const AT: &str = "COMMONTY_LOST_AT";
const FILMS: bool = cfg!(target_os = "linux");
const ALBUM: &str = "0123456789abcdef0123456789abcdef";

/// Where the fleet is, as a device's built-in settings would say
#[derive(Serialize, Deserialize)]
struct Fleet {
    url: String,
    mail: String,
    owner: Key,
    admin: String,
    hold: Key,
    names: Key,
    /// (place, path, region, home, name)
    boxes: Vec<(u64, String, String, String, String)>,
    invite: String,
}

impl Fleet {
    fn device(&self, dir: &Path) -> Arc<Device> {
        crate::services::register();
        commonty_app_device::signin::stand_in("usersNamesKey", hex::encode(self.names).leak());
        let cfg = Config {
            transport: Arc::new(Http::new(&self.url)),
            owner: Some(self.owner),
            admins: vec![self.admin.clone()],
            boxes: self.boxes.iter().cloned().map(|(place, path, region, home, name)| BoxRec { place, path, region, home, name }).collect(),
            mail_url: Some(self.mail.clone()),
            mail_keys: vec![self.hold],
            names_key: Some(self.names),
            users_url: None,
            storage_url: None,
            storage_key: None,
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        };
        let d = Arc::new(Device::with_parts(dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), cfg, None, None));
        // what is shared comes back once files may go into a space, too
        commonty_app_device::testing::space_writing(&d, true);
        d
    }
}

// ---- the fleet's process ----

struct Node(Child);
impl Drop for Node {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn mail_worker(users: &str, tmp: &Path, names: &SigningKey, users_key: &SigningKey, hold: &SigningKey) -> (Node, String) {
    let dir = std::env::var_os("COMMONTY_MAIL_WORKER").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../workers/mail"));
    let public = |k: &SigningKey| hex::encode(k.verifying_key().to_bytes());
    let mut child = Command::new(std::env::var_os("NODE").unwrap_or_else(|| "node".into()))
        .arg(dir.join("serve.mjs"))
        .envs([
            ("DOMAIN", "commonty.org".to_string()),
            ("NAMES_KEY", public(names)),
            ("USERS_ORIGIN", users.into()),
            ("USERS_KEY", public(users_key)),
            ("WORKER_SEED", hex::encode(hold.to_bytes())),
            ("WORKER_KEY", public(hold)),
            ("NOTICE_FROM", "notices@commonty.org".into()),
            ("LINK_ORIGIN", "https://commonty.org".into()),
            ("CF_ACCOUNT", "acct".into()),
            ("CF_API_TOKEN", "token".into()),
            ("PORT", "0".into()),
            ("NOTICES", tmp.join("notices").display().to_string()),
            ("TEST_EMAIL", "1".into()),
            ("FAKE_CF", "1".into()),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .expect("node runs workers/mail/serve.mjs");
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let node = Node(child);
    let port: u16 = lines.next().and_then(|l| l.ok()?.strip_prefix("listening ")?.parse().ok()).expect("the mail Worker did not start");
    std::thread::spawn(move || lines.for_each(drop));
    (node, format!("http://127.0.0.1:{port}"))
}

// one box, serving who the users service's log names, as os/services runs one
fn serve_box(rt: &tokio::runtime::Runtime, dir: &Path, n: u8, url: &str, owner: Key, names: Key, admin: &str) -> (u64, String, String, String, String) {
    use commonty_storage::boxes::DirStore;
    use commonty_storage_net::remote::{spec, Route};
    use commonty_storage_net::removed::{RootGate, UsersLog, LOG_EVERY};
    let key = SigningKey::from_bytes(&[30 + n; 32]);
    let gate = Arc::new(RootGate::new(Box::new(UsersLog::new(url, owner, vec![admin.into()])), LOG_EVERY));
    let authority = Arc::new(DirStore::create_local(dir).unwrap());
    let socket = dir.with_extension("sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    std::thread::spawn(move || commonty_storage::retention_rpc::serve_listener(listener, vec![Some(Arc::new(commonty_storage::retention_rpc::Disk::new(authority, 0)))]));
    let store = Arc::new(DirStore::remote(dir, &socket, 0));
    let shared = Arc::new(commonty_app_device::testing::box_gate(key.verifying_key().to_bytes(), owner, names, url));
    let server = Arc::new(commonty_storage_net::server::PieceServer::new(store, key.clone(), &[], &[], &[], 1 << 30).with_roots(gate).with_shared(shared));
    let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
    let at = listener.local_addr().unwrap();
    rt.spawn(commonty_storage_net::service::direct_with(listener, server, key.clone(), commonty_storage_net::resource::per_server()));
    let public = key.verifying_key().to_bytes();
    (place_id(&public), spec(&public, &[Route::Direct(format!("http://{at}"))]), format!("r{n}"), format!("h{n}"), format!("box{n}"))
}

/// This test again, as another process with `part` to play
fn play(part: &str, at: &Path) {
    play_with(part, at, &[])
}

fn play_with(part: &str, at: &Path, more: &[(&str, String)]) {
    let out = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "e2e_every_device_lost::a_device", "--nocapture"])
        .env(PART, part)
        .env(AT, at)
        .envs(more.iter().map(|(k, v)| (k, v)))
        .env("HOME", at.join(format!("home-{part}")))
        .output()
        .unwrap();
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "the {part} device: {said}");
}

fn read(at: &Path, name: &str) -> Value {
    serde_json::from_slice(&std::fs::read(at.join(name)).unwrap()).unwrap()
}

/// The fleet's stand-ins while they run
struct Stands {
    rt: tokio::runtime::Runtime,
    _mail: Node,
    fleet: Fleet,
}

fn stands(at: &Path, boxes: u8) -> Stands {
    let (admin, admin_public) = ssh_key(at);
    std::fs::create_dir_all(at.join("fleet")).unwrap();
    std::fs::write(at.join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let key = |n: u8| SigningKey::from_bytes(&[n; 32]);
    let public = |k: &SigningKey| k.verifying_key().to_bytes();
    let (owner, names, users_key, hold) = ([5; 32], key(91), key(92), key(93));
    let mut service = Service::new(owner, vec![admin_public.clone()]);
    service.set_names_key(names.clone());
    service.set_mail(Some(MailSide { names: names.clone(), users: users_key.clone(), link_origin: "https://commonty.org".into() }));
    let (addr, service) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let (node, mail) = mail_worker(&url, at, &names, &users_key, &hold);
    pump_forever(service, mail.clone());
    let rt = runtime();
    let boxes = (0..boxes).map(|n| serve_box(&rt, &at.join(format!("box{n}")), n, &url, owner, public(&names), &admin_public)).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    let out = commonty(at, &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let fleet = Fleet { url, mail, owner, admin: admin_public, hold: public(&hold), names: public(&names), boxes, invite };
    std::fs::write(at.join("fleet.json"), serde_json::to_vec(&fleet).unwrap()).unwrap();
    Stands { rt, _mail: node, fleet }
}

// a device gone, with all it held and its person's home folder
fn loses(at: &Path, device: &str) {
    std::fs::remove_dir_all(at.join(device)).unwrap();
    for e in std::fs::read_dir(at).unwrap().map(|e| e.unwrap()).filter(|e| e.file_name().to_string_lossy().starts_with("home-")) {
        std::fs::remove_dir_all(e.path()).unwrap();
    }
}

/// Devices of several people in this very process, one test at a time: a lock
/// of any takes away the order of Git's records that another set (order::forget)
static HERE: std::sync::Mutex<()> = std::sync::Mutex::new(());
fn here() -> std::sync::MutexGuard<'static, ()> {
    HERE.lock().unwrap_or_else(|e| e.into_inner())
}

/// `play` once for every test that looks at it, also when it fails
fn once<T>(of: &'static OnceLock<Result<T, String>>, play: impl FnOnce() -> T) -> &'static T {
    let said = |e: Box<dyn std::any::Any + Send>| e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string())).unwrap_or_default();
    let got = of.get_or_init(|| std::panic::catch_unwind(std::panic::AssertUnwindSafe(play)).map_err(said));
    got.as_ref().unwrap_or_else(|e| panic!("{e}"))
}

/// What each app showed before every device was lost, and on the new one
fn shown() -> &'static (Value, Value) {
    static SHOWN: OnceLock<Result<(Value, Value), String>> = OnceLock::new();
    once(&SHOWN, || {
        let tmp = tempfile::tempdir().unwrap();
        let at = tmp.path();
        let stands = stands(at, 2);
        play("lost", at);
        loses(at, "lost");
        play("new", at);
        let both = (read(at, "lost.json"), read(at, "new.json"));
        stands.rt.shutdown_background();
        both
    })
}

// ---- a device's process ----

/// Not a test of its own: a device's part, played when `shown` asks for it
#[test]
fn a_device() {
    let (Ok(part), Some(at)) = (std::env::var(PART), std::env::var_os(AT).map(PathBuf::from)) else { return };
    std::fs::create_dir_all(at.join(format!("home-{part}"))).unwrap();
    #[cfg(target_os = "linux")]
    if let Some(part) = part.strip_prefix("away-") {
        return away::plays(part, &at);
    }
    let fleet: Fleet = serde_json::from_slice(&std::fs::read(at.join("fleet.json")).unwrap()).unwrap();
    if let Some(part) = part.strip_prefix("shared-") {
        return shared::plays(part, &fleet, &at);
    }
    let d = fleet.device(&at.join(&part));
    commonty_app_passwords::passwords::start(&d, Arc::new(Window(d.clone())));
    if part == "lost" {
        d.sign_in(&SignIn::Hold { invite: fleet.invite.clone(), name: "ann".into() }).unwrap();
        let recovery = d.test_sign_up(pin()).unwrap().recovery.unwrap();
        std::fs::write(at.join("recovery-key"), recovery).unwrap();
        goes_on(&d);
        known(&d, &fleet);
        fill(&d, &fleet, &at);
        sent(&d);
        // as after a restart: from what is stored, not from what was typed
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        goes_on(&d);
    } else {
        let key = Zeroizing::new(std::fs::read_to_string(at.join("recovery-key")).unwrap());
        d.sign_in(&SignIn::Recovery { name: "ann".into(), key, pin: pin() }).unwrap();
        goes_on(&d);
    }
    let mut all = screens(&d);
    if part == "new" {
        // not yet at its first opening on a device new to it: Photos shows the
        // library from the next unlock on
        d.lock(Why::Asked);
        d.unlock(Some(PIN)).unwrap();
        goes_on(&d);
        all["Photos"] = screens(&d)["Photos"].take();
    }
    std::fs::write(at.join(format!("{part}.json")), serde_json::to_vec(&all).unwrap()).unwrap();
    sent(&d);
    d.lock(Why::Asked);
}

// the window, as Passwords sees it
struct Window(Arc<Device>);
impl commonty_app_passwords::passwords::Shell for Window {
    fn device(&self, f: &mut dyn FnMut(&Device)) {
        f(&self.0)
    }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

// what the window starts behind an unlock
fn goes_on(d: &Arc<Device>) {
    let (up, d) = (d.clone(), d.clone());
    std::thread::spawn(move || up.upload_loop());
    d.after_unlock();
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

// until every box takes a member who just signed up: a box looks for a name it
// does not know in the users log again only 5 seconds after it last did
// (EARLY_FLOOR). The app waits for it by itself; what this test does in a
// box's place does not
fn known(d: &Arc<Device>, fleet: &Fleet) {
    until("not every box has heard of the new member", || {
        d.after_unlock();
        d.with_client(|c| {
            let space = format!("o/{}/", hex::encode(c.owner()));
            Ok(fleet.boxes.iter().all(|b| c.store(b.0).is_some_and(|s| s.list_page(&space, "", 1).is_ok())))
        }) == Ok(true)
    });
}

// until the boxes have everything: only then is a loss one this promises for
fn sent(d: &Device) {
    until("not all is sent", || {
        let _ = d.send_now(Duration::from_secs(1));
        d.saves_waiting().is_empty() && d.sync_whole() == Ok(true) && d.with_client(|c| Ok(c.cached_stored().is_empty() && !c.unsent())) == Ok(true)
    });
}

fn hash(b: &[u8]) -> String {
    format!("{} bytes, {}", b.len(), blake3::hash(b).to_hex())
}

fn id(v: &Value) -> String {
    v["id"].as_str().unwrap_or_else(|| panic!("no id: {v}")).to_string()
}

fn noise(n: usize) -> Vec<u8> {
    let mut x = 7u64;
    (0..n).map(|_| { x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407); (x >> 33) as u8 }).collect()
}

fn jpeg(shade: u8) -> Vec<u8> {
    let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).unwrap();
    out
}

// a second of a tone as a WAV file
fn wav(pitch: f64) -> Vec<u8> {
    let d: Vec<u8> = (0..8000).flat_map(|i| (((i as f64 * pitch).sin() * 8000.0) as i16).to_le_bytes()).collect();
    let mut w = b"RIFF".to_vec();
    w.extend((36 + d.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(8000u32.to_le_bytes());
    w.extend(16000u32.to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend((d.len() as u32).to_le_bytes());
    w.extend(d);
    w
}

fn ask(what: &str, r: Result<Value, String>, a: &Value) -> Value {
    r.unwrap_or_else(|e| panic!("{what}: {a}: {e}"))
}
fn photos(d: &Device, a: Value) -> Value { ask("Photos", d.photos(&a), &a) }
fn movies(d: &Device, a: Value) -> Value { ask("Movies", d.movies(&a), &a) }
fn pages(d: &Device, a: Value) -> Value { ask("Pages", d.pages(&a), &a) }
fn passwords(d: &Device, a: Value) -> Value { ask("Passwords", d.passwords(&a), &a) }
fn projects(d: &Device, a: Value) -> Value { ask("Projects", commonty_app_projects::handle(d, &a), &a) }
fn music(d: &Device, a: Value) -> Value { ask("Music", d.music_library(&a), &a) }
fn git(d: &Device, a: Value) -> Value { ask("Git", d.git(commonty_app_git::git::action(a.clone()).unwrap()), &a) }
fn mail(d: &Device, a: Value) -> Value { ask("Mail", d.mail(&serde_json::from_value::<Mail>(a.clone()).unwrap()), &a) }
fn files(d: &Device, a: Value) -> Value { ask("Files", d.files(&serde_json::from_value(a.clone()).unwrap()), &a) }

// ---- what the person had ----

fn fill(d: &Arc<Device>, fleet: &Fleet, at: &Path) {
    // Files: a text, one in folders, a large one, an empty one, one in Trash
    let several = vec![("notes.txt", b"ann's notes".to_vec()), ("films/one/film.mkv", noise(9 << 20)), ("empty", vec![]), ("old letter.txt", b"in Trash".to_vec())];
    for (name, bytes) in several {
        let (to, name) = name.rsplit_once('/').map_or(("".into(), name), |(f, n)| (format!("{f}/"), n));
        d.upload_picked(vec![commonty_app_device::testing::gave(name, &bytes)], &to, None).unwrap();
    }
    until("not every file is in", || d.things().unwrap().len() == 4);
    files(d, json!({ "do": "delete", "names": ["old letter.txt"] }));

    // Photos: a caption, a favourite, an album, edits, one hidden, one in Trash
    let added = d.photos_add((0..5).map(|n| (format!("{n}.jpg"), jpeg(40 * n + 20), 1_700_000_000 + n as i64 * 100)).collect()).unwrap();
    let p: Vec<String> = (0..5).map(|n| id(&added[n])).collect();
    photos(d, json!({ "do": "caption", "id": p[0], "text": "by the sea" }));
    photos(d, json!({ "do": "favourite", "id": p[1], "on": true }));
    photos(d, json!({ "do": "albumNew", "album": ALBUM, "name": "Summer" }));
    photos(d, json!({ "do": "albumAdd", "album": ALBUM, "ids": [p[0], p[1]] }));
    photos(d, json!({ "do": "edit", "id": p[2], "recipe": { "turns": 1, "markup": [{ "kind": "rect", "rect": { "x": 0.1, "y": 0.1, "w": 0.5, "h": 0.5 }, "color": "#ff0000", "width": 0.01 }] } }));
    photos(d, json!({ "do": "hide", "id": p[3], "on": true }));
    photos(d, json!({ "do": "trash", "id": p[4], "on": true }));
    photos(d, json!({ "do": "trashDays", "days": 90 }));
    photos(d, json!({ "do": "colourSave", "color": "#1D5C42FF", "name": "Sea" }));
    if FILMS {
        fill_films(d, at);
    }

    // Pages: a page in a page, a file and a comment in it, a table, one deleted
    let page = |a: Value| id(&pages(d, a));
    let trip = page(json!({ "do": "add_page", "section": "private" }));
    pages(d, json!({ "do": "edit", "page": trip, "edits": [
        { "do": "set_title", "title": "Trip" }, { "do": "add_block", "after": null, "new": "a", "type": "todo" }, { "do": "set_text", "block": "a", "text": "Pack the tent" },
        { "do": "add_block", "after": "a", "new": "f", "type": "file" }] }));
    let bytes = noise(3_000_000);
    let plan = d.page_file_add(&trip, "plan.pdf", &mut bytes.as_slice()).unwrap();
    pages(d, json!({ "do": "edit", "page": trip, "edits": [{ "do": "set_prop", "block": "f", "key": "name", "value": plan["name"] }] }));
    pages(d, json!({ "do": "comment_add", "page": trip, "text": "In June?" }));
    let inner = page(json!({ "do": "add_page", "section": "private", "parent": trip }));
    pages(d, json!({ "do": "edit", "page": inner, "edits": [{ "do": "set_title", "title": "Trains" }] }));
    let costs = page(json!({ "do": "add_page", "section": "private", "kind": "database" }));
    pages(d, json!({ "do": "db_edit", "page": costs, "edits": [{ "do": "add_column", "column": "c1", "def": { "name": "Price", "type": "number" } }, { "do": "add_row", "row": "r1" },
        { "do": "set_cell", "row": "r1", "prop": "name", "value": "Hotel" }, { "do": "set_cell", "row": "r1", "prop": "c1", "value": 120 }] }));
    let gone = page(json!({ "do": "add_page", "section": "private" }));
    pages(d, json!({ "do": "edit", "page": gone, "edits": [{ "do": "set_title", "title": "Deleted" }] }));
    pages(d, json!({ "do": "delete_page", "page": gone }));

    // Passwords: a login with a file, changed once, a note, a folder, one in Trash
    passwords(d, json!({ "do": "start", "pin": PIN }));
    passwords(d, json!({ "do": "folder", "name": "Home" }));
    let save = |item: Value| passwords(d, json!({ "do": "save", "item": item }));
    let mut bank = save(json!({ "type": 1, "name": "Bank", "login": { "username": "ann", "password": "made-up-1", "uris": [{ "uri": "https://bank.example" }] } }));
    let bank_id = id(&bank);
    bank["login"]["password"] = "made-up-2".into();
    save(bank);
    passwords(d, json!({ "do": "attachmentAdd", "id": bank_id, "name": "codes.txt", "data": STANDARD.encode("made-up codes") }));
    save(json!({ "type": 2, "name": "Safe", "notes": "under the stairs", "secureNote": { "type": 0 } }));
    let shop = id(&save(json!({ "type": 1, "name": "Shop", "login": { "username": "ann", "password": "made-up-3" } })));
    passwords(d, json!({ "do": "trash", "id": shop }));

    // Projects: an issue with a label, a comment and a picture, in a project
    let team = id(&projects(d, json!({ "do": "newTeam", "name": "House", "prefix": "HM" })));
    let move_in = id(&projects(d, json!({ "do": "newProject", "team": team, "name": "Move in" })));
    let door = id(&projects(d, json!({ "do": "create", "team": team, "title": "Paint the door" })));
    let label = projects(d, json!({ "do": "team", "team": team }))["labels"][0]["id"].clone();
    projects(d, json!({ "do": "label", "id": door, "label": label, "on": true }));
    projects(d, json!({ "do": "set", "id": door, "field": "project", "value": move_in }));
    let picture = projects(d, json!({ "do": "picture", "team": team, "base64": STANDARD.encode(jpeg(9)) }))["url"].as_str().unwrap().to_string();
    projects(d, json!({ "do": "comment", "id": door, "text": format!("This green ![door]({picture})") }));

    // Git: pushed by stock git, with an issue, a comment, a star
    git(d, json!({ "do": "create", "repo": "garden", "description": "Where and when to plant.", "public": false }));
    push(d, at);
    let issue = git(d, json!({ "do": "newIssue", "repo": "garden", "title": "Slugs", "body": "On the beans" }))["number"].clone();
    git(d, json!({ "do": "comment", "repo": "garden", "number": issue, "text": "Copper tape" }));
    git(d, json!({ "do": "star", "repo": "garden", "on": true }));
    fill_released(d, at);

    // Music: songs, a playlist, one in Trash
    let songs = at.join("songs");
    std::fs::create_dir_all(&songs).unwrap();
    for (n, name) in ["First song", "Second song", "Third song"].iter().enumerate() {
        std::fs::write(songs.join(format!("{name}.wav")), wav(0.1 + n as f64 / 10.0)).unwrap();
    }
    d.music_import_picked(vec![songs], &Value::Null).unwrap();
    until("the songs are not in", || d.music_import_state()["running"] == false);
    assert_eq!(d.music_import_state()["added"], 3, "{}", d.music_import_state());
    let lib = music(d, json!({ "do": "open" }));
    let song = |n: usize| lib["songs"][n]["id"].clone();
    music(d, json!({ "do": "playlistSave", "name": "Evening", "tracks": [song(1), song(0)] }));
    music(d, json!({ "do": "remove", "track": song(2) }));

    fill_mail(d, fleet);
}

// a silent video, `long` seconds of `picture`
fn film(to: &Path, picture: &str, long: u32) {
    let made = Command::new(std::env::var_os("FFMPEG").unwrap_or_else(|| "ffmpeg".into()))
        .args(["-hide_banner", "-loglevel", "error", "-f", "lavfi", "-i", &format!("{picture}=duration={long}:size=320x240:rate=25"),
            "-an", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-movflags", "+faststart", "-metadata", "creation_time=2019-06-08T13:20:00Z"]).arg(to).status()
        .expect("ffmpeg, for the test's videos (FFMPEG or on PATH)");
    assert!(made.success());
}

// a video among the photos, with a caption, and two films in Movies, one
// stopped part way
fn fill_films(d: &Arc<Device>, at: &Path) {
    let clip = at.join("clip.mp4");
    film(&clip, "testsrc", 2);
    let clip = id(&d.photos_add(vec![("clip.mp4".into(), std::fs::read(clip).unwrap(), 1_727_200_800)]).unwrap()[0]);
    photos(d, json!({ "do": "caption", "id": clip, "text": "the first steps" }));
    // its picture made, where this computer can make one, before anything is compared
    until("the unlock's mending never ended", || !commonty_app_photos::photos_mend::mending_now(&d.dir));
    d.photos_mend();

    movies(d, json!({ "do": "open" }));
    let films: Vec<PathBuf> = [("Quiet Test (2024).mp4", "testsrc", 60), ("Loud Test (2023).mp4", "testsrc2", 3)].map(|(name, picture, long)| {
        film(&at.join(name), picture, long);
        at.join(name)
    }).into();
    d.movies_import_picked(films, false).unwrap();
    d.movies_import_run(&json!({ "titles": [{ "at": 0 }, { "at": 1 }] })).unwrap();
    let home = movies(d, json!({ "do": "open" }));
    let quiet = home["films"].as_array().unwrap().iter().map(|t| t.as_str().unwrap()).find(|t| home["titles"][t]["name"] == "Quiet Test").unwrap_or_else(|| panic!("{home}"));
    movies(d, json!({ "do": "place", "video": home["film"][quiet]["id"], "at": 12, "of": 60, "store": true }));
}

// Mail: from outside with a file, one archived, one labelled, one sent, a draft with a file
fn fill_mail(d: &Arc<Device>, fleet: &Fleet) {
    let arrives = |subject: &str| {
        let raw = format!("From: Shop <shop@example.net>\r\nTo: ann@commonty.org\r\nSubject: {subject}\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: text/plain\r\n\r\nabout {subject}\r\n--b\r\nContent-Type: application/pdf; name=bill.pdf\r\nContent-Disposition: attachment; filename=bill.pdf\r\nContent-Transfer-Encoding: base64\r\n\r\n{}\r\n--b--\r\n", STANDARD.encode(subject));
        // once the mail service has heard of the name
        until("the mail service takes no mail for ann", || {
            let agent: ureq::Agent = ureq::Agent::config_builder().http_status_as_error(false).build().into();
            let r = agent.post(&format!("{}/test/email", fleet.mail)).header("x-from", "shop@example.net").header("x-to", "ann@commonty.org").send(raw.as_bytes()).unwrap();
            r.status().as_u16() == 200
        });
    };
    let subjects = ["Order", "Receipt", "Offer"];
    subjects.iter().for_each(|s| arrives(s));
    take_in(d);
    let list = mail(d, json!({ "do": "list", "filter": {} }));
    let of = |s: &str| id(list["entries"].as_array().unwrap().iter().find(|e| e["subject"] == s).unwrap_or_else(|| panic!("{s}: {list}")));
    mail(d, json!({ "do": "markAll", "ids": [of("Receipt")], "read": true, "archived": true }));
    mail(d, json!({ "do": "label", "ids": [of("Order")], "label": "Bills", "on": true }));
    mail(d, json!({ "do": "mark", "id": of("Offer"), "spam": true }));
    mail(d, json!({ "do": "send", "to": "ann", "subject": "To myself", "body": "buy paint" }));
    let file: Vec<DraftFile> = serde_json::from_value(d.attach_files(&[], vec![("list.txt".into(), b"paint, brushes".to_vec())]).unwrap()).unwrap();
    let text = DraftText { to: "bob".into(), subject: "Half written".into(), body: "I was thinking".into(), files: file, ..Default::default() };
    d.mail(&Mail::DraftSave { id: "0123456789abcdef0123456789abcdef".into(), text, on: None }).unwrap();
}

// what a box does: the mail service's hold for this account, into its space
fn take_in(d: &Device) {
    struct Signs(Arc<dyn commonty_storage::keys::DeviceKey>);
    impl commonty_storage::keys::KeySigner for Signs {
        fn public(&self) -> Key { self.0.public() }
        fn sign(&self, m: &[u8]) -> [u8; 64] { self.0.sign(m) }
    }
    let (owner, key, store) = d.with_client(|c| Ok((c.owner(), c.device_key(), c.store(c.cat.boxes[0].place).cloned().unwrap()))).unwrap();
    let hold = commonty_mail_box::HttpHold::new(d.cfg.mail_url.as_deref().unwrap(), Box::new(Signs(key)));
    let (account, owner) = (hex::encode(d.account_key().unwrap()), hex::encode(owner));
    // round after round, as a box does
    let (space, stored) = (Space(store, format!("o/{owner}/")), std::cell::Cell::new(0));
    until("not all three mails came to the box", || {
        stored.set(stored.get() + commonty_mail_box::round(&hold, &account, &owner, &space, None).unwrap().stored);
        stored.get() >= 3
    });
    assert_eq!(stored.get(), 3);
    mail(d, json!({ "do": "takeIn" }));
}

// a box's disk as the round there has it, over what this account reaches of it
struct Space(Arc<dyn commonty_storage::boxes::PieceStore>, String);
impl Space {
    fn inner<'a>(&self, n: &'a str) -> &'a str { n.strip_prefix(&self.1).unwrap_or(n) }
}
impl commonty_storage::boxes::PieceStore for Space {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(self.inner(n), b) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(self.inner(n)) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(self.inner(n), o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(self.inner(n)) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(self.inner(n)) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { Ok(self.0.list(self.inner(p))?.into_iter().map(|n| format!("{}{n}", self.1)).collect()) }
    fn free(&self) -> std::io::Result<u64> { Ok(1 << 30) }
    fn list_page(&self, p: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> { commonty_storage::boxes::page_of(self.list(p)?, after, limit) }
    fn space(&self) -> std::io::Result<(u64, u64)> { Ok((1 << 30, 0)) }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { Ok(vec![]) }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

// stock git, through the address the app gives a program with a key
fn push(d: &Arc<Device>, at: &Path) {
    let key = serde_json::from_value(json!({ "do": "key", "name": "laptop", "repos": { "names": ["garden"], "write": true } })).unwrap();
    let view = commonty_app_git::keys::act(d, 0, 0, key).unwrap();
    let address = view["made"]["git"].as_str().unwrap().strip_prefix("http://").unwrap();
    let url = format!("http://{}:{}@{address}garden.git", view["made"]["key"]["id"].as_str().unwrap(), view["made"]["key"]["secret"].as_str().unwrap());
    let work = at.join("work");
    std::fs::create_dir_all(work.join("src")).unwrap();
    std::fs::write(work.join("README.md"), "# Garden\n").unwrap();
    std::fs::write(work.join("src/plan.txt"), "beans, then peas\n").unwrap();
    let who = ["GIT_AUTHOR_NAME", "GIT_AUTHOR_EMAIL", "GIT_COMMITTER_NAME", "GIT_COMMITTER_EMAIL"].map(|k| (k, "ann@example.invalid"));
    for args in [&["init", "-q", "-b", "main"][..], &["add", "-A"], &["commit", "-qm", "First planting"], &["tag", "v1"], &["push", "-q", &url, "main", "v1"]] {
        let o = Command::new("git").args(args).current_dir(&work).env("HOME", &work).env("GIT_CONFIG_NOSYSTEM", "1").env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0").env("no_proxy", "127.0.0.1").envs(who).output().unwrap();
        assert!(o.status.success(), "git {}: {}", args[0], String::from_utf8_lossy(&o.stderr));
    }
}

// what a program of the person's asks of the app for their own repositories,
// as the agent's socket hands it on
fn program(d: &Device, req: commonty_agent::proto::Request, input: Option<&Path>) -> (Value, Vec<u8>) {
    use commonty_agent::server::Reply;
    let what = format!("{req:?}").chars().take(200).collect::<String>();
    let local = commonty_app_git::git::local(d, &d.dir.join("git"), "ann");
    d.order_ready();
    let with = |f: &mut dyn FnMut(&mut dyn commonty_git::storage::Storage)| d.git_held(true, |c| { f(c); Ok(()) });
    match commonty_git::serve::handle(&with, &local, req, input, &mut |_| Ok(true)) {
        Ok(Reply::Json(v)) => (v, Vec::new()),
        Ok(Reply::Then(v, bytes)) => {
            let mut all = Vec::new();
            bytes.into_iter().for_each(|mut b| { std::io::Read::read_to_end(&mut b, &mut all).unwrap(); });
            (v, all)
        }
        Ok(Reply::Pipe(..)) => panic!("Git: {what}: a pipe"),
        Err(e) => panic!("Git: {what}: {e}"),
    }
}

// a large file, a release with a file of its own, and a package
fn fill_released(d: &Device, at: &Path) {
    use commonty_agent::proto::{ReleaseAsset, Request};
    let up = |name: &str, bytes: &[u8]| {
        use sha2::Digest as _;
        let (file, oid) = (at.join(name), hex::encode(sha2::Sha256::digest(bytes)));
        std::fs::write(&file, bytes).unwrap();
        program(d, Request::GitLfsUpload { repo: "garden".into(), oid: oid.clone(), size: bytes.len() as u64, draft: false }, Some(&file));
        ReleaseAsset { name: name.into(), oid, size: bytes.len() as u64 }
    };
    up("aerial.tif", &noise(5_000_000));
    let map = up("map.pdf", &noise(700_000));
    program(d, Request::GitReleasePublish { repo: "garden".into(), tag: "v1".into(), name: "The first spring".into(), notes: "Beans are in".into(), draft: false, prerelease: false, assets: vec![map] }, None);
    let package = at.join("npm/package");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(package.join("package.json"), json!({ "name": "garden-plan", "version": "1.2.0", "description": "When to plant" }).to_string()).unwrap();
    let tgz = at.join("garden-plan-1.2.0.tgz");
    assert!(Command::new("tar").arg("-czf").arg(&tgz).arg("-C").arg(at.join("npm")).arg("package").status().unwrap().success());
    let size = std::fs::metadata(&tgz).unwrap().len();
    program(d, Request::GitPackagePublish { repo: "garden".into(), kind: "npm".into(), file: "garden-plan-1.2.0.tgz".into(), size, name: None, tag: None }, Some(&tgz));
}

// ---- what each app shows ----

type Shows = fn(&Arc<Device>) -> Map<String, Value>;

/// Every app's screens, by app and by what was asked. What an opening alone
/// has (its token, how often a copy moved on) is left out
fn screens(d: &Arc<Device>) -> Value {
    let mut all = Map::new();
    let apps: [(&str, Shows); 9] = [
        ("Files", of_files), ("Photos", of_photos), ("Pages", of_pages), ("Passwords", of_passwords),
        ("Mail", of_mail), ("Projects", of_projects), ("Git", of_git), ("Music", of_music), ("Movies", of_movies),
    ];
    for (app, of) in apps {
        // one that cannot be shown at all holds back none of the others
        let got = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| of(d)));
        let got = got.unwrap_or_else(|e| {
            let why = e.downcast_ref::<String>().cloned().or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()));
            [("not shown".to_string(), json!(why))].into_iter().collect()
        });
        all.insert(app.into(), got.into_iter().map(|(what, v)| (what, lasting(v))).collect::<Map<_, _>>().into());
    }
    all.into()
}

// what an answer says of the sitting it was asked in, new at every unlock: the
// token in the addresses of pictures and films. Of any app's answer
const OF_THE_SITTING: &[&str] = &["token"];

fn lasting(mut v: Value) -> Value {
    if let Some(m) = v.as_object_mut() {
        m.retain(|k, _| !OF_THE_SITTING.contains(&k.as_str()));
    }
    v
}

fn without(mut v: Value, keys: &[&str]) -> Value {
    keys.iter().for_each(|k| { v.as_object_mut().unwrap().remove(*k); });
    v
}

fn of_files(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    out.insert("list".into(), files(d, json!({ "do": "list" })));
    out.insert("trash".into(), files(d, json!({ "do": "trash" })));
    for t in d.things().unwrap() {
        out.insert(t.name.clone(), hash(&d.get_file(&t.name).unwrap()).into());
    }
    out
}

fn of_photos(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    d.photos_open_hidden(&pin()).unwrap();
    for view in ["timeline", "favourites", "hidden", "trash"] {
        let months = photos(d, json!({ "do": "summary", "view": view }));
        for m in months.as_array().unwrap() {
            let these = photos(d, json!({ "do": "month", "view": view, "month": m["month"] }));
            for e in these.as_array().unwrap() {
                let i = e["id"].clone();
                let token = photos(d, json!({ "do": "session" }))["token"].as_str().unwrap().to_string();
                // a video with no picture of its own is drawn as what it is
                let picture = if e["tile"] == false { Vec::new() } else { d.photo_bytes(&format!("/{token}/g2/{}", i.as_str().unwrap())).unwrap().0 };
                if e["media"] == 1 {
                    let path = format!("/{token}/m/{}", i.as_str().unwrap());
                    out.insert(format!("{view} {i} played"), played(|from| d.video_bytes(&path, from, 1 << 20)).into());
                }
                let original = d.photos_original(&json!({ "id": i })).unwrap();
                out.insert(format!("{view} {i}"), json!({ "in the grid": e, "picture": hash(&picture), "original": [original.0, hash(&original.1)],
                    "details": photos(d, json!({ "do": "details", "id": i })), "edits": photos(d, json!({ "do": "edits", "id": i })) }));
            }
        }
        out.insert(view.into(), months);
    }
    for what in ["albums", "places", "trashKept", "colours"] {
        out.insert(what.into(), photos(d, json!({ "do": what })));
    }
    out
}

// a video as the player asks for it, from its start to its end
fn played(read: impl Fn(u64) -> Result<commonty_app_device::played::Played, String>) -> String {
    let mut all = Vec::new();
    loop {
        let more = read(all.len() as u64).unwrap();
        assert_eq!(more.start, all.len() as u64);
        all.extend_from_slice(&more.bytes);
        if all.len() as u64 >= more.total {
            return hash(&all);
        }
        assert!(!more.bytes.is_empty(), "it stops at {} of {}", all.len(), more.total);
    }
}

fn of_movies(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    // as its page does when it is shown
    movies(d, json!({ "do": "refresh" }));
    let home = movies(d, json!({ "do": "open" }));
    let token = home["token"].as_str().unwrap().to_string();
    for (title, video) in home["film"].as_object().into_iter().flatten() {
        let path = format!("/{token}/mv/{}", video["id"].as_str().unwrap());
        out.insert(format!("played {title}"), played(|from| d.movie_bytes(&path, from, 1 << 20)).into());
    }
    out.insert("home".into(), home);
    out
}

fn of_pages(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    let open = pages(d, json!({ "do": "open" }));
    for n in open["tree"].as_array().unwrap() {
        let page = n["id"].as_str().unwrap();
        let mut one = json!({ "comments": pages(d, json!({ "do": "comment_list", "page": page })) });
        // not yet: a person's own comment from another device of theirs is
        // shown with that device's number, not as "You"
        for t in one["comments"]["threads"].as_array_mut().unwrap() {
            t["replies"].as_array_mut().unwrap().iter_mut().for_each(|r| { r.as_object_mut().unwrap().remove("mine"); });
        }
        if n["kind"] == "database" {
            one["table"] = pages(d, json!({ "do": "db_read", "page": page }));
        } else {
            one["page"] = pages(d, json!({ "do": "read", "page": page }));
            for name in one["page"]["blocks"].as_array().unwrap().iter().filter_map(|b| b["props"]["name"].as_str().or(b["name"].as_str())).map(String::from).collect::<Vec<_>>() {
                one[&name] = hash(&d.page_file(&name).unwrap()).into();
            }
        }
        out.insert(format!("{} {page}", n["title"].as_str().unwrap()), one);
    }
    out.insert("deleted".into(), pages(d, json!({ "do": "deleted", "section": "private" })));
    out.insert("open".into(), open);
    out
}

fn of_passwords(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    passwords(d, json!({ "do": "start", "pin": PIN }));
    let all = without(passwords(d, json!({ "do": "items" })), &["revision"]);
    for i in all["items"].as_array().unwrap() {
        for a in i["attachments"].as_array().into_iter().flatten() {
            out.insert(format!("{} {}", i["name"], a["id"]), passwords(d, json!({ "do": "attachmentGet", "id": i["id"], "attachment": a["id"] })));
        }
    }
    out.insert("items".into(), all);
    out
}

fn of_mail(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    mail(d, json!({ "do": "takeIn" }));
    let none = MailFilter::default;
    let views = [("inbox", none()), ("sent", MailFilter { sent: true, ..none() }), ("archived", MailFilter { archived: true, ..none() }), ("spam", MailFilter { spam: true, ..none() }), ("Bills", MailFilter { label: Some("Bills".into()), ..none() })];
    for (view, filter) in views {
        let list = d.mail(&Mail::List { filter }).unwrap();
        for e in list["entries"].as_array().unwrap() {
            let m = mail(d, json!({ "do": "open", "id": e["id"], "quietly": true }));
            let n = m["attachments"].as_array().map_or(0, Vec::len);
            let with: Vec<Value> = (0..n).map(|i| d.attachment(e["id"].as_str().unwrap(), i).map(|(name, b)| json!([name, hash(&b)])).unwrap()).collect();
            out.insert(format!("{view} {}", e["subject"]), json!({ "message": lasting(m), "files": with }));
        }
        out.insert(view.into(), list);
    }
    let drafts = mail(d, json!({ "do": "drafts" }));
    for f in drafts.as_array().unwrap() {
        let files = d.mail(&Mail::DraftOpen { id: id(f) }).unwrap();
        out.insert(format!("draft {}", id(f)), files);
    }
    out.insert("drafts".into(), drafts);
    // the file of a draft, by its bytes
    let kept: Vec<_> = d.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with("mail/drafts-files/")).map(|l| l.name).collect::<Vec<_>>())).unwrap();
    out.insert("drafts' files".into(), kept.iter().map(|n| json!([n, hash(&d.get_file(n).unwrap())])).collect());
    out
}

fn of_projects(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    let home = projects(d, json!({ "do": "home" }));
    for t in home["teams"].as_array().unwrap() {
        let team = without(projects(d, json!({ "do": "team", "team": t["id"] })), &["version"]);
        let list = projects(d, json!({ "do": "list", "team": t["id"] }));
        for i in list["rows"].as_object().unwrap().keys() {
            let mut one = projects(d, json!({ "do": "issue", "id": i }));
            one["team"].as_object_mut().unwrap().remove("version");
            for c in one["comments"].as_array().unwrap() {
                if let Some((_, rest)) = c["text"].as_str().unwrap().split_once("](") {
                    let name = rest.split_once(')').unwrap().0;
                    let picture = projects(d, json!({ "do": "pictureShow", "name": name }));
                    out.insert(name.into(), hash(picture["base64"].as_str().unwrap().as_bytes()).into());
                }
            }
            out.insert(format!("issue {i}"), one);
        }
        for p in team["projects"].as_array().into_iter().flatten() {
            out.insert(format!("project {}", id(p)), projects(d, json!({ "do": "project", "id": p["id"] })));
        }
        out.insert(format!("team {}", id(t)), team);
        out.insert(format!("list {}", id(t)), list["rows"].clone());
    }
    out.insert("home".into(), home);
    out.insert("inbox".into(), projects(d, json!({ "do": "inbox" })));
    out
}

fn of_git(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    // its copy made, then the list's fresh look, as the window goes on asking
    git(d, json!({ "do": "refresh", "repo": "garden" }));
    git(d, json!({ "do": "refresh" }));
    // counted behind the page's first answer
    until("still counting", || git(d, json!({ "do": "about", "repo": "garden" }))["counting"] != true);
    for (what, a) in [
        ("repositories", json!({ "do": "repos" })), ("repository", json!({ "do": "repo", "repo": "garden" })), ("tree", json!({ "do": "tree", "repo": "garden" })),
        ("readme", json!({ "do": "readme", "repo": "garden" })), ("file", json!({ "do": "blob", "repo": "garden", "path": "src/plan.txt" })), ("commits", json!({ "do": "commits", "repo": "garden" })),
        ("issues", json!({ "do": "issues", "repo": "garden" })), ("issue", json!({ "do": "issue", "repo": "garden", "number": 1 })), ("stars", json!({ "do": "stars" })),
    ] {
        out.insert(what.into(), git(d, a));
    }
    // their files, as the page and programs fetch them
    use commonty_agent::proto::Request;
    let repo = || "garden".to_string();
    let releases = git(d, json!({ "do": "releases", "repo": "garden" }));
    for r in releases.as_array().unwrap() {
        for a in r["assets"].as_array().unwrap() {
            let name = a["name"].as_str().unwrap().to_string();
            let got = program(d, Request::GitReleaseDownload { repo: repo(), tag: r["tag"].as_str().unwrap().into(), name: name.clone() }, None).1;
            out.insert(format!("release's {name}"), hash(&got).into());
        }
    }
    let packages = git(d, json!({ "do": "packages", "repo": "garden" }));
    for p in packages.as_array().unwrap() {
        for f in p["files"].as_array().unwrap() {
            let [kind, name, version, file] = [&p["kind"], &p["name"], &p["version"], &f["name"]].map(|v| v.as_str().unwrap().to_string());
            let got = program(d, Request::GitPackageDownload { repo: repo(), kind, name, version, file: file.clone() }, None).1;
            out.insert(format!("package's {file}"), hash(&got).into());
        }
    }
    out.insert("releases".into(), releases);
    out.insert("packages".into(), packages);
    let large = noise(5_000_000);
    let oid = hex::encode(<sha2::Sha256 as sha2::Digest>::digest(&large));
    out.insert("large file".into(), hash(&program(d, Request::GitLfsDownload { repo: repo(), oid, size: large.len() as u64 }, None).1).into());
    out
}

fn of_music(d: &Arc<Device>) -> Map<String, Value> {
    let mut out = Map::new();
    music(d, json!({ "do": "refresh" }));
    let lib = music(d, json!({ "do": "open" }));
    let token = lib["token"].as_str().unwrap().to_string();
    for s in lib["songs"].as_array().unwrap() {
        if let Some(art) = s["art"].as_str() {
            out.insert(format!("cover {art}"), hash(&d.music_art(&format!("/{token}/mu/{art}")).unwrap()).into());
        }
    }
    out.insert("library".into(), lib);
    out.insert("trash".into(), music(d, json!({ "do": "trash" })));
    // the songs themselves, as the player reads them
    let of: Vec<_> = d.with_client(|c| Ok(c.list().into_iter().filter(|l| l.name.starts_with("music/")).map(|l| (l.name, l.size)).collect::<Vec<_>>())).unwrap();
    for (name, _) in of.into_iter().filter(|(_, size)| *size > 10_000) {
        out.insert(name.clone(), hash(&d.get_file(&name).unwrap()).into());
    }
    out
}

// ---- the promise ----

// where two answers differ, each place on a line of its own
fn differs(at: &str, was: &Value, is: &Value, out: &mut Vec<String>) {
    match (was, is) {
        (Value::Object(a), Value::Object(b)) => {
            let keys: std::collections::BTreeSet<_> = a.keys().chain(b.keys()).collect();
            keys.into_iter().for_each(|k| differs(&format!("{at} / {k}"), a.get(k).unwrap_or(&Value::Null), b.get(k).unwrap_or(&Value::Null), out));
        }
        (Value::Array(a), Value::Array(b)) if a.len() == b.len() => a.iter().zip(b).enumerate().for_each(|(n, (a, b))| differs(&format!("{at} / {n}"), a, b, out)),
        _ if was == is => {}
        _ => out.push(format!("{at}\n    was {was}\n    is  {is}")),
    }
}

fn comes_back(app: &str, holds: &[&str]) {
    let (was, is) = shown();
    let (was, is) = (&was[app], &is[app]);
    // never two empty screens alike
    let text = was.to_string();
    holds.iter().for_each(|h| assert!(text.contains(h), "{app} did not show {h:?} before the loss: {text}"));
    let mut out = Vec::new();
    differs(app, was, is, &mut out);
    assert!(out.is_empty(), "{app} is not what it was:\n{}", out.join("\n"));
}

#[test]
fn files_come_back() { comes_back("Files", &["notes.txt", "films/one/film.mkv", "old letter.txt", "9437184 bytes"]) }
#[test]
fn photos_come_back() { comes_back("Photos", &["by the sea", "Summer", "markup", "#1D5C42FF", "hidden ", "trash "]) }
#[test]
#[cfg(target_os = "linux")]
fn videos_come_back() {
    comes_back("Photos", &["the first steps", " played", "201906"]);
    comes_back("Movies", &["Quiet Test", "Loud Test", "played "]);
}
#[test]
fn pages_come_back() { comes_back("Pages", &["Trip", "Pack the tent", "In June?", "Trains", "Hotel", "Price", "Deleted", "3000000 bytes"]) }
#[test]
fn passwords_come_back() { comes_back("Passwords", &["made-up-1", "made-up-2", "under the stairs", "codes.txt", "Home", "deletedDate"]) }
#[test]
fn mail_comes_back() { comes_back("Mail", &["about Order", "about Receipt", "about Offer", "bill.pdf", "Bills", "buy paint", "I was thinking", "list.txt"]) }
#[test]
fn projects_come_back() { comes_back("Projects", &["Paint the door", "This green", "Move in", "House"]) }
#[test]
fn git_comes_back() { comes_back("Git", &["Where and when to plant.", "beans, then peas", "First planting", "Slugs", "Copper tape", "The first spring", "700000 bytes", "garden-plan", "package's ", "5000000 bytes"]) }
#[test]
fn music_comes_back() { comes_back("Music", &["First song", "Second song", "Third song", "Evening"]) }

//! Changes to a family's shared library (movies_waits.rs) between two people:
//! a users service, two boxes, their devices, and a line that can be cut
use crate::movies::{opened, pending, ME};
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::*;
use commonty_app_keystore::FileStore;
use commonty_app_org::prelude::*;
use commonty_movies_store::waits::{carry, Carried, Made};
use commonty_movies_store::{Adding, Blobs};
use commonty_storage::catalog::BoxRec;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const CUT: u64 = u64::MAX;
// the way to the users service: each call takes so many ms, or none is answered
struct Line(Http, Arc<AtomicU64>);
impl Transport for Line {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        match self.1.load(SeqCst) {
            CUT => return Err("the users service cannot be reached".into()),
            0 => {}
            ms => std::thread::sleep(Duration::from_millis(ms)),
        }
        self.0.call(method, path, body)
    }
}

struct World {
    ann: Device,
    ravi: Device,
    // ravi's way to the service
    line: Arc<AtomicU64>,
    home: String,
    _box: (tempfile::TempDir, tokio::runtime::Runtime, Box<dyn std::any::Any>),
}

fn org(d: &Device, v: Value) -> Value {
    d.org(&serde_json::from_value::<Org>(v).unwrap()).unwrap()
}

fn family() -> World {
    crate::register();
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();
    let signed_up = |name: &str| {
        let (dir, line) = (tmp.path().join(name), Arc::new(AtomicU64::new(0)));
        let d = Device::with_parts(&dir, Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)), Config {
            transport: Arc::new(Line(Http::new(&url), line.clone())), owner: Some(owner_key), admins: vec![admin_public.clone()], boxes: vec![],
            mail_url: None, mail_keys: vec![], names_key: Some(names_key), users_url: None, storage_url: None, storage_key: None,
            transport_relays: Vec::new(), domain: "commonty.org".into(),
        }, None, None);
        let secret = new_secret().unwrap();
        users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
        d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        (d, line)
    };
    let ((ann, _), (ravi, line)) = (signed_up("ann"), signed_up("ravi"));
    // the first two are ann's, the third ravi's own
    let all: Vec<BoxRec> = (1..=3u8).map(|n| {
        let key = SigningKey::from_bytes(&[20 + n; 32]);
        let public = key.verifying_key().to_bytes();
        let gate = box_gate(public, owner_key, names_key, &url);
        let path = serve_box(&rt, &tmp.path().join(format!("box{n}")), Kind::Plain, if n < 3 { &ann } else { &ravi }.test_storage_root(), gate, key);
        BoxRec { place: place_id(&public), path, region: format!("r{n}"), home: format!("h{n}"), name: format!("box {n}") }
    }).collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(Duration::from_millis(1100));
    for (d, knows) in [(&ann, &all[..2]), (&ravi, &all[..])] {
        d.with_client_mut(|c| {
            for b in knows { c.know_box(b.place, &b.path, &b.name).map_err(|e| e.to_string())?; }
            d.net.connect(c);
            Ok(())
        }).unwrap();
    }
    let home = org(&ann, json!({ "do": "found", "name": "family", "kind": "family" }))["id"].as_str().unwrap().to_string();
    org(&ann, json!({ "do": "add", "id": home, "username": "ravi", "role": "member", "pin": PIN }));
    let asked = org(&ravi, json!({ "do": "spaces" }))["invited"].clone();
    org(&ravi, json!({ "do": "answer", "id": home, "shown": asked[0]["shown"], "yes": true }));
    let _ = ann.shared_maintenance(); // no box here: only the rest of it fails
    let _ = ann.movies_rights(&home);
    let _ = ravi.movies_rights(&home);
    ann.movies(&json!({ "space": home, "do": "setUp" })).unwrap();
    World { ann, ravi, line, home, _box: (tmp, rt, Box::new(svc)) }
}

impl World {
    fn ask(&self, d: &Device, mut action: Value) -> Result<Value, String> {
        action["space"] = json!(self.home);
        d.movies(&action)
    }
    // a film ann adds, and both have it
    fn film(&self, name: &str) -> String {
        let bytes = name.repeat(50_000).into_bytes();
        let parsed = commonty_movies_core::name::parse(name);
        let a = Adding { name: name.into(), size: bytes.len() as u64, kind: commonty_movies_core::library::Kind::Film, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(),
            tracks: vec![], duration_ms: 1000, subtitles: vec![], unread: vec![] };
        let o = opened(&self.ann, &self.home).unwrap();
        let id = self.ann.with_movies(&self.home, true, |b, _| {
            let mut m = o.lib.write().unwrap();
            let t = m.title_for(b, a.kind, &a.title, a.year, 100)?;
            m.add_file(b, &|| -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(bytes.clone()))) }, a, &t, 100)?;
            Ok(t)
        }).unwrap();
        // ravi's first look asks for the keys; ann's next gives them
        until("ravi has the film", || {
            let _ = self.ask(&self.ann, json!({ "do": "refresh" }));
            self.name(&self.ravi, &id, true).is_some()
        });
        id
    }
    // as the page shows it now, `fresh` with the library read again
    fn name(&self, d: &Device, id: &str, fresh: bool) -> Option<String> {
        let l = self.ask(d, json!({ "do": if fresh { "refresh" } else { "open" } })).unwrap();
        l["titles"][id]["name"].as_str().map(str::to_string)
    }
    fn waits(&self) -> usize { self.ravi.saves("movies").names(".commonty/movies/waits/").unwrap().len() }
    fn rename(&self, id: &str, to: &str) {
        self.ask(&self.ravi, json!({ "do": "rename", "id": id, "name": to })).unwrap();
        assert_eq!(self.name(&self.ravi, id, false).as_deref(), Some(to), "shown at once");
    }
}

fn until(what: &str, f: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !f() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_change_with_no_connection_is_shown_at_once_and_goes_by_itself_also_after_a_lock() {
    let w = family();
    let (lights, rope) = (w.film("Harbour Lights (2019).mp4"), w.film("Rope (1948).mp4"));
    w.line.store(CUT, SeqCst);
    w.rename(&lights, "Lights over the Harbour");
    w.ask(&w.ravi, json!({ "do": "trash", "id": rope })).unwrap();
    // read again meanwhile, nothing of it is undone
    assert_eq!(w.name(&w.ravi, &lights, true).as_deref(), Some("Lights over the Harbour"));
    assert_eq!((w.name(&w.ravi, &rope, true), w.waits()), (None, 2));
    assert_eq!(w.name(&w.ann, &lights, true).as_deref(), Some("Harbour Lights"));
    // it is put back, twice over, and trashed: the last word stands
    w.ask(&w.ravi, json!({ "do": "restore", "id": rope })).unwrap();
    assert!(w.name(&w.ravi, &rope, false).is_some());
    w.ravi.lock(Why::Asked);
    w.ravi.unlock(Some(PIN)).unwrap();
    // also what one may do there is known with no connection
    let l = w.ask(&w.ravi, json!({ "do": "open" })).unwrap();
    assert_eq!((&l["space"]["write"], &l["titles"][&lights]["name"]), (&json!(true), &json!("Lights over the Harbour")));
    w.line.store(0, SeqCst);
    until("it went by itself", || w.waits() == 0);
    assert_eq!(w.name(&w.ann, &lights, true).as_deref(), Some("Lights over the Harbour"));
    assert!(w.name(&w.ann, &rope, true).is_some());
    let l = w.ask(&w.ravi, json!({ "do": "refresh" })).unwrap();
    assert_eq!((&l["titles"][&lights]["name"], &l["refused"]), (&json!("Lights over the Harbour"), &json!([])));
}

#[test]
fn a_slow_service_holds_up_no_change() {
    let w = family();
    let id = w.film("Harbour Lights (2019).mp4");
    // a call of ravi's that waited for one answer would show
    w.line.store(400, SeqCst);
    for to in ["One", "Two", "Three"] {
        let began = Instant::now();
        w.rename(&id, to);
        assert!(began.elapsed() < Duration::from_millis(400), "waited for the service: {:?}", began.elapsed());
    }
    until("the last of them is there", || w.name(&w.ann, &id, true).as_deref() == Some("Three"));
    w.line.store(0, SeqCst);
    until("nothing waits", || w.waits() == 0);
    assert_eq!(w.name(&w.ravi, &id, true).as_deref(), Some("Three"));
}

#[test]
fn taken_off_in_between_is_told_once_with_what_was_typed() {
    let w = family();
    let id = w.film("Harbour Lights (2019).mp4");
    let shown = w.name(&w.ravi, &id, false).unwrap();
    w.line.store(CUT, SeqCst);
    w.rename(&id, "Lights over the Harbour");
    let person = hex::encode(w.ravi.account_key().unwrap());
    org(&w.ann, json!({ "do": "remove", "id": w.home, "person": person, "pin": PIN }));
    w.line.store(0, SeqCst);
    until("it is given up", || w.waits() == 0);
    // his own library says it too: the family's is no longer in his list
    let told = |d: &Device| d.movies(&json!({ "do": "open" })).unwrap()["refused"].clone();
    let no = json!([{ "title": shown, "typed": "Lights over the Harbour", "room": false }]);
    until("it is told", || told(&w.ravi) == no);
    w.ravi.lock(Why::Asked);
    w.ravi.unlock(Some(PIN)).unwrap();
    assert_eq!(told(&w.ravi), no, "until the page has said it");
    w.ravi.movies(&json!({ "do": "refusedSaid", "n": 1 })).unwrap();
    assert_eq!(told(&w.ravi), json!([]));
    assert_eq!(w.name(&w.ann, &id, true).as_deref(), Some("Harbour Lights"));
}

#[test]
fn a_film_added_with_no_connection_waits_and_goes_by_itself() {
    let w = family();
    w.film("Rope (1948).mp4");
    let at = w._box.0.path().join("Harbour Lights (2019).mp4");
    std::fs::write(&at, "harbour".repeat(50_000)).unwrap();
    w.line.store(CUT, SeqCst);
    w.ravi.movies_import_picked(vec![at], false).unwrap();
    w.ravi.movies_import_run(&json!({ "space": w.home, "titles": [{ "at": 0, "name": "Harbour Lights", "kind": "film", "on": true }] })).unwrap();
    let state = w.ravi.movies_import_state();
    assert_eq!((&state["errors"], &state["adding"][0]["name"]), (&json!([]), &json!("Harbour Lights")), "{state}");
    // however often the app starts meanwhile: it was never tried there
    for _ in 0..8 {
        crate::movies::another_start(&w.ravi);
        w.ravi.movies_resume();
        until("it was looked at", || w.ravi.movies_import_state()["running"] == false);
        let state = w.ravi.movies_import_state();
        assert_eq!((&state["errors"], &state["waiting"]), (&json!([]), &json!(true)), "{state}");
    }
    w.line.store(0, SeqCst);
    until("nothing is left to add", || pending(&opened(&w.ravi, ME).unwrap()).unwrap().is_empty());
    let l = w.ask(&w.ann, json!({ "do": "refresh" })).unwrap();
    assert_eq!(l["films"].as_array().unwrap().len(), 2, "{l}");
}

// How often each device was told that its library is full: by core's words for
// it (core/accounts/keys/src/content.rs), as filling one takes thousands of files
static FULL: Mutex<BTreeMap<PathBuf, usize>> = Mutex::new(BTreeMap::new());

/// `carry`, which such a library refuses (movies_waits.rs)
pub(crate) fn taken(device: &Device, b: &dyn Blobs, c: &Carried) -> Result<Made, String> {
    if let Some(tries) = FULL.lock().unwrap().get_mut(&device.dir) {
        *tries += 1;
        return Err("this shared manifest is full".into());
    }
    carry(b, c, commonty_app_device::device::now() as i64)
}

// The library is full for a while: said once, though it is asked again all that
// time and after a lock, and the change goes in once there is room
#[test]
fn a_full_library_is_told_once_and_takes_the_change_later() {
    let w = family();
    let id = w.film("Harbour Lights (2019).mp4");
    let shown = w.name(&w.ravi, &id, false).unwrap();
    let tries = || FULL.lock().unwrap()[&w.ravi.dir];
    let told = || w.ravi.movies(&json!({ "do": "open" })).unwrap()["refused"].clone();
    FULL.lock().unwrap().insert(w.ravi.dir.clone(), 0);
    w.rename(&id, "Lights over the Harbour");
    until("it is told", || told() == json!([{ "title": shown, "typed": "Lights over the Harbour", "room": true }]));
    w.ravi.movies(&json!({ "do": "refusedSaid", "n": 1 })).unwrap();
    for _ in 0..2 {
        let before = tries();
        until("it is asked again", || {
            assert_eq!((told(), w.waits()), (json!([]), 1));
            tries() >= before + 2
        });
        assert_eq!(w.name(&w.ravi, &id, false).as_deref(), Some("Lights over the Harbour"));
        w.ravi.lock(Why::Asked);
        w.ravi.unlock(Some(PIN)).unwrap();
    }
    assert_eq!(w.name(&w.ann, &id, true).as_deref(), Some("Harbour Lights"));
    FULL.lock().unwrap().remove(&w.ravi.dir);
    until("it is there", || w.waits() == 0);
    assert_eq!((w.name(&w.ann, &id, true).as_deref(), told()), (Some("Lights over the Harbour"), json!([])));
}

// A film put in Trash and taken back with no connection, 40 days ago: all of
// it is back in the library too, and its days in Trash were never over
#[test]
fn trash_and_back_that_waited_for_weeks_leave_the_film_whole() {
    let w = family();
    let (lights, rope) = (w.film("Harbour Lights (2019).mp4"), w.film("Rope (1948).mp4"));
    w.line.store(CUT, SeqCst);
    w.ask(&w.ravi, json!({ "do": "trash", "id": rope })).unwrap();
    w.ask(&w.ravi, json!({ "do": "trash", "id": lights })).unwrap();
    w.ask(&w.ravi, json!({ "do": "restore", "id": lights })).unwrap();
    // the same as if it had been made then
    let saves = w.ravi.saves("movies");
    let ago = commonty_app_device::device::now() as i64 - 40 * 86_400;
    for name in saves.names(".commonty/movies/waits/").unwrap() {
        let kept = saves.read(&name).unwrap().unwrap();
        let mut v: Value = serde_json::from_slice(&kept.bytes).unwrap();
        let day = if v["change"]["do"] == "trash" { "at" } else { "when" };
        v["change"][day] = json!(ago);
        saves.save(&name, &serde_json::to_vec(&v).unwrap(), Some(kept.stamp)).unwrap();
    }
    w.ravi.lock(Why::Asked);
    w.ravi.unlock(Some(PIN)).unwrap();
    w.line.store(0, SeqCst);
    until("it went by itself", || w.waits() == 0);
    let _ = w.ask(&w.ann, json!({ "do": "refresh" }));
    let o = opened(&w.ann, &w.home).unwrap();
    let m = o.lib.read().unwrap();
    let lib = m.library();
    let days = |t: &str| lib.videos.values().filter(|v| v.title == t).map(|v| v.trashed).chain([lib.titles[t].trashed]).collect::<Vec<_>>();
    assert_eq!(days(&lights), [None, None]);
    let since = days(&rope);
    assert!(since[0] == since[1] && since[0].is_some_and(|d| d > ago + 39 * 86_400), "{since:?}");
}

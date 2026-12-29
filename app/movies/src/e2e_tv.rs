//! A TV from end to end, headless (docs/design/tv.md): let in from a signed-in
//! device, given the person's films by a sync, and removed. The TV is played
//! here by what its letter opens; what a box serves it is
//! core/storage/net/tests/tv.rs's.
use crate::movies_on_tv::TvMovies;
use commonty_app_device::tv_page::TvPage;
use crate::e2e_no_wait::film;
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Adding, Manage, SignIn};
use commonty_app_device::device::Device;
use commonty_app_device::signin::Mailbox;
use commonty_app_device::on_tv::OnTv;
use commonty_app_device::testing::*;
use commonty_app_device::tvs::{Letter, Listed};
use commonty_app_keystore::KeyStore;
use commonty_movies_store::tv::{stored_at, List};
use commonty_storage::adding::{self, tv, Ask};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{FileDeviceKey, KeySigner};
use commonty_storage::shelf::{ShelfKey, LIST};
use commonty_storage_net::tv_watch::{News, Watching};
use serde_json::json;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// Movies' part of a TV's list
fn films(l: &Listed) -> List {
    serde_json::from_value(l.apps["movies"].clone()).unwrap()
}

// a TV's page with Movies on it
fn on_page(tv: OnTv) -> TvPage {
    TvPage::new(tv, vec![Box::new(TvMovies::default())])
}

struct Living {
    laptop: Device,
    mailbox: Mailbox,
    key: FileDeviceKey,
    code: String,
    ask: Ask,
    w: World,
}

fn living() -> Living {
    crate::register();
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [5; 32];
    // it says which pass counts, by the key every device pins
    let names = ed25519_dalek::SigningKey::from_bytes(&[50; 32]);
    let names_key = names.verifying_key().to_bytes();
    let mut service = Service::new(owner, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _service) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![], key: Arc::new(Fake::new("securityKey", [9; 32])), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let invite = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device_pinning("laptop", names_key);
    laptop.sign_in(&SignIn::Hold { invite, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.test_add_box(&w.tmp.path().join("box")).unwrap();
    laptop.movies_import_picked(vec![film(w.tmp.path())], false).unwrap();
    laptop.movies_import_run(&json!({ "titles": [{ "at": 0 }] })).unwrap();
    let mailbox = Mailbox(laptop.users().unwrap());
    let key = FileDeviceKey::from_secret([7; 32]);
    let code = tv::new_code().unwrap();
    let ask = tv::ask(&w.tmp.path().join("tv"), &code, "Living room", &key, &mailbox).unwrap();
    Living { laptop, mailbox, key, code, ask, w }
}

impl Living {
    fn does(&self, m: Manage) -> Adding {
        self.laptop.manage(&m).unwrap().adding.unwrap()
    }
    // up to the digits on both screens
    fn compared(&self) {
        let a = self.does(Manage::Read { code: self.code.clone() });
        assert_eq!((a.state.as_str(), a.name.as_str(), a.kind.as_str(), a.tv), ("asking", "Living room", "TV", true));
        let offer = tv::read_offer(&self.code, &self.mailbox).unwrap().unwrap();
        let shown = adding::answer(&self.ask, &offer, &self.mailbox).unwrap();
        let a = self.does(Manage::Watch);
        assert_eq!((a.state.as_str(), a.check), ("ready", shown));
    }
    fn letter(&self) -> Option<Letter> {
        let offer = tv::read_offer(&self.code, &self.mailbox).unwrap()?;
        tv::letter(&self.ask, &offer, &self.key, &self.mailbox).unwrap().map(|b| serde_json::from_slice(&b).unwrap())
    }
    fn on_box(&self, name: &str) -> Vec<String> {
        let dir = format!("tv/{}/{name}", hex::encode(self.key.public()));
        self.boxed().list(&dir).unwrap()
    }
    fn boxed(&self) -> Arc<dyn PieceStore> {
        self.laptop.with_client(|c| Ok(c.stores())).unwrap().into_values().next().unwrap()
    }
    fn list(&self, letter: &Letter) -> Option<List> {
        let bytes = self.boxed().get(&format!("tv/{}/shelf/{LIST}", hex::encode(self.key.public()))).ok()?;
        Some(films(&Listed::decode(&ShelfKey::from_bytes(letter.shelf).open_list(&bytes, 0).unwrap().1).unwrap()))
    }
    // syncs until `done`: the films follow a sync, behind it
    fn until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + Duration::from_secs(20);
        while !done() {
            assert!(Instant::now() < end, "not in time: {what}");
            self.laptop.sync_whole().unwrap();
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

#[test]
fn a_tv_let_in_plays_the_films_until_it_is_removed() {
    let l = living();
    l.compared();
    assert_eq!(l.letter(), None, "nothing before the press");
    let a = l.does(Manage::Allow);
    assert_eq!((a.state.as_str(), a.tv), ("added", true));
    let letter = l.letter().unwrap();
    assert_eq!((letter.name.as_str(), letter.boxes.len()), ("david", 1));

    // its record is not on the boxes yet: nothing is there for it
    l.laptop.give_tvs();
    assert!(l.on_box("").is_empty(), "{:?}", l.on_box(""));

    // no device of the account, and shown as a TV
    let ways = l.laptop.status().account.unwrap().ways;
    assert!(ways.iter().all(|w| w.name != "Living room"));
    let tvs = l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap();
    assert_eq!(tvs.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["Living room"]);

    // the film, played with what the letter opens and nothing else
    l.until("the list", || l.list(&letter).is_some_and(|x| x.titles.len() == 1));
    let list = l.list(&letter).unwrap();
    let (title, file) = (&list.titles[0], &list.titles[0].files[0]);
    assert_eq!((title.name.as_str(), title.year), ("Quiet Test", Some(2024)));
    let boxes = [(letter.boxes[0].place, l.boxed())].into();
    let tv = Watching::new(letter.owner, &l.key.public(), ShelfKey::from_bytes(letter.shelf), boxes);
    let News::List { list: seen, .. } = tv.list(0).unwrap() else { panic!("no list") };
    assert_eq!(films(&Listed::decode(&seen).unwrap()), list);
    let keys = tv.open(&file.keys, &tv.item(&file.keys).unwrap()).unwrap();
    let film = tv.film(&keys).unwrap();
    // as a player asks: a part at a time
    let parts = (0..file.size).step_by(100_000).map(|at| film.range(stored_at(at), 100_000.min(file.size - at)).unwrap());
    let played = parts.collect::<Vec<_>>().concat();
    assert!(played == std::fs::read(l.w.tmp.path().join("Quiet Test (2024).mp4")).unwrap());

    // in Trash it leaves the TV too
    l.laptop.movies(&json!({ "do": "trash", "id": title.id })).unwrap();
    l.until("the film gone", || l.list(&letter).is_some_and(|x| x.titles.is_empty()));
    l.until("its keys gone", || l.on_box("shelf/").len() == 1);

    l.laptop.manage(&Manage::RemoveTv { key: tvs[0].key.clone() }).unwrap();
    assert_eq!(l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap(), []);
    assert!(l.on_box("shelf/").is_empty());
    assert_eq!(l.on_box("pass/").len(), 1, "the one that says it is removed");
    l.laptop.sync_whole().unwrap();
    l.laptop.give_tvs();
    assert!(l.on_box("shelf/").is_empty(), "a sync brings nothing back");
}

// a device back after a month knows an old library: it must take nothing back
#[test]
fn a_device_that_has_not_caught_up_changes_nothing_on_a_tv() {
    let l = living();
    l.compared();
    l.does(Manage::Allow);
    let letter = l.letter().unwrap();
    l.until("the list", || l.list(&letter).is_some_and(|x| x.titles.len() == 1));
    let id = l.list(&letter).unwrap().titles[0].id.clone();
    l.laptop.test_view_from(1_700_000_000);
    assert!(l.laptop.view_age().unwrap() > 86_400 * 30);
    l.laptop.movies(&json!({ "do": "trash", "id": id })).unwrap();
    l.laptop.give_tvs();
    assert_eq!(l.list(&letter).unwrap().titles.len(), 1);
    l.until("caught up", || l.list(&letter).is_some_and(|x| x.titles.is_empty()));
}

#[test]
fn a_tv_that_is_told_no_gets_nothing_and_is_not_listed() {
    let l = living();
    l.compared();
    l.laptop.manage(&Manage::Deny).unwrap();
    assert!(l.laptop.manage(&Manage::Allow).is_err(), "nobody is asking now");
    assert_eq!(l.letter(), None);
    assert_eq!(l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap(), []);
    l.laptop.sync_whole().unwrap();
    l.laptop.give_tvs();
    assert!(l.on_box("").is_empty());
}

#[test]
fn a_code_nobody_waits_under_says_what_to_do() {
    let l = living();
    let shown = l.does(Manage::Offer).code;
    let err = l.laptop.manage(&Manage::Read { code: tv::new_code().unwrap() }).unwrap_err();
    assert!(err.contains("signed-in device's code") && err.contains("If a TV shows it"), "{err}");
    assert!(adding::read_offer(&shown, &l.mailbox).unwrap().is_some(), "the code shown here still works");
}

/// The TV itself (commonty_app_device::on_tv), its key in memory in place of
/// the phone system's store
#[derive(Clone, Default)]
struct Kept(Arc<Mutex<BTreeMap<String, Vec<u8>>>>);
impl KeyStore for Kept {
    fn id(&self) -> &'static str { "memory" }
    fn kind(&self) -> &'static str { "memory" }
    fn needs_pin(&self) -> bool { false }
    fn put(&self, name: &str, secret: &[u8], _: Option<&str>) -> commonty_app_keystore::Result<()> {
        self.0.lock().unwrap().insert(name.into(), secret.to_vec());
        Ok(())
    }
    fn get(&self, name: &str, _: Option<&str>) -> commonty_app_keystore::Result<Option<commonty_app_keystore::Secret>> {
        Ok(self.0.lock().unwrap().get(name).cloned().map(Into::into))
    }
}

struct Room {
    l: Living,
    store: Kept,
    offline: Arc<AtomicBool>,
}

impl Room {
    fn new() -> Room {
        Room { l: living(), store: Kept::default(), offline: Arc::default() }
    }
    fn dir(&self) -> std::path::PathBuf {
        self.l.w.tmp.path().join("room")
    }
    // the app started on the TV
    fn tv(&self) -> OnTv {
        let (users, offline) = (self.l.laptop.users().unwrap(), self.offline.clone());
        OnTv::new(self.dir(), Box::new(self.store.clone()), Box::new(move || if offline.load(SeqCst) { Err("no network".into()) } else { Ok(users.clone()) }))
    }
    fn key(&self) -> Vec<u8> {
        self.store.0.lock().unwrap()["tv-key"].clone()
    }
    // its code read on the laptop, and the digits compared
    fn compare(&self, tv: &OnTv) {
        tv.step().unwrap();
        let shown = tv.shows();
        assert_eq!((shown.state, shown.code.len(), shown.qr.is_empty()), ("code", 19, false), "{shown:?}");
        self.l.does(Manage::Read { code: shown.code });
        tv.step().unwrap();
        let a = self.l.does(Manage::Watch);
        let shown = tv.shows();
        assert_eq!((shown.state, shown.name.as_str(), Some(shown.check)), ("check", "david", a.check));
    }
    fn lets_in(&self, tv: &OnTv) {
        self.compare(tv);
        self.l.does(Manage::Allow);
        tv.step().unwrap();
        assert_eq!((tv.shows().state, tv.shows().name.as_str()), ("in", "david"));
        self.l.until("its list", || {
            tv.step().unwrap();
            tv.shelf().is_some_and(|s| !films(&s.list).titles.is_empty())
        });
    }
    // the list as the TV has it now
    fn shelf(&self) -> List {
        let tv = self.tv();
        tv.step().unwrap();
        films(&tv.shelf().unwrap().list)
    }
    fn kept(&self) -> Vec<Vec<u8>> {
        fn all(d: &std::path::Path, out: &mut Vec<Vec<u8>>) {
            for f in std::fs::read_dir(d).into_iter().flatten().flatten() {
                if f.path().is_dir() { all(&f.path(), out) } else { out.push(std::fs::read(f.path()).unwrap()) }
            }
        }
        let mut out = Vec::new();
        all(&self.dir(), &mut out);
        out
    }
}

#[test]
fn a_tv_shows_a_code_is_let_in_and_keeps_its_list_over_a_restart() {
    let r = Room::new();
    let tv = r.tv();
    r.lets_in(&tv);
    let list = films(&tv.shelf().unwrap().list);
    let file = &list.titles[0].files[0];
    let keys = tv.item(&file.keys, false).unwrap();
    let film = tv.watching().unwrap().film(&keys).unwrap();
    assert!(film.range(stored_at(0), file.size).unwrap() == std::fs::read(r.l.w.tmp.path().join("Quiet Test (2024).mp4")).unwrap());
    assert!(!r.dir().join("items").exists(), "what plays a film is not kept");
    tv.item(&file.keys, true).unwrap();
    tv.keep_only(&[file.keys.clone()].into());
    assert!(r.dir().join("items").join(&file.keys).exists());
    tv.keep_only(&Default::default());
    assert!(!r.dir().join("items").join(&file.keys).exists());

    // on the disk nothing says what it holds
    let kept = r.kept();
    assert!(!kept.is_empty());
    for words in ["Quiet Test", "david", &file.keys] {
        assert!(kept.iter().all(|b| !b.windows(words.len()).any(|w| w == words.as_bytes())), "{words}");
    }

    // started again with no network at all, the titles are there
    r.offline.store(true, SeqCst);
    let again = r.tv();
    let _ = again.step();
    assert_eq!(again.shows().state, "in");
    assert!(films(&again.shelf().unwrap().list).titles == list.titles);
}

#[test]
fn a_removed_tv_clears_itself_and_comes_back_with_another_key() {
    let r = Room::new();
    let tv = r.tv();
    r.lets_in(&tv);
    let key = r.key();
    let public = r.l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap()[0].key.clone();
    r.l.laptop.manage(&Manage::RemoveTv { key: public.clone() }).unwrap();
    // the box here answers as a folder does: the word a box says is
    // core/storage/net/tests/tv_give.rs's
    tv.clear().unwrap();
    assert!(tv.shelf().is_none() && tv.watching().is_none());
    assert_eq!(r.kept(), Vec::<Vec<u8>>::new());
    assert_ne!(r.key(), key);
    tv.step().unwrap();
    assert_eq!((tv.shows().state, tv.shows().said.contains("removed")), ("code", true));
    // let in again it is another TV, and plays
    r.lets_in(&tv);
    let tvs = r.l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap();
    assert_eq!((tvs.len(), tvs[0].key != public), (1, true));
}

#[test]
fn a_tv_told_no_shows_a_new_code_and_one_with_no_network_keeps_its_code() {
    let r = Room::new();
    let tv = r.tv();
    r.compare(&tv);
    r.offline.store(true, SeqCst);
    assert!(tv.step().is_err());
    assert_eq!(tv.shows().state, "check", "a lost network changes nothing");
    r.offline.store(false, SeqCst);
    r.l.laptop.manage(&Manage::Deny).unwrap();
    tv.step().unwrap();
    let shown = tv.shows();
    assert_eq!((shown.state, shown.said.contains("not let in")), ("code", true), "{shown:?}");
    r.lets_in(&tv);
}

// a letter that does not open is no lock-out: the TV asks to be let in
#[test]
fn a_tv_whose_letter_is_damaged_or_whose_key_is_gone_shows_a_code() {
    let r = Room::new();
    r.lets_in(&r.tv());
    let key = r.store.0.lock().unwrap().remove("tv-key").unwrap();
    let tv = r.tv();
    tv.step().unwrap();
    assert_eq!((tv.shows().state, tv.shelf().is_none()), ("code", true));
    r.store.0.lock().unwrap().insert("tv-key".into(), key);
    let tv = r.tv();
    tv.step().unwrap();
    assert_eq!(tv.shows().state, "in", "nothing was thrown away for it");
    for f in commonty_storage::kept::twins(&r.dir().join("letter")) {
        std::fs::write(f, b"damaged").unwrap();
    }
    let tv = r.tv();
    tv.step().unwrap();
    assert_eq!(tv.shows().state, "code");
    r.lets_in(&tv);
}

// the digits were compared for one account: a letter naming another's space
// is not taken, whoever sealed it
#[test]
fn a_tv_takes_no_letter_for_another_account_than_the_one_compared() {
    let r = Room::new();
    let tv = r.tv();
    let offer = adding::Offer { name: "someone".into(), owner: [7; 32] };
    for (owner, state) in [([8; 32], "code"), ([7; 32], "in")] {
        tv.step().unwrap();
        let code = tv.shows().code;
        let asking = tv::look(&code, &r.l.mailbox).unwrap().unwrap();
        tv::post_offer(&code, &offer, &r.l.mailbox).unwrap();
        tv::challenge(&code, &asking, &r.l.mailbox).unwrap();
        tv.step().unwrap();
        assert_eq!(tv.shows().state, "check");
        let letter = Letter { name: "someone".into(), owner, shelf: [1; 32], boxes: Vec::new() };
        tv::let_in(&code, &asking, &offer, &serde_json::to_vec(&letter).unwrap(), &r.l.mailbox).unwrap();
        tv.step().unwrap();
        assert_eq!(tv.shows().state, state);
    }
}

#[test]
fn a_tv_s_page_gets_what_the_list_holds_and_nothing_once_it_is_removed() {
    let r = Room::new();
    let page = on_page(r.tv());
    let ask = |do_: &str| page.answer(&json!({ "do": do_ }));
    // two seconds on while it shows a code, a minute once it has its films
    assert_eq!(ask("step").unwrap()["ms"], 2000);
    assert_eq!(ask("shows").unwrap()["state"], "code");
    assert!(ask("films").is_err() && page.picture("p", &"a".repeat(64)).is_err() && page.bytes("x", 0, 1).is_err());
    drop(page);

    // the same TV, let in while its app was closed
    r.lets_in(&r.tv());
    let page = on_page(r.tv());
    let ask = |do_: &str| page.answer(&json!({ "do": do_ }));
    assert_eq!(ask("step").unwrap()["ms"], 60000);
    let shown = ask("shows").unwrap();
    assert_eq!((shown["state"].as_str(), shown["number"].is_u64()), (Some("in"), true), "{shown}");
    let films = ask("films").unwrap();
    let file = &films["titles"][0]["files"][0];
    assert_eq!((films["titles"][0]["name"].as_str(), file["container"].as_str()), (Some("Quiet Test"), Some("mp4")), "{films}");

    // a film in parts, as the player asks for them
    let id = file["id"].as_str().unwrap();
    let whole = std::fs::read(r.l.w.tmp.path().join("Quiet Test (2024).mp4")).unwrap();
    let first = page.bytes(id, 0, 1000).unwrap();
    assert!(first.bytes == whole[..1000] && (first.start, first.total) == (0, whole.len() as u64));
    let last = page.bytes(id, whole.len() as u64 - 7, u64::MAX).unwrap();
    assert!(last.bytes == whole[whole.len() - 7..]);
    assert!(page.bytes(id, whole.len() as u64, 1).is_err() && page.bytes("another", 0, 1).is_err());

    // the item with a film's keys is no picture and no subtitle, and is not named to the page
    let list = r.shelf();
    let keys = &list.titles[0].files[0].keys;
    assert!(!films.to_string().contains(keys.as_str()));
    assert_eq!(page.picture("p", keys).unwrap_err(), "no such picture");
    assert_eq!(page.answer(&json!({ "do": "subtitles", "item": keys })).unwrap_err(), "no such subtitles");

    // cleared while the film plays: not one byte more, though it was open
    page.tv().clear().unwrap();
    assert!(page.bytes(id, 0, 1000).is_err() && ask("films").is_err());
    ask("step").unwrap();
    assert_eq!(ask("shows").unwrap()["state"], "code");
}

#[test]
fn what_a_tv_keeps_of_a_title_goes_when_the_title_does() {
    let r = Room::new();
    let page = on_page(r.tv());
    r.lets_in(page.tv());
    let title = r.shelf().titles.remove(0);
    let item = &title.files[0].keys;
    // what an earlier start of the app left is gone through once
    page.answer(&json!({ "do": "step" })).unwrap();
    page.tv().item(item, true).unwrap();
    let kept = r.dir().join("items").join(item);
    page.answer(&json!({ "do": "step" })).unwrap();
    assert!(kept.exists(), "the list still names what it did");
    r.l.laptop.movies(&json!({ "do": "trash", "id": title.id })).unwrap();
    r.l.until("the title gone", || {
        page.answer(&json!({ "do": "step" })).unwrap();
        page.answer(&json!({ "do": "films" })).unwrap()["titles"] == json!([])
    });
    assert!(!kept.exists());
}

/// Where the laptop has the film stopped: seconds in, seen, and on what
fn laptop_place(l: &Living) -> Option<(u32, bool, String)> {
    let o = crate::movies::opened(&l.laptop, crate::movies::ME).unwrap();
    let lib = o.lib.read().unwrap();
    let place = lib.records().values().flat_map(|r| r.places.values()).next().cloned();
    place.map(|p| (p.at, p.done, p.device))
}

#[test]
fn where_a_film_was_stopped_on_a_tv_is_kept_and_known_elsewhere() {
    let r = Room::new();
    let page = on_page(r.tv());
    r.lets_in(page.tv());
    let film = |p: &TvPage| p.answer(&json!({ "do": "films" })).unwrap()["titles"][0]["files"][0].clone();
    let id = film(&page)["id"].clone();
    let stop = |at: u32| page.answer(&json!({ "do": "place", "file": id, "at": at })).unwrap();
    stop(1);
    assert_eq!(film(&page)["place"]["at"], 1);
    // the app closed and opened again, with no network
    drop(page);
    r.offline.store(true, SeqCst);
    let page = on_page(r.tv());
    page.tv().step().ok();
    assert_eq!(film(&page)["place"]["at"], 1);
    r.offline.store(false, SeqCst);

    let laptop = || laptop_place(&r.l);
    r.l.until("the laptop knows", || laptop().is_some());
    assert_eq!(laptop().unwrap().0, 1);
    assert_eq!(laptop().unwrap().2, r.l.laptop.tvs().unwrap()[0].name);
    // nothing on the TV's disk or on a box says it in the open
    assert!(r.kept().iter().all(|b| !b.windows(7).any(|w| w == b"\"places")));
    page.answer(&json!({ "do": "place", "file": id, "at": 700 })).unwrap();
    r.l.until("the next", || laptop().is_some_and(|p| p.0 == 700));
    assert!(page.answer(&json!({ "do": "place", "file": "another", "at": 5 })).is_err());

    // removed: nothing of it stays, and nothing more is written
    page.tv().clear().unwrap();
    assert!(!r.dir().join("note").exists());
    assert!(page.answer(&json!({ "do": "place", "file": id, "at": 5 })).is_err());
    assert!(!r.dir().join("note").exists());
}

#[test]
fn a_tvs_word_moves_no_place_it_may_not() {
    let r = Room::new();
    let tv = r.tv();
    r.lets_in(&tv);
    let id = films(&tv.shelf().unwrap().list).titles[0].files[0].id.clone();
    let now = commonty_app_device::device::now() as i64;
    let says = |places: serde_json::Value| {
        tv.write_note("movies", |_| json!({ "places": places })).unwrap();
        tv.send_note().unwrap();
        r.l.laptop.give_tvs();
    };
    r.l.laptop.movies(&json!({ "do": "place", "video": id, "at": 2, "of": 8, "store": true })).unwrap();
    let mine = laptop_place(&r.l);
    says(json!({ &id: { "at": 1, "when": now - 60 } }));
    assert_eq!(laptop_place(&r.l), mine, "an older place");
    says(json!({ &id: { "at": 1, "when": now + 86_400 } }));
    assert_eq!(laptop_place(&r.l), mine, "one from tomorrow, which nothing would ever pass");
    says(json!({ "nothing": { "at": 1, "when": now } }));
    assert_eq!(laptop_place(&r.l), mine, "no film of the person's");
    says(json!("places"));
    assert_eq!(laptop_place(&r.l), mine, "no note at all");
    says(json!({ &id: { "at": 1, "when": now + 2 } }));
    assert_eq!(laptop_place(&r.l).unwrap().0, 1, "and a true one counts");
}

/// The TV started again: what is kept, read from its disk
fn started(r: &Room) -> TvPage {
    let page = on_page(r.tv());
    page.answer(&json!({ "do": "step" })).unwrap();
    page
}

#[test]
fn a_tv_with_a_pin_gives_nothing_until_it_is_typed() {
    let r = Room::new();
    let page = on_page(r.tv());
    r.lets_in(page.tv());
    let ask = |p: &TvPage, a: serde_json::Value| p.answer(&a);
    let state = |p: &TvPage| ask(p, json!({ "do": "shows" })).unwrap()["state"].clone();
    let films = ask(&page, json!({ "do": "films" })).unwrap();
    let id = films["titles"][0]["files"][0]["id"].as_str().unwrap().to_string();
    let item = r.shelf().titles[0].files[0].keys.clone();
    page.bytes(&id, 0, 100).unwrap();
    // it has none: leaving it locks nothing, and keeps where the film was
    ask(&page, json!({ "do": "lock", "file": id, "at": 40 })).unwrap();
    assert_eq!((state(&page), page.playing()), (json!("in"), true));
    assert_eq!(ask(&page, json!({ "do": "films" })).unwrap()["titles"][0]["files"][0]["place"]["at"], 40);

    // set on the laptop: the TV locks as it hears, with the film that plays
    let key = r.l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap()[0].key.clone();
    let set = |pin: Option<&str>| r.l.laptop.manage(&Manage::TvPin { key: key.clone(), pin: pin.map(|p| p.to_string().into()) });
    assert!(set(Some("12")).is_err());
    set(Some("204816")).unwrap();
    assert!(r.l.laptop.manage(&Manage::Tvs).unwrap().tvs.unwrap()[0].pin);
    let until = |p: &TvPage, what: &str| r.l.until(what, || { ask(p, json!({ "do": "step" })).unwrap(); state(p) == what });
    until(&page, "locked");
    let closed = |p: &TvPage| {
        assert_eq!(state(p), "locked");
        for a in [json!({ "do": "films" }), json!({ "do": "place", "file": id, "at": 1 }), json!({ "do": "subtitles", "item": item })] {
            assert!(ask(p, a.clone()).is_err(), "{a}");
        }
        assert!(p.bytes(&id, 0, 1).is_err() && p.picture("p", &item).is_err() && p.tv().item(&item, false).is_err());
        assert!(p.tv().shelf().is_none() && p.tv().watching().is_none() && p.tv().note("movies").is_none() && !p.playing());
        let shown = ask(p, json!({ "do": "shows" })).unwrap();
        assert!(shown["name"] == "" && shown["number"].is_null(), "{shown}");
    };
    closed(&page);
    let types = |p: &TvPage, pin: &str| ask(p, json!({ "do": "unlock", "pin": pin })).unwrap()["ok"] == true;
    assert!(!types(&page, "204817") && !types(&page, ""));
    closed(&page);
    assert!(types(&page, "204816"));
    assert!(page.bytes(&id, 0, 100).is_ok() && ask(&page, json!({ "do": "films" })).unwrap() != json!(null));

    // left: the film's place is kept, and the PIN asked for again
    ask(&page, json!({ "do": "lock", "file": id, "at": 55 })).unwrap();
    closed(&page);
    assert!(types(&page, "204816"));
    assert_eq!(ask(&page, json!({ "do": "films" })).unwrap()["titles"][0]["files"][0]["place"]["at"], 55);
    // as after the app was ended, with no network too
    drop(page);
    r.offline.store(true, SeqCst);
    let page = started(&r);
    closed(&page);
    r.offline.store(false, SeqCst);

    // five wrong, over two starts of the app: none is taken, not the right one
    // either, nor after another start
    for _ in 0..3 { assert!(!types(&page, "111111")); }
    drop(page);
    let page = started(&r);
    for _ in 0..2 { assert!(!types(&page, "111111")); }
    let wait = |p: &TvPage| ask(p, json!({ "do": "shows" })).unwrap()["wait"].as_u64().unwrap();
    assert!((50..=60).contains(&wait(&page)));
    assert!(!types(&page, "204816"));
    drop(page);
    let page = started(&r);
    assert!((50..=60).contains(&wait(&page)) && !types(&page, "204816"));
    closed(&page);

    // forgotten: another is set, and is not held up by the tries at the last
    set(Some("731905")).unwrap();
    r.l.until("the new PIN", || { ask(&page, json!({ "do": "step" })).unwrap(); wait(&page) == 0 });
    assert!(!types(&page, "204816"));
    assert!(types(&page, "731905"));
    // another PIN locks a TV that was open, and none opens one that was locked
    set(Some("204816")).unwrap();
    until(&page, "locked");
    set(None).unwrap();
    until(&page, "in");
    page.bytes(&id, 0, 100).unwrap();
    // neither PIN is on the TV's disk or in the record in words
    assert!(r.kept().iter().all(|b| ["204816", "731905"].iter().all(|p| !b.windows(6).any(|w| w == p.as_bytes()))));
}

//! A TV from end to end, headless (docs/design/tv.md): let in from a signed-in
//! device, given the person's films by a sync, and removed. The TV is played
//! here by what its letter opens; what a box serves it is
//! core/storage/net/tests/tv.rs's.
use crate::no_wait::film;
use crate::prelude::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::{Adding, Manage, SignIn};
use commonty_app_device::device::Device;
use commonty_app_device::signin::Mailbox;
use commonty_app_device::testing::*;
use commonty_app_device::tvs::Letter;
use commonty_movies_store::tv::{stored_at, List};
use commonty_storage::adding::{self, tv, Ask};
use commonty_storage::boxes::PieceStore;
use commonty_storage::keys::{FileDeviceKey, KeySigner};
use commonty_storage::shelf::{ShelfKey, LIST};
use commonty_storage_net::tv_watch::{News, Watching};
use serde_json::json;
use std::sync::Arc;
use std::time::{Duration, Instant};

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
        Some(List::decode(&ShelfKey::from_bytes(letter.shelf).open_list(&bytes, 0).unwrap().1).unwrap())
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
    crate::movies_tv::give(&l.laptop);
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
    assert_eq!(List::decode(&seen).unwrap(), list);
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
    crate::movies_tv::give(&l.laptop);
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
    crate::movies_tv::give(&l.laptop);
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
    crate::movies_tv::give(&l.laptop);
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

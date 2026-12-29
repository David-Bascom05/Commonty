//! A save into an organisation's space through the app's own path (`Reach`
//! and the network), on boxes with a retention service, without one and of
//! 0.46: it never fails for want of protection.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::users::hex32;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::{Config, Speak};
use commonty_app_device::testing::{first_invite, serve_box, ssh_key, Kind};
use commonty_app_keystore::FileStore;
use commonty_app_device::testing::{box_gate, place_id, runtime};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::Arc;
use zeroize::Zeroizing;

fn a_shared_save_on(kind: Kind) {
    a_shared_save_on_then(kind, |_, _| {});
}

fn a_shared_save_on_then(kind: Kind, then: impl FnOnce(&Device, &str)) {
    a_shared_save_and_again(kind, |ann, id, _, _| then(&ann, id));
}

// the way to the users service, as it is with the network gone, or slow: ms a call
struct Cut(Http, Arc<AtomicBool>, Arc<AtomicU64>);
impl Transport for Cut {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        std::thread::sleep(std::time::Duration::from_millis(self.2.load(SeqCst)));
        if self.1.load(SeqCst) { Err(commonty_accounts::away::no_answer("no network")) } else { self.0.call(method, path, body) }
    }
}

// david owns the space with ann, by the yes of his device
fn david_too(ann: &Device, id: &str) {
    let david = ann.fresh_state().unwrap().account_named("david").unwrap();
    let way = ann.with_client(|c| Ok(c.device_key())).unwrap();
    let op = json!({ "do": "add", "key": hex::encode(david), "role": "owner" });
    ann.users().unwrap().comes_in(&hex32(id).unwrap(), (&ann.account_key().unwrap(), &Speak(way.as_ref())), (&david, &SigningKey::from_bytes(&[6; 32])), &op).unwrap();
}

// `then` gets the device, how to start it anew on its folder, and the cut
fn a_shared_save_and_again(kind: Kind, then: impl FnOnce(Device, &str, &dyn Fn() -> Device, &AtomicBool)) {
    a_shared_save_slowly(kind, |ann, id, start, cut, _| then(ann, id, start, cut));
}

fn a_shared_save_slowly(kind: Kind, then: impl FnOnce(Device, &str, &dyn Fn() -> Device, &AtomicBool, &AtomicU64)) {
    let rt = runtime();
    let tmp = commonty_app_device::testing::in_memory();
    let owner_key = [5; 32];
    let (admin, admin_public) = ssh_key(tmp.path());
    let names = SigningKey::from_bytes(&[77; 32]);
    let names_key = Speaker::public(&names);
    let mut service = Service::new(owner_key, vec![admin_public.clone()]);
    service.set_names_key(names);
    let (addr, _svc) = serve(service).unwrap();
    let url = format!("http://{addr}");
    let users = Users::http(&url, owner_key, vec![admin_public.clone()]);
    let first = invite_key(&new_secret().unwrap());
    first_invite(&users, &admin, Speaker::public(&first));
    users.hold(&first, "david").unwrap();
    let laptop = SigningKey::from_bytes(&[6; 32]);
    let david = users.sign_up(&first, "david", &SigningKey::from_bytes(&[4; 32]), &laptop, None).unwrap();

    let dir = tmp.path().join("ann");
    let (cut, slow) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicU64::new(0)));
    let start = || {
        let d = Device::with_parts(
            &dir,
            Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
            Config {
                transport: Arc::new(Cut(Http::new(&url), cut.clone(), slow.clone())),
                owner: Some(owner_key),
                admins: vec![admin_public.clone()],
                boxes: vec![],
                mail_url: None,
                mail_keys: vec![],
                names_key: Some(names_key),
                users_url: None,
                storage_url: None,
                storage_key: None,
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        );
        commonty_app_device::testing::space_writing(&d, true);
        d
    };
    let ann = start();
    let secret = new_secret().unwrap();
    users.invite(&david, &laptop, &Speaker::public(&invite_key(&secret)), None, None).unwrap();
    ann.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: "ann".into() }).unwrap();
    ann.test_sign_up(Some(Zeroizing::new("654321".into()))).unwrap();

    // three boxes of the fleet, known to the device as the storage Worker
    // would name them, and reached as the app reaches any box
    let owner = ann.test_storage_root();
    let boxes: Vec<(u64, String)> = (1..=3u8)
        .map(|n| {
            let key = SigningKey::from_bytes(&[20 + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, owner_key, names_key, &url);
            (place_id(&public), serve_box(&rt, &tmp.path().join(format!("box{n}")), kind, owner, gate, key))
        })
        .collect();
    // a box takes nothing signed in the second it started
    std::thread::sleep(std::time::Duration::from_millis(1100));
    ann.with_client_mut(|c| {
        for (place, spec) in &boxes {
            c.know_box(*place, spec, "box").map_err(|e| e.to_string())?;
        }
        ann.net.connect(c);
        c.sync().map_err(|e| e.to_string())?;
        Ok(())
    })
    .unwrap();

    let found: Org = serde_json::from_value(json!({ "do": "found", "name": "acme", "kind": "work" })).unwrap();
    let id = ann.org(&found).unwrap()["id"].as_str().unwrap().to_string();
    ann.shared_save_file(&id, "plan.txt", b"the plan").unwrap();
    // the save went out: not merely queued on this device
    let things = ann.shared_things(&id).unwrap();
    assert_eq!(things.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(), ["plan.txt"]);
    // the key archive was kept; a list of no roots was not, here or on a box
    let kept = files_under(tmp.path());
    assert!(kept.iter().any(|p| p.to_string_lossy().ends_with(".sealed") && p.parent().is_some_and(|d| d.ends_with("shared-keys"))));
    for list in kept.iter().filter(|p| p.to_string_lossy().ends_with(".roots")) {
        let said: serde_json::Value = serde_json::from_slice(&std::fs::read(list).unwrap()).unwrap();
        assert!(said["roots"].as_array().is_some_and(|r| !r.is_empty()), "an empty list kept: {}", list.display());
    }
    then(ann, &id, &start, &cut, &slow);
}

// Files still waiting to be sent (saved offline, or refused at the time) go
// with the next save, and that save's own file with them: not one a turn
#[test]
fn a_save_sends_what_waits_and_itself() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        for name in ["a.txt", "b.txt", "c.txt"] {
            ann.queue_shared_file(id, name, b"waited").unwrap();
        }
        ann.shared_save_file(id, "now.txt", b"saved now").unwrap();
        let mut names: Vec<_> = ann.shared_things(id).unwrap().into_iter().map(|t| t.name).collect();
        names.sort();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt", "now.txt", "plan.txt"]);
    });
}

// Saved with no connection: in the space's list at once, over the list as it
// was, marked, and open to read; after a restart too; and sent once it is back
#[test]
fn a_save_with_no_connection_shows_at_once_and_after_a_restart() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        let into = |d: &Device| d.set_setting("space", &json!(id)).unwrap();
        let list = |d: &Device| {
            let mut l: Vec<_> = d.things().unwrap().into_iter().map(|t| (t.name, t.unsent)).collect();
            l.sort();
            l
        };
        let is = |l: &[(&str, bool)]| l.iter().map(|(n, u)| (n.to_string(), *u)).collect::<Vec<_>>();
        let until = |d: &Device, what: &[(&str, bool)]| {
            let began = std::time::Instant::now();
            while list(d) != is(what) {
                assert!(began.elapsed() < std::time::Duration::from_secs(20), "{:?}", list(d));
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        };
        let text = |d: &Device, name: &str| d.space_view(name, d.things().unwrap().iter().find(|t| t.name == name).unwrap().namespace.as_deref()).unwrap().text;
        into(&ann);
        let spaces = |d: &Device| d.org(&Org::Spaces).unwrap();
        let known = spaces(&ann);
        assert_eq!((known["spaces"].as_array().map(Vec::len), known["current"].as_str()), (Some(2), Some(id)));
        assert_eq!(list(&ann), is(&[("plan.txt", false)]));

        cut.store(true, SeqCst);
        ann.shared_save_file(id, "trip/tickets.txt", b"two tickets").unwrap();
        let with = [("plan.txt", false), ("trip/tickets.txt", true)];
        assert_eq!(list(&ann), is(&with));
        assert_eq!(text(&ann, "trip/tickets.txt").as_deref(), Some("two tickets"));

        // neither the list nor what waits is to be read off the disk
        let on_disk: Vec<_> = files_under(ann.storage_dir().parent().unwrap()).into_iter().filter(|p| p.to_string_lossy().contains("shared")).collect();
        assert!(on_disk.iter().any(|p| p.to_string_lossy().contains("shared/lists")));
        for p in on_disk {
            let bytes = std::fs::read(&p).unwrap();
            for word in ["tickets", "plan.txt"] {
                assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word} in {}", p.display());
            }
        }

        // locked, nothing of it is shown
        ann.lock(commonty_app_core::lock::Why::Asked);
        assert!(ann.things().is_err());
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!(spaces(&ann), known, "the space is there to open");
        assert_eq!(list(&ann), is(&with));
        assert_eq!(text(&ann, "trip/tickets.txt").as_deref(), Some("two tickets"));

        // back: the boxes are reached again, as the unlock's sync does it
        cut.store(false, SeqCst);
        ann.with_client_mut(|c| {
            ann.net.connect(c);
            Ok(())
        })
        .unwrap();
        ann.shared_save_file(id, "after.txt", b"after").unwrap();
        until(&ann, &[("after.txt", false), ("plan.txt", false), ("trip/tickets.txt", false)]);
    });
}

// A save made with no connection, whose file was meanwhile renamed to `now`, or
// deleted if that is none; `then` has the device with the save held
type Held<'a> = &'a dyn Fn(&Device, &str, serde_json::Value);
fn a_save_whose_file_is_lost(now: Option<&str>, then: Held<'_>) {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.shared_save_file(id, "trip/plan.txt", b"as it was").unwrap();
        let thing = ann.things().unwrap().into_iter().find(|t| t.name == "trip/plan.txt" && !t.unsent).unwrap().namespace.unwrap();
        // read here with it, as the screen does
        within("the list has it", || ann.space_things(id).unwrap().iter().any(|t| t.name == "trip/plan.txt" && !t.unsent));

        cut.store(true, SeqCst);
        ann.shared_save_file(id, "trip/plan.txt", b"changed offline").unwrap();
        ann.shared_save_file(id, "trip/plan.txt", b"changed twice").unwrap();
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]), "its file is there, as far as is known");

        // back, and before anything is sent the file is lost to somebody else
        cut.store(false, SeqCst);
        reached(&ann);
        let of = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing };
        ann.with_shared(of, true, |c| {
            match now {
                Some(to) => c.rename("trip/plan.txt", to)?,
                None => c.remove("trip/plan.txt")?,
            }
            c.commit().map(|_| ())
        })
        .unwrap();
        // another file saved now is held up by none of it
        ann.shared_save_file(id, "after.txt", b"after").unwrap();
        let waits = ann.uploads().unwrap()["waits"].clone();
        assert_eq!(waits.as_array().map(Vec::len), Some(1), "one, however often it was saved: {waits}");
        let w = &waits[0];
        // in Trash is deleted, not another name
        let now = now.filter(|n| !n.starts_with(".commonty/trash/"));
        assert_eq!((&w["space"], &w["name"], &w["now"]), (&json!(id), &json!("trip/plan.txt"), &json!(now)));
        let there = there(&ann, id);
        assert!(there.iter().any(|n| n == "after.txt"), "{there:?}");
        assert!(!there.iter().any(|n| n.starts_with("trip/plan.txt")), "nothing written unasked: {there:?}");

        // restarted, with no connection: it is there still, and to be read
        cut.store(true, SeqCst);
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!(ann.uploads().unwrap()["waits"], waits);
        let t = ann.things().unwrap().into_iter().find(|t| t.name == "trip/plan.txt" && t.unsent).unwrap();
        assert_eq!(ann.space_view(&t.name, t.namespace.as_deref()).unwrap().text.as_deref(), Some("changed twice"));
        cut.store(false, SeqCst);
        reached(&ann);
        then(&ann, id, waits[0]["id"].clone());
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]));
        // answered twice, by two windows: nothing more
        place(&ann, &waits[0]["id"], "none").unwrap();
    });
}

fn place(d: &Device, id: &serde_json::Value, to: &str) -> Result<serde_json::Value, String> {
    d.files(&serde_json::from_value(json!({ "do": "place", "id": id, "to": to })).unwrap())
}

// the boxes are reached again, as the unlock's sync does it
fn reached(d: &Device) {
    d.with_client_mut(|c| {
        d.net.connect(c);
        Ok(())
    })
    .unwrap();
}

fn within(what: &str, f: impl Fn() -> bool) {
    let began = std::time::Instant::now();
    while !f() {
        assert!(began.elapsed() < std::time::Duration::from_secs(20), "{what}");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}

// the names on the boxes
fn there(d: &Device, id: &str) -> Vec<String> {
    let mut l: Vec<_> = d.shared_things(id).unwrap().into_iter().map(|t| t.name).collect();
    l.sort();
    l
}

fn reads(d: &Device, id: &str, name: &str) -> Option<String> {
    let t = d.shared_things(id).unwrap().into_iter().find(|t| t.name == name)?;
    d.shared_view(name, t.namespace.as_deref()).unwrap().text
}

#[test]
fn a_save_whose_file_is_in_trash_by_now_waits_for_the_person() {
    a_save_whose_file_is_lost(Some(".commonty/trash/1798302000/trip/plan.txt"), &|ann, id, held| {
        place(ann, &held, "again").unwrap();
        within("saved there again", || reads(ann, id, "trip/plan.txt").as_deref() == Some("changed twice"));
        within("and the deleted one stays in Trash", || { let _ = ann.space_things(id); ann.space_binned(id).unwrap().as_array().map(Vec::len) == Some(1) });
    });
}

#[test]
fn a_save_whose_file_was_deleted_meanwhile_waits_for_the_person() {
    a_save_whose_file_is_lost(None, &|ann, id, held| {
        assert!(place(ann, &held, "now").is_err(), "it has no other name");
        assert_eq!(ann.uploads().unwrap()["waits"][0]["id"], held, "it waits still");
        place(ann, &held, "again").unwrap();
        within("saved there again, as saved last", || reads(ann, id, "trip/plan.txt").as_deref() == Some("changed twice"));
        assert_eq!(there(ann, id), ["after.txt", "plan.txt", "trip/plan.txt"]);
    });
    a_save_whose_file_is_lost(None, &|ann, id, held| {
        ann.save_file("plan.txt", b"my own").unwrap();
        place(ann, &held, "mine").unwrap();
        let mine = |name: &str| ann.with_client(|c| c.get(name).map_err(|e| e.to_string())).unwrap();
        assert_eq!((mine("plan.txt"), mine("plan (2).txt")), (b"my own".to_vec(), b"changed twice".to_vec()));
        assert_eq!(there(ann, id), ["after.txt", "plan.txt"]);
    });
    a_save_whose_file_is_lost(None, &|ann, id, held| {
        place(ann, &held, "none").unwrap();
        ann.shared_save_file(id, "last.txt", b"last").unwrap();
        assert_eq!(there(ann, id), ["after.txt", "last.txt", "plan.txt"]);
        assert!(!ann.things().unwrap().iter().any(|t| t.unsent), "nothing of it is left");
    });
}

#[test]
fn a_save_whose_file_was_renamed_meanwhile_waits_for_the_person() {
    a_save_whose_file_is_lost(Some("trip/route.txt"), &|ann, id, held| {
        assert_eq!(reads(ann, id, "trip/route.txt").as_deref(), Some("as it was"));
        place(ann, &held, "now").unwrap();
        within("a new version of the renamed one", || reads(ann, id, "trip/route.txt").as_deref() == Some("changed twice"));
        assert_eq!(there(ann, id), ["after.txt", "plan.txt", "trip/route.txt"]);
    });
    a_save_whose_file_is_lost(Some("trip/route.txt"), &|ann, id, held| {
        place(ann, &held, "again").unwrap();
        within("beside the renamed one", || reads(ann, id, "trip/plan.txt").as_deref() == Some("changed twice"));
        assert_eq!(reads(ann, id, "trip/route.txt").as_deref(), Some("as it was"));
    });
}

// Renamed with no connection: shown so at once, to open and to save, there
// after a restart, and on the boxes once they are reached, with what was saved
// before it and after it in the one file
#[test]
fn a_rename_with_no_connection_shows_at_once_and_is_sent_with_what_is_saved() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        for (n, t) in [("trip/a.txt", "a"), ("trip/day/b.txt", "b"), ("tour.txt", "c")] { ann.shared_save_file(id, n, t.as_bytes()).unwrap(); }
        within("the list has them", || ann.space_things(id).unwrap().iter().filter(|t| !t.unsent).count() == 4);
        let thing = |d: &Device, name: &str| d.things().unwrap().into_iter().find(|t| t.name == name).unwrap_or_else(|| panic!("no {name}")).namespace;
        let name = |d: &Device, l: &[(&str, &str, &str)]| {
            let names: Vec<_> = l.iter().map(|(of, from, to)| json!({ "thing": thing(d, of), "from": from, "to": to })).collect();
            d.files(&serde_json::from_value(json!({ "do": "name", "space": id, "names": names })).unwrap())
        };
        let shown = |d: &Device| { let mut l: Vec<_> = d.things().unwrap().into_iter().map(|t| t.name).collect(); l.sort(); l };
        let text = |d: &Device, n: &str| d.space_view(n, thing(d, n).as_deref()).unwrap().text;

        cut.store(true, SeqCst);
        ann.shared_save_file(id, "trip/a.txt", b"before").unwrap();
        ann.shared_save_file(id, "trip/new.txt", b"new").unwrap();
        name(&ann, &[("trip/a.txt", "trip/", "journey")]).unwrap();
        name(&ann, &[("journey/a.txt", "journey/a.txt", "journey/plan.txt"), ("plan.txt", "plan.txt", "notes.txt")]).unwrap();
        // within its folder it moves, a taken name gets a number
        assert_eq!(name(&ann, &[("journey/day/b.txt", "journey/day/b.txt", "journey/plan.txt")]).unwrap()["names"], json!(["journey/plan (2).txt"]));
        // from one shared folder to another it is not moved, nor out of the space's names
        for bad in ["tour/b.txt", "b.txt", "journey/../x", "journey//x"] { assert!(name(&ann, &[("journey/plan (2).txt", "journey/plan (2).txt", bad)]).is_err(), "{bad}"); }
        // there it would be gone from Files, as an app's
        assert!(name(&ann, &[("journey/plan (2).txt", "journey/", ".commonty")]).is_err());
        assert!(ann.files(&serde_json::from_value(json!({ "do": "name", "space": "00".repeat(32), "names": [] })).unwrap()).is_err(), "another space than the one shown");
        ann.shared_save_file(id, "journey/plan.txt", b"after").unwrap();
        let now = ["journey/new.txt", "journey/plan (2).txt", "journey/plan.txt", "notes.txt", "tour.txt"];
        assert_eq!(shown(&ann), now);
        assert_eq!(text(&ann, "journey/plan.txt").as_deref(), Some("after"));
        for p in files_under(ann.storage_dir().parent().unwrap()).into_iter().filter(|p| p.to_string_lossy().contains("shared")) {
            assert!(!std::fs::read(&p).unwrap().windows(7).any(|w| w == b"journey"), "to be read in {}", p.display());
        }

        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!(shown(&ann), now);
        cut.store(false, SeqCst);
        reached(&ann);
        within("all of it is there", || {
            let went = ann.shared_maintenance();
            assert_eq!(shown(&ann), now, "never the old names again");
            let (boxes, wait) = (there(&ann, id), ann.things().unwrap().into_iter().filter(|t| t.unsent).map(|t| (t.name, t.namespace)).collect::<Vec<_>>());
            println!("there: {boxes:?}, waiting: {wait:?}, {went:?}, {}", ann.uploads().unwrap()["waits"]);
            boxes == now && wait.is_empty()
        });
        assert_eq!((reads(&ann, id, "journey/plan.txt").as_deref(), reads(&ann, id, "journey/plan (2).txt").as_deref(), reads(&ann, id, "journey/new.txt").as_deref()), (Some("after"), Some("b"), Some("new")));
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]), "its own rename asks nothing");
        // with a connection: the same, and nothing of it is left to send
        name(&ann, &[("tour.txt", "tour.txt", "notes.txt")]).unwrap();
        within("sent", || there(&ann, id).iter().any(|n| n == "notes (2).txt"));
        assert_eq!(reads(&ann, id, "notes (2).txt").as_deref(), Some("c"));
    });
}

// Renamed, and then a new file saved under the name it had: two files
#[test]
fn a_new_file_under_the_name_one_was_renamed_from_is_a_file_of_its_own() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        for n in ["trip/a.txt", "top.txt"] { ann.shared_save_file(id, n, b"old").unwrap(); }
        within("the list has them", || ann.space_things(id).unwrap().iter().filter(|t| !t.unsent).count() == 3);
        let name = |from: &str, to: &str| {
            let thing = ann.things().unwrap().into_iter().find(|t| t.name == from).unwrap().namespace;
            ann.files(&serde_json::from_value(json!({ "do": "name", "space": id, "names": [{ "thing": thing, "from": from, "to": to }] })).unwrap()).unwrap();
        };
        cut.store(true, SeqCst);
        name("trip/a.txt", "trip/b.txt");
        name("top.txt", "top2.txt");
        for n in ["trip/a.txt", "top.txt"] {
            ann.shared_save_file(id, n, b"new").unwrap();
            ann.shared_save_file(id, n, b"newer").unwrap();
        }
        let now = ["plan.txt", "top.txt", "top2.txt", "trip/a.txt", "trip/b.txt"];
        let shown = || { let mut l: Vec<_> = ann.things().unwrap().into_iter().map(|t| t.name).collect(); l.sort(); l };
        assert_eq!(shown(), now);
        cut.store(false, SeqCst);
        reached(&ann);
        within("sent", || { let _ = ann.shared_maintenance(); println!("there: {:?}", there(&ann, id)); there(&ann, id) == now && !ann.things().unwrap().iter().any(|t| t.unsent) });
        for (n, text) in [("trip/a.txt", "newer"), ("trip/b.txt", "old"), ("top.txt", "newer"), ("top2.txt", "old")] {
            assert_eq!(reads(&ann, id, n).as_deref(), Some(text), "{n}");
        }
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]));
    });
}

// Deleted with no connection: in the space's Trash at once, there after a
// restart, for everyone once the boxes are reached, and back again. No byte of
// it is gone
#[test]
fn what_is_deleted_in_a_space_is_in_its_trash_and_comes_back() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        for n in ["trip/a.txt", "trip/day/b.txt", "top.txt"] { ann.shared_save_file(id, n, n.as_bytes()).unwrap(); }
        within("the list has them", || ann.space_things(id).unwrap().iter().filter(|t| !t.unsent).count() == 4);
        let ask = |d: &Device, a: serde_json::Value| d.files(&serde_json::from_value(a).unwrap());
        let thing = |d: &Device, n: &str| d.things().unwrap().into_iter().find(|t| t.name.starts_with(n)).unwrap().namespace;
        let bin = |d: &Device, n: &str| ask(d, json!({ "do": "bin", "space": id, "items": [{ "thing": thing(d, n), "name": n }] })).unwrap()["undo"].clone();
        let shown = |d: &Device| { let mut l: Vec<_> = d.things().unwrap().into_iter().map(|t| t.name).collect(); l.sort(); l };
        let trash = |d: &Device| { let mut l: Vec<_> = ask(d, json!({ "do": "trash" })).unwrap().as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap().to_string()).collect(); l.sort(); l };
        assert!(trash(&ann).is_empty());

        cut.store(true, SeqCst);
        ann.shared_save_file(id, "trip/never.txt", b"never sent before").unwrap();
        let undo = bin(&ann, "trip/");
        bin(&ann, "top.txt");
        assert_eq!((shown(&ann), trash(&ann)), (vec!["plan.txt".to_string()], vec!["top.txt".into(), "trip/a.txt".into(), "trip/day/b.txt".into(), "trip/never.txt".into()]));
        // a new one of its name is another file
        ann.shared_save_file(id, "top.txt", b"a new one").unwrap();
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!((shown(&ann), trash(&ann).len()), (vec!["plan.txt".to_string(), "top.txt".into()], 4));

        cut.store(false, SeqCst);
        reached(&ann);
        within("sent", || { let _ = ann.shared_maintenance(); there(&ann, id) == ["plan.txt", "top.txt"] && ask(&ann, json!({ "do": "trash" })).unwrap().as_array().unwrap().iter().all(|t| t["unsent"] == false) });
        assert_eq!(trash(&ann), ["top.txt", "trip/a.txt", "trip/day/b.txt", "trip/never.txt"]);
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]), "its own delete asks nothing");

        // the folder back, into one that is there again by now
        ann.shared_save_file(id, "trip/a.txt", b"somebody's").unwrap();
        within("there", || there(&ann, id).iter().any(|n| n == "trip/a.txt"));
        ask(&ann, undo.clone()).unwrap();
        let now = ["plan.txt", "top.txt", "trip/a (2).txt", "trip/a.txt", "trip/day/b.txt", "trip/never.txt"];
        within("back", || { let _ = ann.shared_maintenance(); println!("back: {:?}", there(&ann, id)); there(&ann, id) == now });
        within("shown", || shown(&ann) == now);
        for (n, t) in [("trip/a.txt", "somebody's"), ("trip/a (2).txt", "trip/a.txt"), ("trip/never.txt", "never sent before"), ("top.txt", "a new one")] { assert_eq!(reads(&ann, id, n).as_deref(), Some(t), "{n}"); }
        assert!(ask(&ann, undo).is_err(), "not twice");
        // one file, whose name is taken by now, a number
        let t = ask(&ann, json!({ "do": "trash" })).unwrap()[0].clone();
        assert_eq!(ask(&ann, json!({ "do": "unbin", "space": id, "items": [{ "thing": t["thing"], "name": t["bin"] }] })).unwrap()["names"], json!(["top (2).txt"]));
        within("back too", || { let _ = ann.shared_maintenance(); reads(&ann, id, "top (2).txt").as_deref() == Some("top.txt") });
        assert!(trash(&ann).is_empty());
        // only what is in Trash comes back from it, and only what is there goes
        for bad in [json!({ "do": "unbin", "space": id, "items": [{ "thing": thing(&ann, "plan.txt"), "name": "plan.txt" }] }), json!({ "do": "bin", "space": id, "items": [{ "thing": thing(&ann, "plan.txt"), "name": "no.txt" }] }),
            // the apps' own, and what is in Trash already
            json!({ "do": "bin", "space": id, "items": [{ "thing": thing(&ann, "plan.txt"), "name": ".commonty/" }] }),
            json!({ "do": "bin", "space": "00".repeat(32), "items": [] })] { assert!(ask(&ann, bad.clone()).is_err(), "{bad}"); }
    });
}

// Somebody else took the name, or the file, before the rename came
// From one shared folder of a space to another, out of one, and into one
#[test]
fn a_file_goes_from_one_shared_folder_to_another_and_back() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        for n in ["trip/a.txt", "trip/day/b.txt", "home/a.txt", "home/x/y.txt"] { ann.shared_save_file(id, n, n.as_bytes()).unwrap(); }
        let shown = |d: &Device| { let mut l: Vec<_> = d.space_things(id).unwrap().into_iter().map(|t| t.name).collect(); l.sort(); l };
        within("the list is here", || shown(&ann).len() == 5 && ann.space_things(id).unwrap().iter().all(|t| !t.unsent));
        let ask = |d: &Device, a: serde_json::Value| d.files(&serde_json::from_value(a).unwrap());
        let thing = |d: &Device, n: &str| d.space_things(id).unwrap().into_iter().find(|t| t.name.starts_with(n)).unwrap().namespace;
        let go = |d: &Device, what: &str, n: &str, into: &str| ask(d, json!({ "do": what, "space": id, "items": [{ "thing": thing(d, n), "name": n }], "to": id, "into": into }));
        assert_eq!(go(&ann, "acrossReaders", "trip/a.txt", "home/x").unwrap()["to"], json!([{ "name": "home", "readers": ["ann"], "change": ["ann"] }]));
        cut.store(true, SeqCst);
        go(&ann, "across", "trip/a.txt", "home").unwrap();
        go(&ann, "across", "home/x/", "").unwrap();
        go(&ann, "across", "plan.txt", "home").unwrap();
        let moved = ["home/a (2).txt", "home/a.txt", "home/plan.txt", "trip/day/b.txt", "x/y.txt"];
        assert_eq!(shown(&ann), moved);
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!(shown(&ann), moved);
        cut.store(false, SeqCst);
        reached(&ann);
        let done = |d: &Device| files_under(&d.dir.join("shared/across")).is_empty();
        within("sent", || { let _ = ann.shared_maintenance(); there(&ann, id) == moved && done(&ann) });
        assert_eq!((reads(&ann, id, "home/a (2).txt").as_deref(), reads(&ann, id, "home/a.txt").as_deref()), (Some("trip/a.txt"), Some("home/a.txt")));
        // each of its own shared item: who reads it is who reads that folder
        assert!(thing(&ann, "home/a (2).txt") == thing(&ann, "home/a.txt") && thing(&ann, "x/y.txt") != thing(&ann, "home/a.txt"));

        let undo = go(&ann, "across", "trip/day/", "home").unwrap()["undo"].clone();
        within("went", || { let _ = ann.shared_maintenance(); there(&ann, id).contains(&"home/day/b.txt".to_string()) && done(&ann) });
        ask(&ann, undo).unwrap();
        within("came back", || { let _ = ann.shared_maintenance(); there(&ann, id) == moved });
        for (n, into) in [("trip/day/", "trip"), ("trip/day/", "gone"), ("home/", ""), ("home/", "home/x"), ("trip/", ".commonty")] { assert!(go(&ann, "across", n, into).is_err(), "{n} {into}"); }
    });
}

// Asked for with no connection it shows at once in both, stands over a
// restart, and is sent: the copy first, then the original to its Trash
#[test]
fn a_file_goes_from_one_space_to_another_and_back() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        let found: Org = serde_json::from_value(json!({ "do": "found", "name": "beta", "kind": "work" })).unwrap();
        let to = ann.org(&found).unwrap()["id"].as_str().unwrap().to_string();
        ann.set_setting("space", &json!(id)).unwrap();
        for n in ["trip/a.txt", "trip/day/b.txt", "trip/c.txt", "top.txt"] { ann.shared_save_file(id, n, n.as_bytes()).unwrap(); }
        ann.shared_save_file(&to, "trip/theirs.txt", b"theirs").unwrap();
        let shown = |d: &Device, r: &str| { let mut l: Vec<_> = d.space_things(r).unwrap().into_iter().map(|t| t.name).collect(); l.sort(); l };
        within("both lists are here", || shown(&ann, id).len() == 5 && shown(&ann, &to).len() == 1 && ann.space_things(id).unwrap().iter().all(|t| !t.unsent));
        let ask = |d: &Device, a: serde_json::Value| d.files(&serde_json::from_value(a).unwrap());
        let items = |d: &Device, n: &str| json!([{ "thing": d.space_things(id).unwrap().into_iter().find(|t| t.name.starts_with(n)).unwrap().namespace, "name": n }]);
        let readers = |d: &Device| ask(d, json!({ "do": "acrossReaders", "space": id, "items": items(d, "trip/"), "to": to }));
        // never into the folder of that name, which others may read
        assert_eq!(readers(&ann).unwrap()["to"], json!([{ "name": "trip (2)", "readers": ["ann"], "change": ["ann"] }]));

        cut.store(true, SeqCst);
        assert_eq!(readers(&ann).unwrap()["unknown"], true, "said, not guessed");
        ann.shared_save_file(id, "trip/a.txt", b"changed offline").unwrap();
        ask(&ann, json!({ "do": "across", "space": id, "items": items(&ann, "trip/"), "to": to })).unwrap();
        let moved = ["trip (2)/a.txt", "trip (2)/c.txt", "trip (2)/day/b.txt", "trip/theirs.txt"];
        assert_eq!((shown(&ann, id), shown(&ann, &to)), (vec!["plan.txt".to_string(), "top.txt".into()], moved.map(String::from).to_vec()));
        assert_eq!(ann.space_things(&to).unwrap().iter().filter(|t| t.unsent).count(), 3);
        // taken back before it went, it never left
        let undo = ask(&ann, json!({ "do": "across", "space": id, "items": items(&ann, "top.txt"), "to": to })).unwrap()["undo"].clone();
        ask(&ann, undo.clone()).unwrap();
        assert!(ask(&ann, undo).is_err(), "not twice");
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!((shown(&ann, id), shown(&ann, &to)), (vec!["plan.txt".to_string(), "top.txt".into()], moved.map(String::from).to_vec()));

        cut.store(false, SeqCst);
        reached(&ann);
        within("sent", || { let _ = ann.shared_maintenance(); there(&ann, &to) == moved && there(&ann, id) == ["plan.txt", "top.txt"] });
        ann.set_setting("space", &json!(to)).unwrap();
        assert_eq!(reads(&ann, &to, "trip (2)/a.txt").as_deref(), Some("changed offline"));
        ann.set_setting("space", &json!(id)).unwrap();
        within("its Trash has them", || ask(&ann, json!({ "do": "trash" })).unwrap().as_array().unwrap().len() == 3);

        // one that went comes back, and its copy goes
        let undo = ask(&ann, json!({ "do": "across", "space": id, "items": items(&ann, "top.txt"), "to": to })).unwrap()["undo"].clone();
        within("went", || { let _ = ann.shared_maintenance(); there(&ann, &to).contains(&"top.txt".to_string()) && !there(&ann, id).contains(&"top.txt".to_string()) && files_under(&ann.dir.join("shared/across")).is_empty() });
        ask(&ann, undo).unwrap();
        within("came back", || { let _ = ann.shared_maintenance(); there(&ann, &to) == moved && there(&ann, id) == ["plan.txt", "top.txt"] });

        // changed there after it was copied: it is in both, and that is said
        let thing = ann.space_things(id).unwrap().into_iter().find(|t| t.name == "plan.txt").unwrap().namespace.unwrap();
        ann.space_across_between(&to, &thing, "plan.txt", &|| {
            let of = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing: thing.clone() };
            ann.with_shared(of, true, |c| { c.put("plan.txt", b"changed by somebody", 1)?; c.commit()?; Ok(()) }).unwrap();
        });
        within("in both", || { let _ = ann.shared_maintenance(); there(&ann, &to).contains(&"plan.txt".to_string()) && ann.uploads().unwrap()["stays"] == json!(["plan.txt was changed meanwhile: it is in both places"]) });
        assert_eq!(reads(&ann, id, "plan.txt").as_deref(), Some("changed by somebody"));

        let top = items(&ann, "top.txt");
        for bad in [json!({ "do": "across", "space": id, "items": top, "to": id }), json!({ "do": "across", "space": to, "items": top, "to": id }),
            json!({ "do": "across", "space": id, "items": [{ "thing": thing, "name": "gone.txt" }], "to": to }),
            json!({ "do": "acrossBack", "ids": ["../x"] })] { assert!(ask(&ann, bad.clone()).is_err(), "{bad}"); }
    });
}

#[test]
fn a_rename_that_comes_second_takes_nobodys_file() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        for (n, t) in [("trip/a.txt", "a"), ("trip/b.txt", "b")] { ann.shared_save_file(id, n, t.as_bytes()).unwrap(); }
        within("the list has them", || ann.space_things(id).unwrap().iter().filter(|t| !t.unsent).count() == 3);
        let thing = ann.things().unwrap().into_iter().find(|t| t.name == "trip/a.txt").unwrap().namespace.unwrap();
        let name = |from: &str, to: &str| ann.files(&serde_json::from_value(json!({ "do": "name", "space": id, "names": [{ "thing": thing, "from": from, "to": to }] })).unwrap()).unwrap();
        // changed by somebody else, while this device has the list from before
        let lists = ann.storage_dir().parent().unwrap().join("shared/lists");
        let before: Vec<_> = files_under(&lists).into_iter().map(|p| (std::fs::read(&p).unwrap(), p)).collect();
        let of = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing: thing.clone() };
        ann.with_shared(of, true, |c| {
            c.put("trip/x.txt", b"theirs", 5)?;
            c.remove("trip/b.txt")?;
            c.commit().map(|_| ())
        })
        .unwrap();
        cut.store(true, SeqCst);
        for (bytes, p) in before { std::fs::write(p, bytes).unwrap(); }
        name("trip/a.txt", "trip/x.txt");
        name("trip/x.txt", "trip/y.txt");
        name("trip/b.txt", "trip/z.txt");
        cut.store(false, SeqCst);
        reached(&ann);
        within("sent", || {
            let _ = ann.shared_maintenance();
            let now = there(&ann, id);
            println!("there: {now:?}");
            now == ["plan.txt", "trip/x.txt", "trip/y.txt"]
        });
        assert_eq!((reads(&ann, id, "trip/x.txt").as_deref(), reads(&ann, id, "trip/y.txt").as_deref()), (Some("theirs"), Some("a")));
    });
}

// The file is there and nobody touched it: saved over with no connection it
// is one file with what was saved last, and no copy beside it
#[test]
fn a_save_over_a_file_with_no_connection_is_its_next_version() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.things().unwrap();
        cut.store(true, SeqCst);
        for (name, text) in [("plan.txt", "one"), ("plan.txt", "two"), ("new.txt", "one"), ("new.txt", "two")] {
            ann.shared_save_file(id, name, text.as_bytes()).unwrap();
        }
        cut.store(false, SeqCst);
        reached(&ann);
        // in the one turn, each after the one it was saved over
        ann.shared_save_file(id, "after.txt", b"after").unwrap();
        within("all of it is sent, with nothing more to set it going", || !ann.things().unwrap().iter().any(|t| t.unsent));
        assert_eq!(there(&ann, id), ["after.txt", "new.txt", "plan.txt"]);
        assert_eq!((reads(&ann, id, "plan.txt").as_deref(), reads(&ann, id, "new.txt").as_deref()), (Some("two"), Some("two")));
    });
}

// Who may no longer change the file is told that it keeps its name, once, and
// nothing is tried for ever
#[test]
fn a_rename_the_space_refuses_is_said_and_let_go() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, _| {
        ann.set_setting("space", &json!(id)).unwrap();
        let t = ann.things().unwrap().remove(0);
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value::<Org>(a).unwrap());
        david_too(&ann, id);
        let _ = org(json!({ "do": "leave", "id": id }));
        ann.files(&serde_json::from_value(json!({ "do": "name", "space": id, "names": [{ "thing": t.namespace, "from": t.name, "to": "other.txt" }] })).unwrap()).unwrap();
        within("said", || {
            let _ = ann.shared_maintenance();
            ann.uploads().unwrap()["unnamed"] == json!([t.name])
        });
        assert!(ann.uploads().unwrap()["unnamed"].is_null(), "once");
        let kept = files_under(ann.storage_dir().parent().unwrap()).into_iter().filter(|p| p.to_string_lossy().contains("shared/names/")).count();
        assert_eq!(kept, 0, "nothing is kept of it");
    });
}

// Out of the organisation, its space's list goes from the device; while no
// one can be asked, it stays
#[test]
fn the_list_of_a_space_goes_with_the_membership() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        assert_eq!(ann.things().unwrap().len(), 1);
        let lists = || files_under(ann.storage_dir().parent().unwrap()).into_iter().filter(|p| p.ends_with(format!("shared/lists/{id}.sealed"))).count();
        assert_eq!(lists(), 1);
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value::<Org>(a).unwrap());
        david_too(&ann, id);
        // made, though what is shown of it after is refused to one who left
        let _ = org(json!({ "do": "leave", "id": id }));
        assert_eq!(org(json!({ "do": "spaces" })).unwrap()["spaces"].as_array().map(Vec::len), Some(1), "out of it");
        cut.store(true, SeqCst);
        for _ in 0..5 {
            let _ = ann.things();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert_eq!(lists(), 1, "no answer is not a no");
        cut.store(false, SeqCst);
        let began = std::time::Instant::now();
        while lists() > 0 {
            assert!(began.elapsed() < std::time::Duration::from_secs(20), "the list stayed");
            let _ = ann.things();
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(ann.things().is_err());
    });
}

// A sent file that was opened here opens with no connection, after a restart
// too, as the space's list has it; one never opened here does not, and nothing
// of it is to be read off the disk
#[test]
fn a_shared_file_opened_here_opens_with_no_connection() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.shared_save_file(id, "secret.txt", b"never opened").unwrap();
        ann.shared_save_file(id, "other.txt", b"opened, then changed").unwrap();
        let of = |d: &Device, name: &str| d.things().unwrap().into_iter().find(|t| t.name == name).unwrap().namespace.unwrap();
        let text = |d: &Device, name: &str| d.space_view(name, Some(&of(d, name))).map(|v| v.text.unwrap());
        within("the list has them", || ann.things().unwrap().len() == 3);
        assert_eq!(text(&ann, "plan.txt").unwrap(), "the plan");
        assert_eq!(text(&ann, "other.txt").unwrap(), "opened, then changed");
        assert_eq!(copies(&ann), 2);
        for p in files_under(ann.storage_dir().parent().unwrap()).into_iter().filter(|p| p.to_string_lossy().contains("shared/opened")) {
            let (name, bytes) = (p.file_name().unwrap().to_string_lossy().into_owned(), std::fs::read(&p).unwrap());
            for word in ["the plan", "plan.txt"] {
                assert!(!name.contains(word) && !bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word} in {}", p.display());
            }
        }

        cut.store(true, SeqCst);
        assert_eq!(text(&ann, "plan.txt").unwrap(), "the plan");
        assert!(text(&ann, "secret.txt").is_err(), "only what was opened");
        let plan = of(&ann, "plan.txt");
        ann.lock(commonty_app_core::lock::Why::Asked);
        assert!(ann.space_view("plan.txt", Some(&plan)).is_err(), "locked");
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        assert_eq!(text(&ann, "plan.txt").unwrap(), "the plan");

        // changed there: once the list is read again, the old one is gone from
        // here, and is not shown for the new one
        cut.store(false, SeqCst);
        reached(&ann);
        ann.shared_save_file(id, "other.txt", b"changed").unwrap();
        within("the changed one goes", || { let _ = ann.things(); copies(&ann) == 1 });
        cut.store(true, SeqCst);
        assert!(text(&ann, "other.txt").is_err());
        assert_eq!(text(&ann, "plan.txt").unwrap(), "the plan");
    });
}

// Kept here and never opened: a file and a folder of a space come by
// themselves, with what is added to the folder and under a new name, and open
// with no connection after a restart. Out of the space, they go
#[test]
fn a_shared_file_kept_here_opens_though_it_never_was() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.shared_save_file(id, "lake/a.txt", b"the lake").unwrap();
        ann.shared_save_file(id, "other.txt", b"not kept").unwrap();
        let of = |d: &Device, name: &str| d.things().unwrap().into_iter().find(|t| t.name == name).unwrap().namespace.unwrap();
        let text = |d: &Device, name: &str| d.space_view(name, Some(&of(d, name))).map(|v| v.text.unwrap());
        within("the list has them", || ann.things().unwrap().len() == 3);
        let plan = format!("//{id}/{}/plan.txt", of(&ann, "plan.txt"));
        let kept = json!([{ "app": "files", "id": plan, "title": "plan.txt" }, { "app": "files", "id": format!("//{id}//lake/"), "title": "lake" }]);
        let none = json!([{ "app": "files", "id": format!("//{id}//sea/"), "title": "sea" }]);
        assert!(ann.here(&json!({ "do": "keep", "things": none })).is_err(), "no such folder");
        let size = ann.here(&json!({ "do": "size", "things": kept })).unwrap();
        assert_eq!((size["bytes"].as_u64(), size["have"].as_u64(), copies(&ann)), (Some(16), Some(0), 0));
        ann.here(&json!({ "do": "keep", "things": kept })).unwrap();
        let has = |d: &Device, i: usize, files: u64, bytes: u64| {
            let l = d.here(&json!({ "do": "list" })).unwrap();
            let t = &l["things"][i];
            (t["files"].as_u64(), t["bytes"].as_u64(), t["have"].as_u64()) == (Some(files), Some(bytes), Some(bytes))
        };
        within("both are here", || has(&ann, 0, 1, 8) && has(&ann, 1, 1, 8));
        assert_eq!(copies(&ann), 2, "and nothing else");

        ann.shared_save_file(id, "lake/b.txt", b"more").unwrap();
        within("what is new in the folder follows", || { let _ = ann.things(); has(&ann, 1, 2, 12) });
        ann.files(&serde_json::from_value(json!({ "do": "name", "space": id, "names": [{ "thing": of(&ann, "plan.txt"), "from": "plan.txt", "to": "moved.txt" }] })).unwrap()).unwrap();
        // by the sending alone: no reading of the space comes to its help
        within("it is kept under its new name", || {
            let _ = ann.shared_maintenance();
            has(&ann, 0, 1, 8) && ann.here(&json!({ "do": "list" })).unwrap()["things"][0]["id"].as_str().unwrap().ends_with("/moved.txt")
        });

        cut.store(true, SeqCst);
        drop(ann);
        let ann = start();
        ann.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
        for (name, is) in [("moved.txt", "the plan"), ("lake/a.txt", "the lake"), ("lake/b.txt", "more")] {
            assert_eq!(text(&ann, name).unwrap_or_else(|e| panic!("{name}: {e}")), is, "{name}");
        }
        assert!(text(&ann, "other.txt").is_err(), "not kept, never opened");

        cut.store(false, SeqCst);
        reached(&ann);
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value::<Org>(a).unwrap());
        david_too(&ann, id);
        let _ = org(json!({ "do": "leave", "id": id }));
        within("out of the space, they go", || { let _ = ann.things(); copies(&ann) == 0 });
    });
}

// Taken out of the space: what was opened stays while nobody answers, and is
// off the disk the first time the device hears of it, whatever is on the screen
#[test]
fn an_opened_shared_file_goes_with_the_membership() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        let plan = ann.things().unwrap().remove(0).namespace.unwrap();
        assert!(ann.space_view("plan.txt", Some(&plan)).unwrap().text.is_some());
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value::<Org>(a).unwrap());
        david_too(&ann, id);
        let _ = org(json!({ "do": "leave", "id": id }));
        cut.store(true, SeqCst);
        assert!(ann.space_view("plan.txt", Some(&plan)).unwrap().text.is_some(), "no answer is not a no");
        cut.store(false, SeqCst);
        assert!(ann.space_view("plan.txt", Some(&plan)).is_err());
        assert_eq!(copies(&ann), 0, "gone when it was heard");
        cut.store(true, SeqCst);
        assert!(ann.space_view("plan.txt", Some(&plan)).is_err());
    });
}

fn copies(d: &Device) -> usize {
    files_under(d.storage_dir().parent().unwrap()).into_iter().filter(|p| p.extension().is_some_and(|e| e == "copy") && p.to_string_lossy().contains("shared/opened")).count()
}

fn files_under(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
    let (mut dirs, mut files) = (vec![dir.to_path_buf()], Vec::new());
    while let Some(d) = dirs.pop() {
        for e in std::fs::read_dir(&d).unwrap().map(Result::unwrap) {
            match e.file_type().unwrap().is_dir() {
                true => dirs.push(e.path()),
                false => files.push(e.path()),
            }
        }
    }
    files
}

#[test]
fn a_shared_save_on_boxes_with_a_retention_service() {
    a_shared_save_on(Kind::Retaining);
}

#[test]
fn a_shared_save_on_boxes_without_a_retention_service() {
    a_shared_save_on(Kind::Plain);
}

#[test]
fn a_shared_save_on_boxes_of_0_46() {
    a_shared_save_on(Kind::V046);
}

// what a person gives to a shared space from Files, their own and uploaded:
// all there, whole, nothing written over, and their own files as they were
#[test]
fn files_given_to_a_shared_space_arrive_whole_and_over_nothing() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        let ask = |a: serde_json::Value| ann.files(&serde_json::from_value(a).unwrap());
        let big: Vec<u8> = (0..9_000_000u32).map(|i| (i % 251) as u8).collect();
        ann.save_file("lake/swim.mp4", &big).unwrap();
        ann.save_file("lake/deep/a.txt", b"deep").unwrap();
        for i in 0..8 { ann.save_file(&format!("lake/{i}.txt"), i.to_string().as_bytes()).unwrap(); }
        ann.save_file("plan.txt", b"mine").unwrap();
        // asked first: who reads each, by the name it gets there
        assert_eq!(ask(json!({ "do": "readers", "names": ["lake/", "plan.txt"], "space": id })).unwrap(),
            json!({ "to": [{ "name": "lake", "readers": ["ann"], "change": ["ann"] }, { "name": "plan (2).txt", "readers": ["ann"], "change": ["ann"] }] }));
        assert_eq!(ann.uploads().unwrap()["count"], 0, "asking gives nothing");
        ask(json!({ "do": "share", "names": ["lake/", "plan.txt"], "space": id })).unwrap();
        assert!(ask(json!({ "do": "share", "names": ["none.txt"], "space": id })).is_err());
        let settled = || {
            for _ in 0..600 {
                let v = ann.uploads().unwrap();
                if v["active"] == false && v["giving"] == false { return v; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("still under way: {}", ann.uploads().unwrap());
        };
        assert_eq!(settled()["items"], json!([]));
        let there = || { let mut n: Vec<_> = ann.shared_things(id).unwrap().into_iter().map(|t| (t.name, t.size)).collect(); n.sort(); n };
        let n = |s: &str, l: u64| (s.to_string(), l);
        let mut want = vec![n("lake/deep/a.txt", 4), n("lake/swim.mp4", 9_000_000), n("plan (2).txt", 4), n("plan.txt", 8)];
        want.extend((0..8).map(|i| n(&format!("lake/{i}.txt"), 1)));
        want.sort();
        assert_eq!(there(), want);
        // one folder has one place, however long its first file takes
        let places: std::collections::BTreeSet<_> = ann.shared_things(id).unwrap().into_iter().filter(|t| t.name.starts_with("lake/")).map(|t| t.namespace).collect();
        assert_eq!(places.len(), 1, "{places:?}");
        let film = ann.shared_namespaces(id, commonty_accounts_core::access::Service::Files).unwrap().into_iter().find_map(|ns| ann.with_shared(ns, false, |c| c.get("lake/swim.mp4")).ok()).unwrap();
        assert!(film == big, "the film's bytes");
        assert_eq!(ann.with_client(|c| c.get("plan.txt").map_err(|e| e.to_string())).unwrap(), b"mine");
        // from the computer, while the person looks at the space
        let up = tempfile::tempdir().unwrap();
        std::fs::write(up.path().join("new.txt"), b"new").unwrap();
        ann.set_setting("space", &json!(id)).unwrap();
        ann.upload(vec![up.path().join("new.txt")], "lake", Some(id)).unwrap();
        assert_eq!(settled()["items"], json!([]));
        assert!(there().contains(&n("lake/new.txt", 3)), "{:?}", there());
        // someone who may read one folder, then every file
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value(a).unwrap()).unwrap();
        let readers = || ask(json!({ "do": "readers", "names": ["lake/", "plan.txt"], "space": id })).unwrap()["to"].as_array().unwrap().iter()
            .map(|t| (t["name"].as_str().unwrap().to_string(), t["readers"].clone())).collect::<std::collections::BTreeMap<_, _>>();
        let lake = ann.shared_things(id).unwrap().into_iter().find(|t| t.name.starts_with("lake/")).unwrap().namespace.unwrap();
        org(json!({ "do": "add", "id": id, "username": "david", "rung": "read", "at": { "thing": ["files", lake] }, "pin": "654321" }));
        let r = readers();
        assert_eq!(r["lake"], json!(["ann", "david"]), "{r:?}");
        assert!(r.iter().all(|(n, who)| n == "lake" || *who == json!(["ann"])), "{r:?}");
        let david = hex::encode(ann.fresh_state().unwrap().account_named("david").unwrap());
        org(json!({ "do": "grant", "id": id, "who": { "person": david }, "rung": "read", "at": { "service": "files" }, "pin": "654321" }));
        let r = readers();
        assert!(r.len() == 2 && r.values().all(|who| *who == json!(["ann", "david"])), "{r:?}");
    });
}

// refused for good: its row says why and stays, the others go; tried again it
// says so again, given up nothing of it is left
#[test]
fn what_was_given_to_a_shared_space_says_who_has_it() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        let ask = |a: serde_json::Value| ann.files(&serde_json::from_value(a).unwrap());
        let org = |a: serde_json::Value| ann.org(&serde_json::from_value(a).unwrap()).unwrap();
        for n in ["lake/a.txt", "lake/b.txt", "c.txt"] { ann.save_file(n, n.as_bytes()).unwrap(); }
        ask(json!({ "do": "share", "names": ["lake/", "c.txt"], "space": id })).unwrap();
        let settled = || for i in 0.. {
            let v = ann.uploads().unwrap();
            if v["active"] == false && v["giving"] == false { break; }
            assert!(i < 600, "still under way: {v}");
            std::thread::sleep(std::time::Duration::from_millis(100));
        };
        settled();
        let there = || { let mut n: Vec<_> = ann.shared_things(id).unwrap().into_iter().map(|t| t.name).collect(); n.sort(); n };
        let first = there();
        assert!(["c.txt", "lake/a.txt", "lake/b.txt"].iter().all(|n| first.iter().any(|t| t == n)), "{first:?}");
        // someone who may only open it, then change it too
        let who = |names: serde_json::Value| {
            let all = ann.shared_things(id).unwrap();
            let items: Vec<_> = names.as_array().unwrap().iter().map(|n| n.as_str().unwrap()).map(|n| {
                let at = all.iter().find(|t| t.name == n || n.ends_with('/') && t.name.starts_with(n)).and_then(|t| t.namespace.clone());
                json!({ "thing": at.unwrap(), "name": n })
            }).collect();
            ask(json!({ "do": "who", "items": items, "space": id })).unwrap()
        };
        assert_eq!(who(json!(["lake/"]))["people"], json!([{ "name": "ann", "change": true }]));
        let lake = ann.shared_things(id).unwrap().into_iter().find(|t| t.name.starts_with("lake/")).unwrap().namespace.unwrap();
        let david = hex::encode(ann.fresh_state().unwrap().account_named("david").unwrap());
        org(json!({ "do": "add", "id": id, "username": "david", "rung": "read", "at": { "thing": ["files", lake] }, "pin": "654321" }));
        assert_eq!(who(json!(["lake/"]))["people"], json!([{ "name": "ann", "change": true }, { "name": "david", "change": false }]));
        assert_eq!(who(json!(["c.txt"]))["people"], json!([{ "name": "ann", "change": true }]), "he has the folder alone");
        org(json!({ "do": "grant", "id": id, "who": { "person": david }, "rung": "write", "at": { "service": "files" }, "pin": "654321" }));
        assert_eq!(who(json!(["c.txt"]))["people"], json!([{ "name": "ann", "change": true }, { "name": "david", "change": true }]));
        assert!(ask(json!({ "do": "who", "items": [{ "thing": lake, "name": "c.txt" }], "space": id })).is_err(), "a name alone does not find it elsewhere");
        // what Pages and Projects keep in the space is theirs: not listed, not said, not
        // deleted even when asked by its id, and nothing is put among it
        let kept = [".commonty/pages/o/1", ".commonty/projects/t/1", ".commonty/computers/c/packs/1"];
        let theirs = ann.create_shared_namespace(id, "files").unwrap();
        ann.with_shared(theirs.clone(), true, |c| { for n in kept { c.put(n, b"theirs", 1)?; } c.commit().map(|_| ()) }).unwrap();
        assert!(kept.iter().all(|n| there().iter().any(|t| t == n)), "{:?}", there());
        assert!(ann.space_things(id).unwrap().iter().all(|t| !t.name.starts_with(".commonty/")));
        ann.set_setting("space", &json!(id)).unwrap();
        assert!(ask(json!({ "do": "list" })).unwrap()["things"].as_array().unwrap().iter().all(|t| !t["name"].as_str().unwrap().starts_with(".commonty/")));
        for n in kept.iter().copied().chain([".commonty/", ".commonty/pages/"]) {
            assert!(ask(json!({ "do": "who", "items": [{ "thing": theirs.thing, "name": n }], "space": id })).is_err(), "{n}");
        }
        for n in kept { assert!(ask(json!({ "do": "bin", "items": [{ "thing": theirs.thing, "name": n }], "space": id })).is_err(), "{n}"); }
        assert!(kept.iter().all(|n| there().iter().any(|t| t == n)), "{:?}", there());
        let up = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(up.path().join(".commonty/pages")).unwrap();
        std::fs::write(up.path().join(".commonty/pages/mine.txt"), b"x").unwrap();
        ann.upload(vec![up.path().join(".commonty")], "", Some(id)).unwrap();
        settled();
        assert!(!there().iter().any(|t| t.ends_with("mine.txt")), "{:?}", there());
        // the folder deleted there: gone at once, and in the space after its round
        ask(json!({ "do": "bin", "items": [{ "thing": lake, "name": "lake/" }], "space": id })).unwrap();
        let shown = ask(json!({ "do": "list" })).unwrap();
        assert!(shown["things"].as_array().unwrap().iter().all(|t| !t["name"].as_str().unwrap().starts_with("lake/")), "{shown}");
        ann.shared_maintenance().unwrap();
        assert!(!there().iter().any(|n| n.starts_with("lake/")), "{:?}", there());
        assert!(ann.shared_choices(id).unwrap().iter().all(|c| c["label"] != "lake" && !c["label"].as_str().unwrap().starts_with("Shared item")), "an emptied place is offered to nobody");
        // one's own stay, and the same can be given again
        assert_eq!(ann.with_client(|c| c.get("lake/a.txt").map_err(|e| e.to_string())).unwrap(), b"lake/a.txt");
        ask(json!({ "do": "share", "names": ["lake/"], "space": id })).unwrap();
        settled();
        assert!(there().contains(&"lake/a.txt".to_string()), "{:?}", there());
    });
}

#[test]
fn a_file_two_people_changed_is_kept_twice_under_names_a_person_reads() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        ann.shared_save_file(id, "plan.txt", b"another's").unwrap();
        let at = ann.shared_things(id).unwrap().into_iter().find(|t| t.name == "plan.txt").unwrap().namespace.unwrap();
        // two saves that waited, each on what was there before
        for bytes in [b"ann's first".as_slice(), b"ann's second"] { ann.queue_shared_file(id, "plan.txt", bytes).unwrap(); }
        // and what an earlier version of the app left there
        let long = format!("lake.txt.conflict-{}", "0f".repeat(32));
        let namespace = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing: at };
        ann.with_shared(namespace.clone(), true, |c| { c.put(&long, b"older", 1_798_302_000)?; c.commit().map(|_| ()) }).unwrap();
        ann.shared_save_file(id, "other.txt", b"sends what waits").unwrap();
        let things = ann.shared_things(id).unwrap();
        let mut two: Vec<_> = things.iter().filter(|t| t.name.starts_with("plan (")).map(|t| t.name.clone()).collect();
        two.sort_by_key(|n| (n.len(), n.clone()));
        assert_eq!(two.len(), 2, "{things:?}");
        assert!(two.iter().all(|n| n.starts_with("plan (ann's version, ") && n.ends_with(").txt") && !n.contains(':') && n.len() < 50), "{two:?}");
        let read = |n: &str| ann.with_shared(namespace.clone(), false, |c| c.get(n)).unwrap();
        assert_eq!(read("plan.txt"), b"another's", "nobody's bytes give way");
        let mut got: Vec<_> = two.iter().map(|n| read(n)).collect();
        got.sort();
        assert_eq!(got, [b"ann's first".to_vec(), b"ann's second".to_vec()]);
        // the old one is shown readably, and opened by the name it has
        let old = things.iter().find(|t| t.name == long).unwrap();
        let label = old.label.as_deref().unwrap();
        assert!(label.starts_with("lake (ann's version, ") && label.ends_with(").txt"), "{label}");
        // and by the list this device keeps for when there is no connection
        within("the kept list says it too", || ann.space_things(id).unwrap().iter().any(|t| t.name == long && t.label.as_deref() == Some(label)));
        assert!(things.iter().all(|t| t.name == long || t.label.is_none() && !t.name.contains(".conflict-")), "{things:?}");
        assert_eq!(read(&long), b"older");
    });
}

#[test]
fn a_file_a_shared_space_refuses_keeps_its_row_and_holds_up_no_other() {
    a_shared_save_on_then(Kind::Plain, |ann, id| {
        let ask = |a: serde_json::Value| ann.files(&serde_json::from_value(a).unwrap());
        for n in ["a", "b", "c", "d", "e"] { ann.save_file(&format!("{n}.txt"), n.as_bytes()).unwrap(); }
        let settled = |what: &str| {
            for _ in 0..600 {
                let v = ann.uploads().unwrap();
                if v["active"] == false && v["giving"] == false { return v; }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            panic!("{what}: still under way: {}", ann.uploads().unwrap());
        };
        // a space that is not this person's: four refused, more than one round's failures
        let other = "ab".repeat(32);
        assert!(ask(json!({ "do": "readers", "names": ["a.txt"], "space": other })).is_err());
        ask(json!({ "do": "share", "names": ["a.txt", "b.txt", "c.txt", "d.txt"], "space": other })).unwrap();
        ask(json!({ "do": "share", "names": ["e.txt"], "space": id })).unwrap();
        let u = settled("shared");
        let rows: Vec<_> = u["items"].as_array().unwrap().iter().map(|i| (i["name"].as_str().unwrap(), i["state"].as_str().unwrap(), i["why"].as_str().unwrap())).collect();
        let mut names: Vec<_> = rows.iter().map(|r| r.0).collect();
        names.sort();
        assert_eq!(names, ["a.txt", "b.txt", "c.txt", "d.txt"], "{u}");
        assert!(rows.iter().all(|r| r.1 == "failed" && r.2 == "You cannot add files there"), "{u}");
        assert_eq!(u["done"], 1, "{u}");
        assert!(ann.shared_things(id).unwrap().iter().any(|t| t.name == "e.txt"));
        let one = u["items"][0]["id"].clone();
        ask(json!({ "do": "retry", "id": one })).unwrap();
        let u = settled("tried again");
        assert_eq!(u["items"].as_array().unwrap().len(), 4, "{u}");
        let one = u["items"][0]["id"].clone();
        ask(json!({ "do": "stop", "id": one })).unwrap();
        ask(json!({ "do": "stop", "id": null })).unwrap();
        assert_eq!(settled("given up")["items"], json!([]));
        assert_eq!(std::fs::read_dir(ann.dir.join("shared/outbox")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".stream")).count(), 0);
        assert_eq!(ann.with_client(|c| c.get("a.txt").map_err(|e| e.to_string())).unwrap(), b"a", "the person's own stays");
    });
}

// An app's own file in a space (shared/items.rs): on this device's disk when
// the call returns, in the space's list at once, and gone out by itself

use commonty_app_device::testing::sum;
fn listed(d: &Device, id: &str, name: &str) -> Option<bool> {
    d.space_things(id).unwrap().into_iter().find(|t| t.name == name).map(|t| t.unsent)
}
fn opened_again(d: &Device) {
    d.unlock_now(Some("654321"), &|_| Ok(())).unwrap();
}
// what stands on the disk of it says nothing
fn sealed(d: &Device, word: &str) {
    for p in files_under(d.storage_dir().parent().unwrap()).into_iter().filter(|p| p.to_string_lossy().contains("shared")) {
        // a file on its way has its own name by now
        let Ok(bytes) = std::fs::read(&p) else { assert!(!p.exists(), "{}", p.display()); continue };
        assert!(!bytes.windows(word.len()).any(|w| w == word.as_bytes()), "{word} in {}", p.display());
    }
}

#[test]
fn an_apps_file_kept_with_no_connection_goes_by_itself_and_over_its_own_alone() {
    a_shared_save_and_again(Kind::Plain, |ann, id, start, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        within("the list is read", || listed(&ann, id, "plan.txt") == Some(false));
        assert_eq!(ann.space_people("ai", id, None).unwrap(), [("ann".to_string(), true)]);

        cut.store(true, SeqCst);
        // a name that is there already, and one written again before it could go
        let (thing, at) = ann.space_item_new("ai", id, "plan.txt", b"a chat's first words").unwrap();
        let later = ann.space_item_again("ai", id, &thing, "plan.txt", sum(b"a chat's first words"), b"a chat's second words").unwrap();
        assert!(later > at);
        assert_eq!(ann.space_people("ai", id, Some(&thing)).unwrap(), [("ann".to_string(), true)], "as last known");
        let all: Vec<_> = ann.space_things(id).unwrap().into_iter().filter(|t| t.name == "plan.txt").map(|t| (t.namespace == Some(thing.clone()), t.unsent)).collect();
        assert_eq!((all.len(), all.contains(&(true, true)), all.contains(&(false, false))), (2, true, true), "both are shown: {all:?}");
        assert!(ann.space_item(id, &thing).unwrap().waits);
        sealed(&ann, "chat's");

        // the app is closed, and opened with no connection still
        drop(ann);
        let ann = start();
        opened_again(&ann);
        assert!(ann.space_item(id, &thing).unwrap().waits);
        assert_eq!(ann.space_people("ai", id, None).unwrap(), [("ann".to_string(), true)]);

        cut.store(false, SeqCst);
        reached(&ann);
        within("it went by itself", || { let _ = ann.shared_maintenance(); !ann.space_item(id, &thing).unwrap().waits });
        let item = ann.space_item(id, &thing).unwrap();
        assert_eq!((item.files.len(), item.files[0].0.as_str(), item.files[0].2, &item.refused), (1, "plan (2).txt", later, &None), "{item:?}");
        assert_eq!((reads(&ann, id, "plan.txt").as_deref(), reads(&ann, id, "plan (2).txt").as_deref()), (Some("the plan"), Some("a chat's second words")));

        // it is still what was put there: replaced
        ann.space_item_again("ai", id, &thing, "plan (2).txt", sum(b"a chat's second words"), b"third").unwrap();
        within("the new words are there", || reads(&ann, id, "plan (2).txt").as_deref() == Some("third"));
        assert_eq!(there(&ann, id), ["plan (2).txt", "plan.txt"]);
        // somebody wrote in it: theirs stays, and the new words are beside it
        let of = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing: thing.clone() };
        ann.with_shared(of.clone(), true, |c| { c.put("plan (2).txt", b"ben's words", 5)?; c.commit().map(drop) }).unwrap();
        let at = ann.space_item_again("ai", id, &thing, "plan (2).txt", sum(b"third"), b"fourth").unwrap();
        within("both are there", || there(&ann, id).len() == 3 && !ann.space_item(id, &thing).unwrap().waits);
        assert_eq!(reads(&ann, id, "plan (2).txt").as_deref(), Some("ben's words"));
        let mine = ann.space_item(id, &thing).unwrap().files.into_iter().find(|f| f.2 == at).unwrap().0;
        assert_ne!(mine, "plan (2).txt");
        assert_eq!(reads(&ann, id, &mine).as_deref(), Some("fourth"));
        // deleted there: put there again, nothing asked
        ann.with_shared(of, true, |c| { c.remove(&mine)?; c.commit().map(drop) }).unwrap();
        ann.space_item_again("ai", id, &thing, &mine, sum(b"fourth"), b"fifth").unwrap();
        within("there again", || reads(&ann, id, &mine).as_deref() == Some("fifth"));
        assert_eq!(ann.uploads().unwrap()["waits"], json!([]));
    });
}

// the person's own hand in an app's file: it is theirs, whatever the app does after
#[test]
fn what_the_person_wrote_in_an_apps_file_stays_beside_what_the_app_saves_after() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        within("the list is read", || listed(&ann, id, "plan.txt") == Some(false));
        let sent = |thing: &str| { commonty_app_device::testing::send_kept(&ann); !ann.space_item(id, thing).unwrap().waits && ann.space_things(id).unwrap().iter().all(|t| !t.unsent) };
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"first").unwrap();
        within("it is there", || sent(&thing));

        // changed in Files with no connection, and saved by the app twice after
        cut.store(true, SeqCst);
        ann.shared_save_file(id, "chat.md", b"the person's words").unwrap();
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"first"), b"second").unwrap();
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"second"), b"third").unwrap();
        assert_eq!((listed(&ann, id, "chat.md"), listed(&ann, id, "chat (2).md")), (Some(true), Some(true)), "both are shown");
        cut.store(false, SeqCst);
        reached(&ann);
        within("both went", || sent(&thing));
        assert_eq!((reads(&ann, id, "chat.md").as_deref(), reads(&ann, id, "chat (2).md").as_deref()), (Some("the person's words"), Some("third")));

        // the app's own waits, the person writes over that, and the app again
        cut.store(true, SeqCst);
        let (thing, _) = ann.space_item_new("ai", id, "talk.md", b"first").unwrap();
        ann.shared_save_file(id, "talk.md", b"the person's talk").unwrap();
        ann.space_item_again("ai", id, &thing, "talk.md", sum(b"first"), b"second").unwrap();
        cut.store(false, SeqCst);
        reached(&ann);
        within("both went", || sent(&thing));
        assert_eq!((reads(&ann, id, "talk.md").as_deref(), reads(&ann, id, "talk (2).md").as_deref()), (Some("the person's talk"), Some("second")));

        // a file the app never made: nothing goes over it, sent or not
        ann.shared_save_file(id, "mine.md", b"mine alone").unwrap();
        within("it is there", || ann.space_things(id).unwrap().iter().any(|t| t.name == "mine.md" && !t.unsent));
        let own = ann.space_things(id).unwrap().into_iter().find(|t| t.name == "mine.md").unwrap().namespace.unwrap();
        ann.space_item_again("ai", id, &own, "mine.md", sum(b"something else"), b"the app's").unwrap();
        within("beside it", || sent(&own));
        let all: Vec<_> = there(&ann, id).into_iter().filter(|n| n.starts_with("mine")).map(|n| reads(&ann, id, &n).unwrap()).collect();
        assert_eq!((all.len(), reads(&ann, id, "mine.md").as_deref()), (2, Some("mine alone")), "{all:?}");
        assert!(all.contains(&"the app's".to_string()));
    });
}

#[test]
fn a_renamed_file_of_an_app_is_written_under_its_new_name() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, _| {
        ann.set_setting("space", &json!(id)).unwrap();
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"first").unwrap();
        within("it is there", || !ann.space_item(id, &thing).unwrap().waits);
        let of = commonty_accounts_worker::content::Namespace { record: id.into(), service: "files".into(), thing: thing.clone() };
        ann.with_shared(of.clone(), true, |c| { c.rename("chat.md", "holiday.md")?; c.commit().map(drop) }).unwrap();
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"first"), b"second").unwrap();
        within("the new words are there", || reads(&ann, id, "holiday.md").as_deref() == Some("second"));
        assert_eq!(there(&ann, id), ["holiday.md", "plan.txt"]);
        // renamed, and another put under the old name: that one stays
        ann.with_shared(of, true, |c| { c.rename("holiday.md", "trip.md")?; c.put("holiday.md", b"ben's", 5)?; c.commit().map(drop) }).unwrap();
        ann.space_item_again("ai", id, &thing, "holiday.md", sum(b"second"), b"third").unwrap();
        within("the new words are there", || reads(&ann, id, "trip.md").as_deref() == Some("third"));
        assert_eq!((there(&ann, id), reads(&ann, id, "holiday.md").as_deref()), (vec!["holiday.md".to_string(), "plan.txt".into(), "trip.md".into()], Some("ben's")));
    });
}

// the space says no to both: the person's words stay kept here, whatever the app saves
#[test]
fn what_the_person_wrote_and_the_space_refused_is_not_dropped_by_the_app() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.space_people("ai", id, None).unwrap();
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"first").unwrap();
        within("it is there", || !ann.space_item(id, &thing).unwrap().waits);
        within("and in the list", || listed(&ann, id, "chat.md") == Some(false));
        david_too(&ann, id);
        let (david, me) = (ann.fresh_state().unwrap().account_named("david").unwrap(), ann.account_key().unwrap());
        cut.store(true, SeqCst);
        ann.shared_save_file(id, "chat.md", b"the person's words").unwrap();
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"first"), b"second").unwrap();
        ann.lock(commonty_app_core::lock::Why::Asked);
        cut.store(false, SeqCst);
        let (users, record, way) = (ann.users().unwrap(), hex32(id).unwrap(), SigningKey::from_bytes(&[6; 32]));
        let (_, next) = users.access_state(&record, &david, &way).unwrap();
        users.access_change(&record, next, &david, &way, &json!({ "do": "remove", "key": hex::encode(me) })).unwrap();
        opened_again(&ann);
        reached(&ann);
        within("it is said", || { let _ = ann.shared_maintenance(); ann.space_item(id, &thing).unwrap().refused.is_some() && ann.uploads().unwrap()["items"].as_array().is_some_and(|l| l.len() == 2) });
        // the app's own is replaced, the person's is not
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"second"), b"third").unwrap();
        let kept: Vec<_> = std::fs::read_dir(ann.dir.join("shared/outbox")).unwrap().filter(|e| e.as_ref().unwrap().file_name().to_string_lossy().ends_with(".stream")).collect();
        assert_eq!(kept.len(), 2, "the person's and the app's last");
        let t = ann.space_things(id).unwrap().into_iter().find(|t| t.name == "chat.md").unwrap();
        let words = || ann.space_view(&t.name, t.namespace.as_deref()).map(|v| v.text).ok().flatten();
        assert_eq!(words().as_deref(), Some("the person's words"));
        within("the last is refused too", || { let _ = ann.shared_maintenance(); ann.space_item(id, &thing).unwrap().refused.is_some() });
        ann.space_item_drop("ai", id, &thing).unwrap();
        assert_eq!((ann.space_item(id, &thing).unwrap().refused, words().as_deref()), (None, Some("the person's words")), "the app lets go of its own alone");
    });
}

#[test]
fn an_apps_file_waits_for_no_slow_service_and_no_sync() {
    a_shared_save_slowly(Kind::Plain, |ann, id, _, _, slow| {
        ann.set_setting("space", &json!(id)).unwrap();
        within("the list is read", || listed(&ann, id, "plan.txt") == Some(false));
        ann.space_people("ai", id, None).unwrap();
        slow.store(3000, SeqCst);
        let sync = commonty_app_device::testing::hold_client(&ann);
        let began = std::time::Instant::now();
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"words").unwrap();
        ann.space_item_again("ai", id, &thing, "chat.md", sum(b"words"), b"more words").unwrap();
        ann.space_people("ai", id, None).unwrap();
        assert!(ann.space_item(id, &thing).unwrap().waits);
        assert_eq!(listed(&ann, id, "chat.md"), Some(true));
        assert!(began.elapsed() < std::time::Duration::from_millis(2500), "{:?}", began.elapsed());
        slow.store(0, SeqCst);
        drop(sync);
        within("it went by itself", || !ann.space_item(id, &thing).unwrap().waits);
        assert_eq!(reads(&ann, id, "chat.md").as_deref(), Some("more words"));
    });
}

#[test]
fn an_apps_file_kept_before_a_lock_goes_after_it() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        cut.store(true, SeqCst);
        // never read here, and nobody to ask: it passes by itself
        assert!(ann.space_people("ai", &"ab".repeat(32), None).is_err_and(|e| commonty_app_device::away::for_now(&e)));
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"words").unwrap();
        ann.lock(commonty_app_core::lock::Why::Asked);
        assert!(ann.space_item(id, &thing).is_err() && ann.space_people("ai", id, None).is_err(), "nothing of it while locked");
        assert!(ann.space_item_new("ai", id, "other.md", b"words").is_err());
        cut.store(false, SeqCst);
        opened_again(&ann);
        reached(&ann);
        within("it went by itself", || { let _ = ann.shared_maintenance(); !ann.space_item(id, &thing).unwrap().waits });
        assert_eq!(reads(&ann, id, "chat.md").as_deref(), Some("words"));
    });
}

#[test]
fn an_apps_file_for_a_space_the_person_was_taken_off_says_so_and_is_tried_no_more() {
    a_shared_save_and_again(Kind::Plain, |ann, id, _, cut| {
        ann.set_setting("space", &json!(id)).unwrap();
        ann.space_people("ai", id, None).unwrap();
        david_too(&ann, id);
        let (david, me) = (ann.fresh_state().unwrap().account_named("david").unwrap(), ann.account_key().unwrap());
        cut.store(true, SeqCst);
        let (thing, _) = ann.space_item_new("ai", id, "chat.md", b"words").unwrap();
        ann.lock(commonty_app_core::lock::Why::Asked);
        cut.store(false, SeqCst);
        let (users, record, way) = (ann.users().unwrap(), hex32(id).unwrap(), SigningKey::from_bytes(&[6; 32]));
        let (_, next) = users.access_state(&record, &david, &way).unwrap();
        users.access_change(&record, next, &david, &way, &json!({ "do": "remove", "key": hex::encode(me) })).unwrap();
        opened_again(&ann);
        reached(&ann);
        within("it is said", || { let _ = ann.shared_maintenance(); ann.space_item(id, &thing).unwrap().refused.is_some() });
        let item = ann.space_item(id, &thing).unwrap();
        assert_eq!((item.waits, item.refused.as_deref()), (false, Some("You cannot add files there")));
        // the words are kept still, and who is in the space is not said any more
        let t = ann.space_things(id).unwrap_or_default().into_iter().find(|t| t.name == "chat.md").unwrap();
        assert_eq!(ann.space_view(&t.name, t.namespace.as_deref()).map(|v| v.text).ok().flatten().as_deref(), Some("words"));
        within("its people are not shown", || ann.space_people("ai", id, None).is_err_and(|e| e == "You cannot add files there"));
    });
}

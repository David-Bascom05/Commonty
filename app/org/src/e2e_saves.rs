//! A save into an organisation's space through the app's own path (`Reach`
//! and the network), on boxes with a retention service, without one and of
//! 0.46: it never fails for want of protection.
#[allow(unused_imports)]
use crate::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::{Answer, Http, Transport};
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{first_invite, serve_box, ssh_key, Kind};
use commonty_app_keystore::FileStore;
use commonty_app_device::testing::{box_gate, place_id, runtime};
use ed25519_dalek::SigningKey;
use serde_json::json;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Arc;
use zeroize::Zeroizing;

fn a_shared_save_on(kind: Kind) {
    a_shared_save_on_then(kind, |_, _| {});
}

fn a_shared_save_on_then(kind: Kind, then: impl FnOnce(&Device, &str)) {
    a_shared_save_and_again(kind, |ann, id, _, _| then(&ann, id));
}

// the way to the users service, as it is with the network gone
struct Cut(Http, Arc<AtomicBool>);
impl Transport for Cut {
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if self.1.load(SeqCst) { Err("no network".into()) } else { self.0.call(method, path, body) }
    }
}

// `then` gets the device, how to start it anew on its folder, and the cut
fn a_shared_save_and_again(kind: Kind, then: impl FnOnce(Device, &str, &dyn Fn() -> Device, &AtomicBool)) {
    let rt = runtime();
    let tmp = tempfile::tempdir().unwrap();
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
    let cut = Arc::new(AtomicBool::new(false));
    let start = || Device::with_parts(
        &dir,
        Box::new(FileStore::with_cost(dir.join("keys"), 8 * 1024, 1)),
        Config {
            transport: Arc::new(Cut(Http::new(&url), cut.clone())),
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
    then(ann, &id, &start, &cut);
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
        org(json!({ "do": "add", "id": id, "username": "david", "role": "owner", "pin": "654321" })).unwrap();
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

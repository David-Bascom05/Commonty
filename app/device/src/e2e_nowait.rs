//! What a person does on Home and in Settings while a sync never returns
//! (app/actions.tsv)
use crate::testing::*;
use commonty_accounts_worker::local::serve;
use commonty_accounts_worker::service::Service;
use commonty_app_authn::Fake;
use commonty_app_core::commands::SignIn;
use commonty_app_core::lock::Why;
use serde_json::json;
use std::sync::Arc;

#[test]
fn what_each_home_and_settings_action_does_while_a_sync_never_returns() {
    let tmp = tempfile::tempdir().unwrap();
    let (admin, admin_public) = ssh_key(tmp.path());
    std::fs::create_dir_all(tmp.path().join("fleet")).unwrap();
    std::fs::write(tmp.path().join("fleet/fleet.json"), serde_json::json!({ "adminKeys": [admin_public] }).to_string()).unwrap();
    let owner = [3; 32];
    let (addr, _service) = serve(Service::new(owner, vec![admin_public.clone()])).unwrap();
    let url = format!("http://{addr}");
    let w = World { url: url.clone(), owner, admins: vec![admin_public], boxes: vec![],
        key: Arc::new(Fake::new("securityKey", [9; 32]).with_pin("2468")), tmp };
    let out = commonty(w.tmp.path(), &url, &admin, &["account", "first-invite", "--owner", &hex::encode(owner)]);
    let first = out.lines().find_map(|l| l.strip_prefix("Invite code: ")).unwrap().to_string();
    let laptop = w.device("laptop");
    laptop.sign_in(&SignIn::Hold { invite: first, name: "david".into() }).unwrap();
    laptop.test_sign_up(pin()).unwrap();
    laptop.with_client_mut(|c| c.put("notes.txt", b"a note").map(drop).map_err(|e| e.to_string())).unwrap();

    let laptop = &laptop;
    // a box that never answers, even a list: the sync asks it on a copy, and
    // the client stays for whoever wants it
    with_a_deaf_box(laptop, || {
        crate::device::PROBE.with(|p| p.set(Some(false)));
        laptop.with_client_mut(|c| c.put("notes.txt", b"while it asks").map(drop).map_err(|e| e.to_string())).unwrap();
        assert_eq!(crate::device::PROBE.with(|p| p.take()), Some(false), "the client went out to ask the box");
    });
    with_a_silent_box(laptop, &["status", "activity", "list_things", "open_thing", "rename_box", "remove_box", "set_setting", "apps", "change_pin", "lock", "unlock"], |does| {
        does.act("status", "-", move || { laptop.status(); Ok(()) });
        does.act("activity", "-", move || { laptop.activity(); Ok(()) });
        does.act("list_things", "-", move || laptop.things().map(drop));
        does.act("open_thing", "-", move || laptop.view("notes.txt").map(drop));
        does.act("set_setting", "-", move || laptop.set_setting("cacheMb", &json!(100)).map(drop));
        for action in [json!({ "do": "read" }), json!({ "do": "order", "keys": ["photos", "files"] }), json!({ "do": "set", "app": "photos", "on": false })] {
            let name = action["do"].as_str().unwrap().to_string();
            does.act("apps", &name, move || laptop.apps(&action).map(drop));
        }
        does.act("rename_box", "-", move || laptop.rename_box("99", "cellar").map(drop));
        does.act("remove_box", "-", move || laptop.remove_box("99"));
        does.act_with_the_pin("change_pin", "-", move || laptop.change_pin(PIN, "135790"));
        does.act("lock", "-", move || { laptop.lock(Why::Asked); Ok(()) });
        does.act_with_the_pin("unlock", "-", move || laptop.unlock(Some("135790")));
    });
}

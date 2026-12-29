//! A chat of ann's shared with a space that ben is in too (docs/design/ai.md,
//! Sharing a chat): who can read it is said first, ben reads what was shown
//! and no more, and neither writes over the other
use super::shared::{agrees, org, spaces};
use super::*;

fn ai(d: &Device, a: Value) -> Result<Value, String> { commonty_app_ai::handle(d, &a) }

// the messages of one chat, each under the one before it
fn chat(d: &Device, id: &str, says: &[(&str, &str)]) {
    let saves = d.saves("ai");
    let msg = |n: usize| format!("{n:032x}");
    for (n, (role, text)) in says.iter().enumerate() {
        let r = json!({ "id": msg(n + 1), "parent": (n > 0).then(|| msg(n)), "role": role, "parts": [{ "type": "text", "text": text }], "at": n + 1,
            "from": if *role == "assistant" { json!(["mail"]) } else { json!([]) } });
        let name = format!("ai/chats/{id}/{}", msg(n + 1));
        if saves.read(&name).unwrap().is_none() { saves.save(&name, r.to_string().as_bytes(), None).unwrap(); }
    }
}

#[test]
fn a_shared_chat_is_a_copy_the_space_reads_and_nobody_is_written_over() {
    let _one = here();
    let tmp = tempfile::tempdir().unwrap();
    let at = tmp.path();
    let stands = stands(at, 3);
    let person = |name: &str, invite: String| {
        let d = stands.fleet.device(&at.join(name));
        d.sign_in(&SignIn::Hold { invite, name: name.into() }).unwrap();
        d.test_sign_up(pin()).unwrap();
        goes_on(&d);
        known(&d, &stands.fleet);
        d
    };
    let ann = person("ann", stands.fleet.invite.clone());
    let ben = person("ben", ann.test_invite(None));
    until("no box takes ben's", || { ben.after_unlock(); ben.shared_maintenance().is_ok() });
    let space = id(&org(&ann, json!({ "do": "found", "name": "home", "kind": "family" })));
    org(&ann, json!({ "do": "add", "id": space, "username": "ben", "role": "member", "pin": PIN }));
    ann.shared_save_file(&space, "Trip to Lisbon.md", b"not a chat").unwrap();

    let c = "c".repeat(32);
    let mut says = vec![("user", "Trip to Lisbon"), ("assistant", "42 euros")];
    // its title is a first question that was edited since, which stands on a branch of its own
    let old = json!({ "id": "f".repeat(32), "role": "user", "parts": [{ "type": "text", "text": "TAKEN-BACK" }], "at": 0 });
    ann.saves("ai").save(&format!("ai/chats/{c}/{}", "f".repeat(32)), old.to_string().as_bytes(), None).unwrap();
    ann.saves("ai").save(&format!("ai/chats/{c}/meta"), json!({ "title": "TAKEN-BACK", "at": 1 }).to_string().as_bytes(), None).unwrap();
    chat(&ann, &c, &says);

    // said first: who, and what; nothing is there yet, and a word that came since is not shared unseen
    // while the copy is on its way it can't be read, and is not taken for unchanged
    let see = || ai(&ann, json!({ "do": "shareSee", "chat": c, "space": space })).inspect_err(|e| assert!(e.ends_with("Look at it again"), "{e}"));
    let share = |seen: &Value| ai(&ann, json!({ "do": "share", "chat": c, "space": space, "seen": seen }));
    // somebody asked who has not said yes can't read it, and is not named; once in, they are, and a look from before counts no more
    let alone = see().unwrap();
    assert_eq!(alone["readers"], json!(["ann"]), "{alone}");
    agrees(&ben);
    until("ben said yes and is not in", || {
        let _ = ann.shared_maintenance();
        org(&ann, json!({ "do": "read", "id": space }))["people"].as_array().unwrap().len() == 2
    });
    assert!(share(&alone["seen"]).unwrap_err().contains("Look at it again"));
    let first = see().unwrap();
    assert_eq!((&first["readers"], &first["name"], &first["state"]), (&json!(["ann", "ben"]), &json!("Trip to Lisbon 2.md"), &json!("new")), "{first}");
    assert_eq!(first["holds"], json!({ "messages": 2, "files": [], "pictures": 0, "from": ["mail"], "projects": [] }));
    says.push(("user", "And back?"));
    chat(&ann, &c, &says);
    assert!(share(&first["seen"]).unwrap_err().contains("Look at it again"));
    share(&see().unwrap()["seen"]).unwrap();

    // ben reads it
    let files = |d: &Device| d.shared_things(&space).unwrap_or_default();
    let read = |d: &Device, name: &str| {
        let f = files(d).into_iter().find(|f| f.name == name)?;
        let n = commonty_accounts_worker::content::Namespace { record: space.clone(), service: "files".into(), thing: f.namespace? };
        d.with_shared(n, false, |c| c.get(name)).ok().map(|b| String::from_utf8(b).unwrap())
    };
    let copy = "Trip to Lisbon 2.md";
    assert_eq!(spaces(&ben).len(), 1);
    until("it never came", || see().is_ok());
    until("ben never saw it", || { let _ = ann.shared_maintenance(); read(&ben, copy).is_some_and(|t| t.contains("42 euros") && t.contains("And back?") && t.starts_with("# Trip to Lisbon\n") && !t.contains("TAKEN-BACK")) });
    assert_eq!(read(&ben, "Trip to Lisbon.md").as_deref(), Some("not a chat"));

    // later words are not there until it is updated, and then it is the same file
    says.push(("assistant", "50 euros"));
    chat(&ann, &c, &says);
    assert!(!read(&ben, copy).unwrap().contains("50 euros"));
    until("it is not known to be sent", || see().is_ok_and(|s| s["state"] == "update"));
    share(&see().unwrap()["seen"]).unwrap();
    until("ben never saw the update", || { let _ = ann.shared_maintenance(); read(&ben, copy).is_some_and(|t| t.contains("50 euros")) });
    assert_eq!(files(&ben).len(), 2);
    until("it is not known to be sent", || see().is_ok_and(|s| s["state"] == "update" && s["same"] == true));

    // ben changed it: his stays, also between ann's look at it and her save, and the next is a copy of its own
    let last: commonty_ai::share::Copy = serde_json::from_value(ai(&ann, json!({ "do": "open", "chat": c })).unwrap()["meta"]["shared"][0].clone()).unwrap();
    let place = commonty_accounts_worker::content::Namespace { record: space.clone(), service: "files".into(), thing: files(&ann).into_iter().find(|f| f.name == copy).unwrap().namespace.unwrap() };
    ben.shared_save_file(&space, copy, b"ben's words").unwrap();
    until("ben's words were not kept", || read(&ben, copy).as_deref() == Some("ben's words"));
    assert!(commonty_app_ai::share::over(&ann, &place, &last, "ann's newer words").is_err_and(|e| e.ends_with("Look at it again")));
    assert_eq!(read(&ben, copy).as_deref(), Some("ben's words"));
    until("ann never saw ben's", || see().is_ok_and(|s| s["state"] == "changed"));
    // nor over a file ben makes under the name of a new copy after ann looked: both are there, under two names
    ben.shared_save_file(&space, "Packing.md", b"ben's list").unwrap();
    until("ben's list was not kept", || read(&ben, "Packing.md").as_deref() == Some("ben's list"));
    let made = commonty_app_ai::share::beside(&ann, &space, "Packing.md", "ann's list").map(|(_, name)| name);
    until("ben's list is gone", || read(&ben, "Packing.md").as_deref() == Some("ben's list"));
    let made = made.unwrap();
    assert_ne!(made, "Packing.md");
    until("ann's list never came", || read(&ben, &made).as_deref() == Some("ann's list"));
    // named by hand: that name, whatever the first question is
    assert!(ai(&ann, json!({ "do": "rename", "chat": c, "title": " " })).is_err());
    ai(&ann, json!({ "do": "rename", "chat": c, "title": "Lisbon,  by hand" })).unwrap();
    let third = see().unwrap();
    assert_eq!(third["name"], "Lisbon, by hand.md");
    share(&third["seen"]).unwrap();
    until("the new copy never came", || read(&ben, "Lisbon, by hand.md").is_some_and(|t| t.starts_with("# Lisbon, by hand\n") && t.contains("50 euros")));
    assert_eq!(read(&ben, copy).as_deref(), Some("ben's words"));
    for d in [&ann, &ben] { sent(d); d.lock(Why::Asked); }
    stands.rt.shutdown_background();
}

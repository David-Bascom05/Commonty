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
    let see = || ai(&ann, json!({ "do": "shareSee", "chat": c, "space": space })).unwrap();
    let share = |seen: &Value| ai(&ann, json!({ "do": "share", "chat": c, "space": space, "seen": seen })).unwrap();
    // somebody asked who has not said yes can't read it, and is not named; once in, they are, and a look from before counts no more
    let alone = see();
    assert_eq!(alone["readers"], json!(["ann"]), "{alone}");
    agrees(&ben);
    until("ben said yes and is not in", || {
        let _ = ann.shared_maintenance();
        org(&ann, json!({ "do": "read", "id": space }))["people"].as_array().unwrap().len() == 2
    });
    until("ben is not among who can read it", || see()["readers"] == json!(["ann", "ben"]));
    assert_eq!(share(&alone["seen"]), json!({ "again": true }));
    let first = see();
    assert_eq!((&first["readers"], &first["name"], &first["state"]), (&json!(["ann", "ben"]), &json!("Trip to Lisbon 2.md"), &json!("new")), "{first}");
    assert_eq!(first["holds"], json!({ "messages": 2, "files": [], "pictures": 0, "from": ["mail"], "projects": [] }));
    says.push(("user", "And back?"));
    chat(&ann, &c, &says);
    assert_eq!(share(&first["seen"]), json!({ "again": true }));
    share(&see()["seen"]);
    // it counts as shared from the press on: nobody waits for a box
    assert_eq!((&see()["state"], &see()["same"]), (&json!("update"), &json!(true)));

    // ben reads it
    let files = |d: &Device| d.shared_things(&space).unwrap_or_default();
    let read = |d: &Device, name: &str| {
        let f = files(d).into_iter().find(|f| f.name == name)?;
        let n = commonty_accounts_worker::content::Namespace { record: space.clone(), service: "files".into(), thing: f.namespace? };
        d.with_shared(n, false, |c| c.get(name)).ok().map(|b| String::from_utf8(b).unwrap())
    };
    let copy = "Trip to Lisbon 2.md";
    assert_eq!(spaces(&ben).len(), 1);
    until("ben never saw it", || { let _ = ann.shared_maintenance(); read(&ben, copy).is_some_and(|t| t.contains("42 euros") && t.contains("And back?") && t.starts_with("# Trip to Lisbon\n") && !t.contains("TAKEN-BACK")) });
    assert_eq!(read(&ben, "Trip to Lisbon.md").as_deref(), Some("not a chat"));

    // later words are not there until it is updated, and then it is the same file; pressed twice in a row, the last words stay
    says.push(("assistant", "50 euros"));
    chat(&ann, &c, &says);
    assert_eq!((&see()["state"], &see()["same"]), (&json!("update"), &json!(false)));
    assert!(!read(&ben, copy).unwrap().contains("50 euros"));
    share(&see()["seen"]);
    says.push(("user", "By train?"));
    chat(&ann, &c, &says);
    share(&see()["seen"]);
    until("ben never saw the update", || { let _ = ann.shared_maintenance(); read(&ben, copy).is_some_and(|t| t.contains("50 euros") && t.contains("By train?")) });
    assert_eq!(files(&ben).len(), 2);

    // ben changed it: his stays, and the next goes beside it, unasked, also where ann's device has not heard of his yet
    ben.shared_save_file(&space, copy, b"ben's words").unwrap();
    until("ben's words were not kept", || read(&ben, copy).as_deref() == Some("ben's words"));
    says.push(("assistant", "60 euros"));
    chat(&ann, &c, &says);
    share(&see()["seen"]);
    let beside = || files(&ben).into_iter().map(|f| f.name).find(|n| n != copy && n.starts_with("Trip to Lisbon 2"));
    until("ann's newer words never came", || { let _ = ann.shared_maintenance(); beside().is_some_and(|n| read(&ben, &n).is_some_and(|t| t.contains("60 euros"))) });
    assert_eq!(read(&ben, copy).as_deref(), Some("ben's words"));
    // from then on that one is the chat's, and it is the one that is written again
    until("the chat does not know its copy", || see()["name"].as_str() == beside().as_deref());
    says.push(("user", "Good."));
    chat(&ann, &c, &says);
    share(&see()["seen"]);
    until("the copy was not written again", || { let _ = ann.shared_maintenance(); beside().is_some_and(|n| read(&ben, &n).is_some_and(|t| t.contains("Good."))) });
    assert_eq!(files(&ben).len(), 3);
    // named by hand: that name, whatever the first question is
    assert!(ai(&ann, json!({ "do": "rename", "chat": c, "title": " " })).is_err());
    ai(&ann, json!({ "do": "rename", "chat": c, "title": "Lisbon,  by hand" })).unwrap();
    share(&see()["seen"]);
    until("its heading is not the name", || { let _ = ann.shared_maintenance(); beside().is_some_and(|n| read(&ben, &n).is_some_and(|t| t.starts_with("# Lisbon, by hand\n"))) });

    // ben is taken off the space as his chat waits here: his page is told, once, and his chat is as it was
    let b = "b".repeat(32);
    chat(&ben, &b, &[("user", "Ben's own"), ("assistant", "Yes")]);
    let of_ben = |what: &str, seen: &Value| ai(&ben, json!({ "do": what, "chat": b, "space": space, "seen": seen })).unwrap();
    let seen = of_ben("shareSee", &Value::Null)["seen"].clone();
    let sync = commonty_app_device::testing::hold_client(&ben);
    assert_eq!(of_ben("share", &seen)["name"], "Ben's own.md");
    assert_eq!(of_ben("shares", &Value::Null), json!({ "refused": [] }));
    let key = org(&ann, json!({ "do": "read", "id": space }))["people"].as_array().unwrap().iter().find(|p| p["username"] == "ben").unwrap()["key"].clone();
    org(&ann, json!({ "do": "remove", "id": space, "person": key, "pin": PIN }));
    drop(sync);
    until("ben is not told", || { let _ = ben.shared_maintenance(); of_ben("shares", &Value::Null) == json!({ "refused": [{ "space": space, "why": "You cannot add files there" }] }) });
    assert_eq!(of_ben("shareDrop", &Value::Null)["meta"].get("shared"), None);
    assert_eq!(of_ben("shares", &Value::Null), json!({ "refused": [] }));
    assert_eq!(ben.uploads().unwrap()["items"], json!([]), "nor does Files say it again");
    assert_eq!(ai(&ben, json!({ "do": "open", "chat": b })).unwrap()["records"].as_array().unwrap().len(), 2);
    assert!(!files(&ann).iter().any(|f| f.name.starts_with("Ben's own")));
    for d in [&ann, &ben] { sent(d); d.lock(Why::Asked); }
    stands.rt.shutdown_background();
}

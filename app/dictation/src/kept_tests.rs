//! What Dictation keeps, on a real device: none of it shows in Files, and a folder the
//! person calls `dictation` stays theirs (docs/design/dictation.md, What is kept, and where).
use super::*;
use commonty_app_core::names::{keeper, shown};
use commonty_app_device::testing::{PIN, alone};
use commonty_voice::history::Record;
use std::collections::BTreeSet;

// every command that keeps something, and every record a stop in the middle leaves
fn keep_everything(d: &Device) {
    let id = device_id(d).unwrap();
    let own = Own::new(d);
    let api = Api { files: &own, now: 1_798_000_000, device: &id, phone: false, mac: false };
    let state = api.run(&json!({ "do": "state" })).unwrap();
    api.run(&json!({ "do": "setAccount", "account": state["account"] })).unwrap();
    api.run(&json!({ "do": "setDevice", "device": state["device"] })).unwrap();
    api.run(&json!({ "do": "setVocabulary", "vocabulary": { "words": [], "corrections": [] } })).unwrap();
    api.run(&json!({ "do": "put", "entry": { "id": "n1", "kind": "transcript", "folder": "Recordings", "title": "a.m4a", "text": "said", "created": 1, "edited": 1 } })).unwrap();
    api.keep_dictation(&Record { id: "d1".into(), text: "hello".into(), raw: "hello".into(), lang: None, mode: commonty_voice::pipeline::Mode::Raw, app: None, device: id.clone(), at: api.now }).unwrap();
    api.keep_meeting(&commonty_voice::meeting::Meeting { id: "m1".into(), title: "Standup".into(), started: 1, lines: vec![], notes: vec![], summary: None }).unwrap();
    // cut off: a meeting's notes so far, a recording being transcribed, what the desktop allowed
    own.put(LIVE_NOTES, b"[[1.0,\"typed so far\"]]").unwrap();
    own.put(&commonty_voice::claims::claim_path("f1"), b"{}").unwrap();
    #[cfg(all(target_os = "linux", not(target_os = "android")))]
    own.put(&wayland::token_path(&id), b"token").unwrap();
    // this computer helps the member's other devices
    let helper = commonty_voice::helper::Helper { device: "ab12".into(), reach: String::new(), models: vec![], speed: 1.0, at: 1 };
    own.put(&helper.path().unwrap(), b"{}").unwrap();
}

#[test]
fn nothing_dictation_keeps_shows_in_files_and_a_folder_called_dictation_stays_the_persons() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    // the person's own, some under the very names Dictation uses in its own folder
    let theirs = ["dictation/letter.txt", "dictation/settings/account", "dictation/history/2026-12/d9.json", "dictation/library/n9.json", "dictation"];
    for name in theirs {
        d.with_client_mut(|c| c.put(name, name.as_bytes()).map(drop).map_err(|e| e.to_string())).unwrap();
    }

    keep_everything(&d);

    let kept: Vec<String> = d.saves(APP).waiting().into_iter().filter_map(|w| w.name).collect();
    let kinds: BTreeSet<&str> = kept.iter().map(|n| n.strip_prefix(".commonty/dictation/").unwrap_or_else(|| panic!("{n}")).split(['/', '-']).next().unwrap()).collect();
    let mut every = BTreeSet::from(["settings", "history", "library", "live", "claims", "helpers"]);
    if cfg!(target_os = "linux") {
        every.insert("portal");
    }
    assert_eq!(kinds, every);
    // as the boxes and every other device get them
    for name in &kept {
        assert!(keeper(name).is_some(), "{name}");
        assert_eq!(commonty_app_core::names::find(name, |n| (n == name).then(|| name.clone())), None, "found by no name in Files or its search");
        let bytes = Own::new(&d).get(name).unwrap();
        d.with_client_mut(|c| c.put(name, &bytes).map(drop).map_err(|e| e.to_string())).unwrap();
    }
    let seen: BTreeSet<String> = d.personal_things().unwrap().into_iter().map(|t| shown(&t.name)).collect();
    assert_eq!(seen, theirs.iter().map(|n| n.to_string()).collect());

    // cleared, and the person's own is neither read nor touched
    let own = Own::new(&d);
    let api = Api { files: &own, now: 1_798_000_000, device: "ab12", phone: false, mac: false };
    let before = api.run(&json!({ "do": "state" })).unwrap();
    assert_eq!((&before["counts"]["history"], &before["counts"]["library"]), (&json!(1), &json!(2)));
    api.run(&json!({ "do": "clearHistory" })).unwrap();
    for name in theirs {
        assert!(own.put(name, b"x").is_err() && own.remove(name).is_ok(), "{name}");
        assert_eq!(d.with_client(|c| c.get(name).map_err(|e| e.to_string())).unwrap(), name.as_bytes(), "{name}");
    }
    d.lock(commonty_app_core::lock::Why::Asked);
}

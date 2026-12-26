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
    let api = Api { files: &own, now: 1_798_000_000, device: &id, mac: false };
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
    let api = Api { files: &own, now: 1_798_000_000, device: "ab12", mac: false };
    let before = api.run(&json!({ "do": "state" })).unwrap();
    assert_eq!((&before["counts"]["history"], &before["counts"]["library"]), (&json!(1), &json!(2)));
    api.run(&json!({ "do": "clearHistory" })).unwrap();
    for name in theirs {
        assert!(own.put(name, b"x").is_err() && own.remove(name).is_ok(), "{name}");
        assert_eq!(d.with_client(|c| c.get(name).map_err(|e| e.to_string())).unwrap(), name.as_bytes(), "{name}");
    }
    d.lock(commonty_app_core::lock::Why::Asked);
}

fn turn(d: &Device, on: bool) {
    d.apps(&json!({ "do": "set", "app": APP, "on": on })).unwrap();
}

fn until(what: &str, mut so: impl FnMut() -> bool) {
    let began = std::time::Instant::now();
    while !so() {
        assert!(began.elapsed() < std::time::Duration::from_secs(60), "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

fn no_decoder(_: &str, _: u64, _: Read) -> Option<Vec<f32>> {
    None
}

// shortcuts held now, as a system's own part holds one
static HELD: AtomicU64 = AtomicU64::new(0);
fn hold(sitting: &Sitting) {
    HELD.fetch_add(1, Ordering::SeqCst);
    while working(sitting) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    HELD.fetch_sub(1, Ordering::SeqCst);
}

#[test]
fn turned_off_there_is_no_helper_no_shortcut_and_every_request_is_refused() {
    use commonty_transport::{mem::Hub, Kind as Node, NodeKey, Peer, Roster, Transport};
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let mine = d.with_client(|c| Ok(c.device_key().public())).unwrap();
    let record = format!("{}{}", commonty_voice::helper::DIR, hex::encode(mine));
    let recorded = || Own::new(&d).get(&record).is_some();

    // the other device, one of the person's own, and what it is told when it asks
    let phone = NodeKey([1; 32]);
    let all: Arc<dyn Fn() -> Vec<[u8; 32]> + Send + Sync> = Arc::new(|| vec![[1; 32]]);
    d.net.own().set(d.net.own().asked(), &[9; 32], vec![phone.0], all);
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let boxes = Roster::new();
    for k in [phone, NodeKey(mine)] {
        boxes.set(k, Peer { kind: Node::Device, name: "d".into(), owner: String::new() });
    }
    let hub = Hub::new();
    let alpn = commonty_voice::helper::ALPN.as_bytes().to_vec();
    let here = { let _in = rt.enter(); hub.node(NodeKey(mine), boxes.clone(), vec![alpn.clone()]) };
    let there = { let _in = rt.enter(); hub.node(phone, boxes, vec![]) };
    let ask = || {
        rt.block_on(async {
            let r = commonty_voice_net::Request { languages: vec![], vocabulary: vec![], model: String::new(), pcm: &[0.1; 1600], wait: None };
            // straight to the handler, as one held from before it was turned off
            let serve = async { helper::take(&d, here.accept().await.unwrap()) };
            let addr = here.addr();
            let ((), answer) = tokio::join!(serve, commonty_voice_net::ask(there.as_ref(), &addr, r));
            answer.map(drop).map_err(|e| format!("{e:?}"))
        })
    };

    // on, and helping asked for: it offers itself, and holds the shortcut
    helper::offer(&d, true);
    assert!(!recorded() && ask().unwrap_err().contains("Off"), "helping is off until the person turns it on");
    let settings = d.dictation(&json!({ "do": "state" }), no_decoder).unwrap()["device"].clone();
    let mut helping = settings;
    helping["helper"] = json!(true);
    d.dictation(&json!({ "do": "setDevice", "device": helping }), no_decoder).unwrap();
    // (what setDevice itself publishes finds no model here, so it is told until it stays)
    until("no helper record", || { helper::offer(&d, true); recorded() });
    // no speech model is here, so it fails past the refusals: it was let in
    assert!(!ask().unwrap_err().contains("Refused"));
    // the shortcut `after_unlock` holds where there is a display, and one that needs none
    until("begun", || d.this_sitting().is_some());
    let _ = sitting(&d).unwrap().memory(|l: &mut Live| l.hotkey = false);
    shortcut(&d, hold);
    until("no shortcut", || HELD.load(Ordering::SeqCst) == 1);
    shortcut(&d, hold);

    recorder(&d).unwrap();
    turn(&d, false);
    until("the shortcut is still held", || HELD.load(Ordering::SeqCst) == 0);
    until("still a helper by its record", || !recorded());
    helper::offer(&d, true);
    assert!(!recorded(), "and none is written while it is off");
    let refused = ask().unwrap_err();
    assert!(refused.contains("Off"), "{refused}");
    until("the recorder is still held", || sitting(&d).unwrap().memory(|l: &mut Live| l.recorder.is_none()) == Some(true));
    assert_eq!(recorder(&d).err().unwrap(), OFF, "and none is made again");
    for action in ["state", "start", "models", "level", "stop"] {
        assert_eq!(d.dictation(&json!({ "do": action }), no_decoder).unwrap_err(), OFF, "{action}");
    }
    assert_eq!(d.dictation_transcribe(&[0.0; 16], &|| true).err().unwrap(), OFF);

    // locked and unlocked again while off: nothing begins
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    hooks::after_unlock(&d);
    shortcut(&d, hold);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!((HELD.load(Ordering::SeqCst), recorded()), (0, false));

    // on again: it answers, and the shortcut can be held
    turn(&d, true);
    d.dictation(&json!({ "do": "state" }), no_decoder).unwrap();
    until("no shortcut after it was turned on", || {
        let _ = sitting(&d).unwrap().memory(|l: &mut Live| l.hotkey = false);
        shortcut(&d, hold);
        HELD.load(Ordering::SeqCst) > 0
    });
    d.lock(commonty_app_core::lock::Why::Asked);
    until("held past the lock", || HELD.load(Ordering::SeqCst) == 0);
}

#[test]
fn nothing_is_sent_to_another_device_before_the_person_said_yes_once() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let ask = |action: Value| d.dictation(&action, no_decoder);
    let start = json!({ "do": "start", "mode": "dictate" });
    let key = [1; 32];
    let trust = |keys: Vec<[u8; 32]>| {
        let now = keys.clone();
        d.net.own().set(d.net.own().asked(), &[9; 32], keys, Arc::new(move || now.clone()));
    };
    // a device that says it helps, and is not one of the person's (any more)
    let sha = commonty_voice::models::wanted(Role::Ears).file.sha256;
    let record = commonty_voice::helper::Helper { device: hex::encode(key), reach: String::new(), models: vec![sha.clone()], speed: 9.0, at: now() };
    Own::new(&d).put(&record.path().unwrap(), &serde_json::to_vec(&record).unwrap()).unwrap();
    assert_eq!(helper::unasked(&d), None);
    trust(vec![key]);
    // the window asks, and nothing is recorded meanwhile
    assert!(ask(start.clone()).unwrap()["askOthers"].is_string());
    assert_eq!(recorder(&d).unwrap().recording().map(|_| ()), None);
    let send = || helper::ask(&d, &[0.1; 1600], vec![], vec![], &sha).unwrap_err();
    assert!(send().contains("may hear"), "not asked yet: not sent");
    ask(json!({ "do": "others", "on": false })).unwrap();
    assert!(send().contains("may hear") && helper::unasked(&d).is_none(), "a no is a no, and asked once");
    ask(json!({ "do": "others", "on": true })).unwrap();
    assert!(!send().contains("may hear") && helper::unasked(&d).is_none());
    assert_eq!(ask(json!({ "do": "state" })).unwrap()["device"]["others"], true);
    d.lock(commonty_app_core::lock::Why::Asked);
}

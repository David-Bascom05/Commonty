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
    own.put(&live_path("m2"), b"{\"device\":\"\",\"at\":1,\"notes\":[[1.0,\"typed so far\"]]}").unwrap();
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
    let send = || helper::Remote::new(d.clone()).ask(&[0.1; 1600], &[], &[]).unwrap_err();
    assert!(send().contains("may hear"), "not asked yet: not sent");
    ask(json!({ "do": "others", "on": false })).unwrap();
    assert!(send().contains("may hear") && helper::unasked(&d).is_none(), "a no is a no, and asked once");
    // and nothing is recorded that nobody would recognise
    assert!(ask(start.clone()).unwrap_err().contains("speech model first"));
    ask(json!({ "do": "others", "on": true })).unwrap();
    assert!(!send().contains("may hear") && helper::unasked(&d).is_none());
    trust(vec![]);
    assert!(ask(start.clone()).unwrap_err().contains("speech model first"), "the one that offered is no longer the person's");
    assert_eq!(ask(json!({ "do": "state" })).unwrap()["device"]["others"], true);
    d.lock(commonty_app_core::lock::Why::Asked);
}

/// Three of one person's devices joined in memory: `asks` has no speech model, the two others have one and offer to help, the
/// first of them the faster. `heard`: what each was asked, in samples; `slow`: how long each takes over it.
struct Three {
    _tmp: tempfile::TempDir,
    rt: tokio::runtime::Runtime,
    asks: Device,
    helps: Vec<Device>,
    remote: Arc<helper::Remote>,
    heard: [Arc<std::sync::Mutex<Vec<usize>>>; 2],
    slow: [Arc<AtomicU64>; 2],
    hurried: Arc<AtomicU64>,
    connections: Arc<AtomicU64>,
}

struct Theirs(Arc<std::sync::Mutex<Vec<usize>>>, Arc<AtomicU64>, Arc<AtomicU64>, std::sync::atomic::AtomicBool);
impl commonty_ai_runtime::backend::Backend for Theirs {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "test".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::{Done, Event, Finish, Job};
        let Job::Transcribe { pcm, .. } = job else { panic!("only hearing is asked of another device") };
        self.0.lock().unwrap().push(pcm.len());
        self.3.store(false, Ordering::SeqCst);
        let t = std::time::Instant::now();
        while t.elapsed().as_millis() < self.1.load(Ordering::SeqCst) as u128 {
            if self.3.load(Ordering::SeqCst) {
                return Ok(Done { usage: Default::default(), finish: Finish::Stopped });
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = out(Event::Segment { start: 0.0, end: 1.0, text: "Good morning.".into(), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn hurry(&self) {
        self.2.fetch_add(1, Ordering::SeqCst);
        self.3.store(true, Ordering::SeqCst);
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

fn three() -> Three {
    use commonty_transport::{mem::Hub, Kind as Node, NodeKey, Peer, Roster, Transport};
    register();
    let tmp = tempfile::tempdir().unwrap();
    let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
    let all: Vec<Device> = ["asks", "first", "second"].iter().map(|n| { std::fs::create_dir(tmp.path().join(n)).unwrap(); alone(&tmp.path().join(n)) }).collect();
    let keys: Vec<[u8; 32]> = all.iter().map(|d| { d.unlock(Some(PIN)).unwrap(); d.with_client(|c| Ok(c.device_key().public())).unwrap() }).collect();
    let boxes = Roster::new();
    for k in &keys {
        boxes.set(NodeKey(*k), Peer { kind: Node::Device, name: "d".into(), owner: String::new() });
    }
    let hub = Hub::new();
    let alpn = commonty_voice::helper::ALPN.as_bytes().to_vec();
    let ends: Vec<Arc<dyn Transport>> = { let _in = rt.enter(); keys.iter().map(|k| hub.node(NodeKey(*k), boxes.clone(), vec![alpn.clone()]) as Arc<dyn Transport>).collect() };
    for d in &all {
        let now = keys.clone();
        d.net.own().set(d.net.own().asked(), &[9; 32], keys.clone(), Arc::new(move || now.clone()));
    }
    let heard: [Arc<std::sync::Mutex<Vec<usize>>>; 2] = Default::default();
    let slow: [Arc<AtomicU64>; 2] = Default::default();
    let (hurried, connections): (Arc<AtomicU64>, Arc<AtomicU64>) = Default::default();
    for (i, d) in all[1..].iter().enumerate() {
        let mut settings = d.dictation(&json!({ "do": "state" }), no_decoder).unwrap()["device"].clone();
        settings["helper"] = json!(true);
        d.dictation(&json!({ "do": "setDevice", "device": settings }), no_decoder).unwrap();
        let ears = Arc::new(Theirs(heard[i].clone(), slow[i].clone(), hurried.clone(), Default::default()));
        let engines = commonty_voice_run::Engines { ears, brain: None, vad: None, warm: None };
        let _ = sitting(d).unwrap().memory(|l: &mut Live| l.helping = Some(Arc::new(helper::Helping { engines, lane: Default::default(), used: std::sync::Mutex::new(std::time::Instant::now()) })));
        let (d, end, n) = (d.clone(), ends[i + 1].clone(), connections.clone());
        rt.spawn(async move { while let Some(c) = end.accept().await { n.fetch_add(1, Ordering::SeqCst); helper::take(&d, c); } });
        let record = commonty_voice::helper::Helper { device: hex::encode(keys[i + 1]), reach: String::new(), models: vec![commonty_voice::models::wanted(Role::Ears).file.sha256], speed: 9.0 - i as f32, at: now() };
        Own::new(&all[0]).put(&record.path().unwrap(), &serde_json::to_vec(&record).unwrap()).unwrap();
    }
    let (from, there, on) = (ends[0].clone(), ends.clone(), rt.handle().clone());
    let names = keys.clone();
    let way = Box::new(move |d: &Device, k: &[u8; 32]| {
        let i = names.iter().position(|n| n == k).filter(|_| d.net.own().has(k))?;
        Some((there[i].addr(), from.clone(), on.clone()))
    });
    let remote = Arc::new(helper::Remote::by(all[0].clone(), way));
    all[0].dictation(&json!({ "do": "others", "on": true }), no_decoder).unwrap();
    let mut all = all.into_iter();
    Three { _tmp: tmp, rt, asks: all.next().unwrap(), helps: all.collect(), remote, heard, slow, hurried, connections }
}

/// A microphone that hears a tone, as fast as it sounds
struct Tone;
struct Heard(Arc<std::sync::atomic::AtomicBool>);
impl commonty_voice_run::Capture for Heard {
    fn level(&self) -> f32 {
        0.5
    }
}
impl Drop for Heard {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}
impl commonty_voice_run::Source for Tone {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn commonty_voice_run::Capture>, String> {
        let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let c = closed.clone();
        std::thread::spawn(move || while !c.load(Ordering::SeqCst) {
            sink(&(0..320).map(|i| (i as f32 * 0.3).sin() * 0.5).collect::<Vec<_>>());
            std::thread::sleep(std::time::Duration::from_millis(20));
        });
        Ok(Box::new(Heard(closed)))
    }
}

#[test]
fn another_of_the_persons_devices_hears_a_dictation_while_it_is_spoken_over_one_connection() {
    let t = three();
    let rec = Arc::new(Recorder::new(Arc::new(Tone)));
    rec.supervise(&models_dir(&t.asks), worker_command());
    rec.use_helper(t.remote.clone());
    let _ = sitting(&t.asks).unwrap().memory(|l: &mut Live| l.recorder = Some(rec.clone()));
    let ask = |a: Value| t.asks.dictation(&a, no_decoder).unwrap();
    assert_eq!(ask(json!({ "do": "start", "mode": "dictate" }))["recording"], true);
    // its words are there, and the device that hears them is named, before the person has finished
    until("nothing was heard while it was spoken", || ask(json!({ "do": "level" }))["heard"] == "Good morning.");
    assert!(ask(json!({ "do": "level" }))["heardBy"]["name"].is_string());
    until("not heard again as it went on", || t.heard[0].lock().unwrap().len() >= 2);
    let done = ask(json!({ "do": "stop" }));
    assert_eq!(done["text"], "Good morning.");
    assert!(done["heardBy"]["name"].is_string(), "{done}");
    assert_eq!((t.connections.load(Ordering::SeqCst), t.heard[1].lock().unwrap().len()), (1, 0), "one connection, and nobody else heard it");
    // the next one is another connection, and names nobody before it is heard
    ask(json!({ "do": "start", "mode": "dictate" }));
    assert_eq!(ask(json!({ "do": "level" }))["heardBy"], Value::Null);
    until("the second was not heard", || t.connections.load(Ordering::SeqCst) == 2);
    ask(json!({ "do": "stop" }));
    // a meeting is nobody else's to hear
    assert!(t.asks.dictation(&json!({ "do": "start", "mode": "meeting" }), no_decoder).unwrap_err().contains("speech model"));
}

#[test]
fn a_request_given_up_ends_on_the_other_device_and_the_next_is_answered_on_the_same_connection() {
    use commonty_ai_runtime::backend::Backend;
    let t = three();
    t.slow[0].store(20_000, Ordering::SeqCst);
    let began = std::time::Instant::now();
    std::thread::scope(|s| {
        let asked = s.spawn(|| t.remote.ask(&[0.1; 16_000], &[], &[]));
        until("it was not asked", || t.heard[0].lock().unwrap().len() == 1);
        t.remote.hurry();
        assert_eq!(asked.join().unwrap(), Ok(None));
    });
    until("the other device goes on with it", || t.hurried.load(Ordering::SeqCst) == 1);
    t.slow[0].store(0, Ordering::SeqCst);
    // nobody asks: nothing is given up, now or later
    t.remote.hurry();
    assert_eq!(t.remote.ask(&[0.1; 16_000], &[], &[]).unwrap().unwrap().0, "Good morning.");
    assert!(began.elapsed().as_secs() < 15, "it was waited for");
    assert_eq!((t.connections.load(Ordering::SeqCst), t.heard[1].lock().unwrap().len()), (1, 0));
}

#[test]
fn a_device_that_goes_while_it_hears_is_followed_by_the_next_and_both_are_named() {
    let t = three();
    let ask = || t.remote.ask(&[0.1; 16_000], &[], &[]);
    assert!(ask().unwrap().is_some());
    // turned off while it is at the next
    t.slow[0].store(20_000, Ordering::SeqCst);
    std::thread::scope(|s| {
        let asked = s.spawn(ask);
        until("it was not asked", || t.heard[0].lock().unwrap().len() == 2);
        turn(&t.helps[0], false);
        assert_eq!(asked.join().unwrap().unwrap().unwrap().0, "Good morning.");
    });
    assert_eq!(t.heard[1].lock().unwrap().len(), 1);
    assert!(sitting(&t.helps[0]).unwrap().memory(|l: &mut Live| l.helping.is_none()).unwrap(), "its model is let go");
    // each by its name, once
    let _ = sitting(&t.asks).unwrap().memory(|l: &mut Live| l.heard_by = None);
    ["Kitchen PC", "Kitchen PC", "Laptop", "Laptop"].iter().for_each(|n| helper::hears(&t.asks, n));
    assert_eq!(heard_by(&t.asks)["name"], "Kitchen PC and Laptop");
    // no longer allowed: the one that is still there is sent nothing either
    t.asks.dictation(&json!({ "do": "others", "on": false }), no_decoder).unwrap();
    assert!(ask().unwrap_err().contains("may hear"));
    // allowed again, and the last one is no longer one of the person's devices
    t.asks.dictation(&json!({ "do": "others", "on": true }), no_decoder).unwrap();
    t.asks.net.own().set(t.asks.net.own().asked(), &[9; 32], vec![], Arc::new(Vec::new));
    assert!(ask().is_err());
    assert_eq!(t.heard[1].lock().unwrap().len(), 1, "nothing was sent to it");
    drop(t.rt);
}

// an engine that hears "Good morning." and, while it is at it, does `meanwhile`
struct Hears<F>(F);
impl<F: Fn() + Send + Sync> commonty_ai_runtime::backend::Backend for Hears<F> {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "test".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::{Done, Event, Finish, Job};
        (self.0)();
        // silence is no words
        if matches!(job, Job::Transcribe { pcm, .. } if pcm.iter().any(|s| *s != 0.0)) {
            out(Event::Segment { start: 0.0, end: 1.0, text: "Good morning.".into(), lang: Some("en".into()) });
        }
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

// a second of sound at once
struct Second;
impl commonty_voice_run::Capture for Second {
    fn level(&self) -> f32 {
        0.5
    }
}
impl commonty_voice_run::Source for Second {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn commonty_voice_run::Capture>, String> {
        sink(&[0.1; 16_000]);
        Ok(Box::new(Second))
    }
}

struct Nowhere;
impl host::Platform for Nowhere {
    fn active_app(&mut self) -> Option<String> {
        None
    }
    fn type_text(&mut self, _: &str, _: commonty_voice::pipeline::Mode) -> Result<(), commonty_voice::dictator::TypeError> {
        Ok(())
    }
    fn paste_text(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

// what the shortcut's thread is given to type, when `meanwhile` happens as the engine is at it
fn given_to_type(d: &Device, meanwhile: impl Fn() + Send + Sync + 'static) -> Result<String, String> {
    use commonty_voice::dictator::Host;
    let id = device_id(d).unwrap();
    let engines = commonty_voice_run::Engines { ears: Arc::new(Hears(meanwhile)), brain: None, vad: None, warm: None };
    let rec = Arc::new(Recorder::with_engines(Arc::new(Second), engines));
    sitting(d).unwrap().memory(|l: &mut Live| l.recorder = Some(rec.clone())).unwrap();
    let run = rec.start(Kind::Dictation, None).unwrap();
    drop(rec);
    host::Hosted { device: d, id: &id, platform: &mut Nowhere }.finish(run, None)
}

#[test]
fn what_was_said_is_typed_and_told_to_the_page_and_never_typed_after_a_lock_or_when_turned_off() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let said = |d: &Device| d.dictation(&json!({ "do": "status" }), no_decoder).unwrap()["said"].as_u64().unwrap();
    assert_eq!(said(&d), 0);
    assert_eq!(given_to_type(&d, || {}).unwrap(), "Good morning.");
    assert_eq!(said(&d), 1, "the Record page loads its list again");

    let off = d.clone();
    assert!(given_to_type(&d, move || turn(&off, false)).is_err(), "turned off meanwhile");
    turn(&d, true);
    let locks = d.clone();
    assert!(given_to_type(&d, move || locks.lock(commonty_app_core::lock::Why::Asked)).is_err(), "locked meanwhile");
}

// a microphone that gives so many seconds at once, a second of speech and then quiet, and says whether it is open
struct Gives(usize, Arc<std::sync::atomic::AtomicBool>);
struct Closes(Arc<std::sync::atomic::AtomicBool>);
impl commonty_voice_run::Capture for Closes {
    fn level(&self) -> f32 {
        0.5
    }
}
impl Drop for Closes {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
impl commonty_voice_run::Source for Gives {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn commonty_voice_run::Capture>, String> {
        let mut pcm = vec![0.0; self.0 * 16_000];
        pcm[..16_000].fill(0.1);
        sink(&pcm);
        self.1.store(true, Ordering::SeqCst);
        Ok(Box::new(Closes(self.1.clone())))
    }
}

// a device whose recorder has this engine and hears so many seconds
fn hearing(dir: &std::path::Path, seconds: usize, ears: Arc<dyn commonty_ai_runtime::backend::Backend>) -> Device {
    register();
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    hears(&d, seconds, ears);
    d
}

fn hears(d: &Device, seconds: usize, ears: Arc<dyn commonty_ai_runtime::backend::Backend>) -> Arc<std::sync::atomic::AtomicBool> {
    let open = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let rec = Recorder::with_engines(Arc::new(Gives(seconds, open.clone())), commonty_voice_run::Engines { ears, brain: None, vad: None, warm: None });
    sitting(d).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
    open
}

fn begin_as(d: &Device, kind: Kind) -> u64 {
    let id = device_id(d).unwrap();
    begin_recording(d, &Api { files: &Own::new(d), now: now(), device: &id, mac: false }, kind, None).unwrap()
}

fn ask(d: &Device, action: Value) -> Result<Value, String> {
    d.dictation(&action, no_decoder)
}

fn meetings(d: &Device) -> Value {
    ask(d, json!({ "do": "library", "folder": "", "query": "", "sort": "newest", "kinds": ["meeting"] })).unwrap()
}

#[test]
fn the_shortcut_neither_ends_nor_types_a_meeting() {
    use commonty_voice::dictator::{Dictator, Edge};
    // the meeting's own Stop, below, is what ends it
    struct Types(Vec<String>);
    impl host::Platform for Types {
        fn active_app(&mut self) -> Option<String> {
            None
        }
        fn type_text(&mut self, text: &str, _: commonty_voice::pipeline::Mode) -> Result<(), commonty_voice::dictator::TypeError> {
            self.0.push(text.into());
            Ok(())
        }
        fn paste_text(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let id = device_id(&d).unwrap();
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "ask Sam" })).unwrap();
    let (mut types, mut chord) = (Types(vec![]), Dictator::default());
    let s = std::time::Duration::from_secs;
    for (edge, at) in [(Edge::Down, s(1)), (Edge::Up, s(3)), (Edge::Down, s(5)), (Edge::Up, s(5)), (Edge::Down, s(7)), (Edge::Up, s(9))] {
        chord.edge_at(&mut host::Hosted { device: &d, id: &id, platform: &mut types }, edge, at);
    }
    assert!(types.0.is_empty(), "{:?}", types.0);
    assert_eq!(recorder(&d).unwrap().recording().map(|r| r.0), Some(Kind::Meeting), "it goes on");
    let text = ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("ask Sam") && text.contains("Good morning."), "{text}");
}

#[test]
fn a_meetings_notes_go_only_when_the_meeting_is_saved_and_what_is_left_over_is_offered() {
    let tmp = tempfile::tempdir().unwrap();
    let there = Arc::new(std::sync::atomic::AtomicBool::new(false));
    // while the meeting is recognised its notes are still on the disk
    let (disk, seen) = (Arc::new(std::sync::Mutex::new(None::<Device>)), there.clone());
    let of = disk.clone();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(move || {
        let d = of.lock().unwrap().clone().unwrap();
        seen.store(!Own::new(&d).list(LIVE).is_empty(), Ordering::SeqCst);
    })));
    *disk.lock().unwrap() = Some(d.clone());
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "ask Sam" })).unwrap();
    assert_eq!(meetings(&d)["left"], json!([]), "a meeting going on is not left over");
    // Record pressed again, in another window: refused, and it takes nothing
    let id = device_id(&d).unwrap();
    assert!(begin_recording(&d, &Api { files: &Own::new(&d), now: now(), device: &id, mac: false }, Kind::Meeting, None).is_err());
    ask(&d, json!({ "do": "note", "text": "and Kim" })).unwrap();
    let text = ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(there.load(Ordering::SeqCst), "kept until the meeting is saved");
    assert!(text.contains("ask Sam") && text.contains("and Kim"), "{text}");
    let list = meetings(&d);
    assert_eq!((list["entries"].as_array().unwrap().len(), &list["left"]), (1, &json!([])));
    let own = Own::new(&d);
    assert!(own.list(LIVE).iter().all(|p| own.get(p).is_none()), "and gone after it");

    // a lock in the middle of the next one, and then other recordings
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "the pier" })).unwrap();
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    hears(&d, 1, Arc::new(Hears(|| {})));
    for kind in [Kind::Dictation, Kind::Meeting] {
        begin_as(&d, kind);
        ask(&d, json!({ "do": "stop" })).unwrap();
    }
    let list = meetings(&d);
    assert_eq!((list["entries"].as_array().unwrap().len(), list["left"].as_array().unwrap().len()), (2, 1), "{list}");
    let left = list["left"][0]["id"].clone();
    let kept = ask(&d, json!({ "do": "keepNotes", "id": left })).unwrap();
    assert!(kept["entry"]["text"].as_str().unwrap().contains("the pier"), "{kept}");
    let list = meetings(&d);
    assert_eq!((list["entries"].as_array().unwrap().len(), &list["left"]), (3, &json!([])));
    assert!(ask(&d, json!({ "do": "keepNotes", "id": left })).is_err(), "once");
    // a removal that was cut off: the meeting is saved, so its notes are not offered again
    own.put(&live_path(left.as_str().unwrap()), json!({ "device": id, "at": 1, "notes": [[1.0, "the pier"]] }).to_string().as_bytes()).unwrap();
    assert_eq!(meetings(&d)["left"], json!([]));
    // another device's meeting may still go on
    own.put(&live_path("x1"), json!({ "device": "other", "at": now(), "notes": [[1.0, "theirs"]] }).to_string().as_bytes()).unwrap();
    assert_eq!(meetings(&d)["left"], json!([]));
}

#[test]
fn a_recording_the_engine_fails_is_kept_with_its_notes_and_the_person_is_told() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    // no model and no engine: as where it cannot be loaded
    let rec = Recorder::new(Arc::new(Gives(1, Default::default())));
    sitting(&d).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "ask Sam" })).unwrap();
    for how in ["stop", "retry"] {
        let e = ask(&d, json!({ "do": how })).unwrap_err();
        assert!(e.contains("Try again"), "{e}");
        assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["kept"], true);
        assert_eq!(meetings(&d)["left"], json!([]), "its notes wait with it");
    }
}

#[test]
fn a_forgotten_dictation_ends_where_nothing_more_is_kept_with_its_text_kept_and_said() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let open = hears(&d, commonty_voice::audio::MAX_SECONDS + 1, Arc::new(Hears(|| {})));
    let told = |d: &Device| ask(d, json!({ "do": "status" })).unwrap()["notice"].as_str().unwrap_or("").to_string();
    begin_as(&d, Kind::Dictation);
    until("it ends by itself", || !told(&d).is_empty());
    assert!(told(&d).contains("stopped after 10 minutes") && told(&d).contains("history"), "{}", told(&d));
    // what keeps the app from locking itself is a recording going on
    assert_eq!(ask(&d, json!({ "do": "level" })).unwrap()["recording"], Value::Null);
    assert!(!open.load(Ordering::SeqCst), "the microphone is closed");
    assert_eq!(ask(&d, json!({ "do": "history" })).unwrap()["records"][0]["text"], "Good morning.");
    // with no history kept, it is a note: nobody has seen the text yet
    let mut account = ask(&d, json!({ "do": "state" })).unwrap()["account"].clone();
    account["history"] = json!("off");
    ask(&d, json!({ "do": "setAccount", "account": account })).unwrap();
    begin_as(&d, Kind::Dictation);
    until("the second", || told(&d).contains("Notes"));
    let notes = ask(&d, json!({ "do": "library", "kinds": ["dictation"] })).unwrap();
    assert_eq!(notes["entries"][0]["text"], "Good morning.");
}

// a decoder that asks for a piece in the middle and one past the end
static PIECES: AtomicU64 = AtomicU64::new(0);
fn reads_pieces(ext: &str, total: u64, read: Read) -> Option<Vec<f32>> {
    let right = (ext, total) == ("m4a", 3 << 20) && read(1 << 20, 4).is_ok_and(|b| b.len() == 4) && read(total, 1).is_err();
    PIECES.store(u64::from(right), Ordering::SeqCst);
    None
}

fn big_files(dir: &std::path::Path) -> Vec<PathBuf> {
    let mut out = vec![];
    for e in std::fs::read_dir(dir).unwrap().map(|e| e.unwrap()) {
        if e.path().is_dir() {
            out.extend(big_files(&e.path()));
        } else if e.metadata().unwrap().len() > 100_000 {
            out.push(e.path());
        }
    }
    out
}

#[test]
fn a_recording_is_measured_before_it_is_read_and_read_in_the_pieces_asked_for() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    // (bytes that do not compress away)
    let mut x = 1u64;
    let bytes: Vec<u8> = (0..3u32 << 20).map(|_| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; (x >> 32) as u8 }).collect();
    let name = "Recordings/talk.m4a";
    d.with_client_mut(|c| c.put(name, &bytes).map(drop).map_err(|e| e.to_string())).unwrap();
    // what the file is made of is put away: whoever reads a byte of it fails
    let away: Vec<PathBuf> = big_files(tmp.path());
    assert!(!away.is_empty());
    for p in &away {
        std::fs::rename(p, p.with_extension("away")).unwrap();
    }
    assert!(d.with_client(|c| c.get(name).map_err(|e| e.to_string())).is_err());
    assert!(in_pieces(&d, name, (3 << 20) - 1).err().unwrap().contains("too large"));
    assert!(in_pieces(&d, "Recordings/none.m4a", MOST_FILE).is_err());
    for p in &away {
        std::fs::rename(p.with_extension("away"), p).unwrap();
    }
    assert!(d.dictation(&json!({ "do": "transcribe", "path": name }), reads_pieces).is_err());
    assert_eq!(PIECES.load(Ordering::SeqCst), 1);
    let (total, read) = in_pieces(&d, name, MOST_FILE).unwrap();
    assert_eq!(read(1 << 20, 4).as_deref(), Ok(&bytes[1 << 20..(1 << 20) + 4]));
    assert_eq!(read(total - 2, 100).as_deref(), Ok(&bytes[bytes.len() - 2..]));
    d.lock(commonty_app_core::lock::Why::Asked);
    assert!(read(0, 4).is_err(), "nothing of the file is held: a lock ends the reading");
}

// spoken into a message of another app: its words are handed back, and neither history nor the Record page has them
#[test]
fn what_is_spoken_into_a_message_goes_there_and_nowhere_else() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 2, Arc::new(Hears(|| {})));
    let level = || ask(&d, json!({ "do": "level" })).unwrap();
    let begin = || {
        let run = begin_as(&d, Kind::Dictation);
        sitting(&d).unwrap().memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now()))).unwrap();
        run
    };
    let run = begin();
    assert_eq!((level()["run"].as_u64(), &level()["talk"]), (Some(run), &json!(true)));
    assert!(ask(&d, json!({ "do": "talked", "run": run + 1 })).is_err(), "another recording is not ended by it");
    assert_eq!(ask(&d, json!({ "do": "talked", "run": run })).unwrap(), json!({ "text": "Good morning." }));
    // thrown away
    let run = begin();
    ask(&d, json!({ "do": "talked", "run": run, "drop": true })).unwrap();
    assert_eq!((&level()["recording"], &level()["talk"]), (&Value::Null, &json!(false)));
    assert_eq!(ask(&d, json!({ "do": "history", "query": "" })).unwrap()["records"], json!([]));
    assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["said"], 0);
    // the bar of a page loaded again asks each second and does not keep it; its own page, which names it, does
    let nearly = |run| sitting(&d).unwrap().memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now() - LEFT_ALONE + std::time::Duration::from_millis(400)))).unwrap();
    let run = begin();
    nearly(run);
    ask(&d, json!({ "do": "level", "run": run })).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(900));
    assert_eq!(level()["run"], run, "its page asked after it");
    nearly(run);
    until("only the bar asks: dropped", || level()["run"].is_null());
    // its page is gone, and never said so
    let run = begin();
    sitting(&d).unwrap().memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now() - LEFT_ALONE))).unwrap();
    until("nobody asked after it: dropped", || sitting(&d).unwrap().memory(|l: &mut Live| l.recorder.as_ref().unwrap().run()).unwrap().is_none());
    // a dictation of its own is not one
    begin_as(&d, Kind::Dictation);
    assert_eq!(level()["talk"], json!(false));
}

// what the phone's keyboard asks (keyboard.rs), for an ordinary field, one that asks that nothing be kept, and a password's
const PLAIN: (i64, i64) = (0x1, 0);
const PRIVATE: (i64, i64) = (0x1, 0x0100_0000);
const SECRET: (i64, i64) = (0x81, 0);
fn keys(d: &Device, what: &str, field: (i64, i64), run: Option<u64>, before: &str) -> Value {
    keyboard::keyboard(Some(d), &json!({ "do": what, "run": run, "field": { "type": field.0, "options": field.1, "app": "Chat", "before": before } }))
}
// a file of the speech model's name and size, with nothing in it: the engines here do not read it
fn with_model(d: &Device) {
    Store::new(&models_dir(d)).unwrap();
    for w in models::files(Role::Ears) {
        std::fs::File::create(models_dir(d).join(&w.file.sha256)).unwrap().set_len(w.file.size).unwrap();
    }
}
fn texts(d: &Device) -> Vec<String> {
    ask(d, json!({ "do": "history", "query": "" })).unwrap()["records"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect()
}

#[test]
fn the_voice_keyboard_writes_into_the_field_and_keeps_only_what_the_field_allows() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 2, Arc::new(Hears(|| {})));
    with_model(&d);
    let open = hears(&d, 2, Arc::new(Hears(|| {})));
    // before the first unlock, too
    let look = |f: (i64, i64)| keyboard::keyboard(None, &json!({ "do": "look", "field": { "type": f.0, "options": f.1 } }));
    assert_eq!(look(PLAIN), json!({ "say": "Commonty is locked", "open": true }));
    assert_eq!(look(SECRET), json!({ "say": "Not in a password field", "open": false }));
    // a password: no microphone, whatever the keyboard does
    for what in ["look", "begin"] {
        assert_eq!(keys(&d, what, SECRET, None, ""), json!({ "say": "Not in a password field", "open": false }));
    }
    assert!(!open.load(Ordering::SeqCst));
    // a field that asks that nothing be kept
    let begin = |f| keys(&d, "begin", f, None, "")["run"].as_u64().unwrap();
    assert_eq!(keys(&d, "end", PRIVATE, Some(begin(PRIVATE)), ""), json!({ "text": "Good morning." }));
    assert_eq!(texts(&d), Vec::<String>::new());
    // an ordinary one, after a word and after a space
    assert_eq!(keys(&d, "end", PLAIN, Some(begin(PLAIN)), "o"), json!({ "text": " Good morning." }));
    assert_eq!(texts(&d), ["Good morning."]);
    assert_eq!(keys(&d, "end", PLAIN, Some(begin(PLAIN)), " "), json!({ "text": "Good morning." }));
    // dropped with its field: the microphone closes, and nothing of it is anywhere
    let run = begin(PLAIN);
    assert_eq!(keys(&d, "drop", PLAIN, Some(run), ""), json!({ "ok": true }));
    assert!(!open.load(Ordering::SeqCst));
    assert_eq!(keys(&d, "end", PLAIN, Some(run), "")["say"], NOT_RECORDING);
    assert_eq!(texts(&d).len(), 2);
    // it became a password's meanwhile: the microphone closes, whichever comes first
    for what in ["level", "end"] {
        let run = begin(PLAIN);
        assert_eq!(keys(&d, what, SECRET, Some(run), ""), json!({ "say": "Not in a password field", "open": false, "dropped": true }));
        assert!(!open.load(Ordering::SeqCst), "{what}");
    }
    assert_eq!(texts(&d).len(), 2);
    // an app never dictated into
    let mut account = ask(&d, json!({ "do": "state" })).unwrap()["account"].clone();
    account["modes"] = json!([{ "app": "Chat", "mode": "raw", "never": true }]);
    ask(&d, json!({ "do": "setAccount", "account": account })).unwrap();
    assert_eq!(keys(&d, "begin", PLAIN, None, "")["say"], "Dictation is off in this app");
}

#[test]
fn the_voice_keyboard_does_nothing_while_locked_or_turned_off_and_ends_when_it_is_gone() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 2, Arc::new(Hears(|| {})));
    with_model(&d);
    let open = hears(&d, 2, Arc::new(Hears(|| {})));
    // killed by the phone: nobody asks after the recording any more
    let run = keys(&d, "begin", PLAIN, None, "")["run"].as_u64().unwrap();
    assert_eq!(keys(&d, "level", PLAIN, Some(run), "")["run"], run);
    sitting(&d).unwrap().memory(|l: &mut Live| l.talk = Some((run, std::time::Instant::now() - LEFT_ALONE))).unwrap();
    until("dropped", || !open.load(Ordering::SeqCst));
    assert_eq!(texts(&d), Vec::<String>::new());
    let run = keys(&d, "begin", PLAIN, None, "")["run"].as_u64().unwrap();
    turn(&d, false);
    assert_eq!(keys(&d, "begin", PLAIN, None, ""), json!({ "say": OFF, "open": true }));
    turn(&d, true);
    d.lock(commonty_app_core::lock::Why::Asked);
    for what in ["look", "begin", "level", "end", "drop"] {
        assert_eq!(keys(&d, what, PLAIN, Some(run), "")["say"], "Commonty is locked", "{what}");
    }
    assert!(!open.load(Ordering::SeqCst));
}

#[test]
fn what_could_not_be_recognised_in_a_field_that_wants_nothing_kept_is_not_kept_for_another_try() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 2, Arc::new(Hears(|| {})));
    with_model(&d);
    // no model and no engine: as where it cannot be loaded
    let rec = Recorder::new(Arc::new(Gives(2, Default::default())));
    sitting(&d).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
    for (field, kept) in [(PRIVATE, false), (PLAIN, true)] {
        // (the engine throws one away that is not what its name says)
        with_model(&d);
        let began = keys(&d, "begin", field, None, "");
        let run = began["run"].as_u64().unwrap_or_else(|| panic!("{began}"));
        let said = keys(&d, "end", field, Some(run), "");
        assert_eq!(said["say"].as_str().unwrap().contains("Try again"), kept, "{said}");
        assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["kept"], kept);
    }
}

#[test]
fn a_phone_without_a_speech_model_is_heard_by_the_persons_computer_and_told_which() {
    let t = three();
    let rec = Recorder::new(Arc::new(Gives(2, Default::default())));
    rec.use_helper(t.remote.clone());
    sitting(&t.asks).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
    assert_eq!(keys(&t.asks, "look", PLAIN, None, ""), json!({ "ok": true }));
    let run = keys(&t.asks, "begin", PLAIN, None, "")["run"].as_u64().unwrap();
    let said = keys(&t.asks, "end", PLAIN, Some(run), "");
    assert!(!said["text"].as_str().unwrap_or("").is_empty(), "{said}");
    assert!(!t.heard[0].lock().unwrap().is_empty(), "the first computer heard it");
}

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
    let api = Api { files: &own, now: now(), sure: None, device: &id, mac: false };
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
    let mut every = BTreeSet::from(["settings", "history", "library", "live", "claims"]);
    if cfg!(target_os = "linux") {
        every.insert("portal");
    }
    assert_eq!(kinds, every);
    // as the boxes and every other device get them
    for name in &kept {
        assert!(keeper(name).is_some(), "{name}");
        assert_eq!(commonty_app_core::names::find(name, |n| (n == name).then(|| name.clone())), None, "found by no name in Files or its search");
        let bytes = Own::new(&d).get(name).unwrap().unwrap();
        d.with_client_mut(|c| c.put(name, &bytes).map(drop).map_err(|e| e.to_string())).unwrap();
    }
    let seen: BTreeSet<String> = d.personal_things().unwrap().into_iter().map(|t| shown(&t.name)).collect();
    assert_eq!(seen, theirs.iter().map(|n| n.to_string()).collect());

    // cleared, and the person's own is neither read nor touched
    let own = Own::new(&d);
    let api = Api { files: &own, now: now(), sure: None, device: "ab12", mac: false };
    let before = api.run(&json!({ "do": "state" })).unwrap();
    assert_eq!((&before["counts"]["history"], &before["counts"]["library"]), (&json!(1), &json!(2)));
    api.run(&json!({ "do": "clearHistory" })).unwrap();
    for name in theirs {
        assert!(own.put(name, b"x").is_err() && own.remove(name).is_err(), "{name}");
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
fn turned_off_there_is_no_shortcut_and_every_request_is_refused() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    // the shortcut `after_unlock` holds where there is a display, and one that needs none
    until("begun", || d.this_sitting().is_some());
    let _ = sitting(&d).unwrap().memory(|l: &mut Live| l.hotkey = false);
    shortcut(&d, hold);
    until("no shortcut", || HELD.load(Ordering::SeqCst) == 1);
    shortcut(&d, hold);

    recorder(&d).unwrap();
    turn(&d, false);
    until("the shortcut is still held", || HELD.load(Ordering::SeqCst) == 0);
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
    assert_eq!(HELD.load(Ordering::SeqCst), 0);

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
fn with_no_speech_model_here_nothing_is_recorded() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    for mode in ["dictate", "meeting"] {
        let said = d.dictation(&json!({ "do": "start", "mode": mode }), no_decoder).unwrap_err();
        assert!(said.contains("speech model"), "{said}");
    }
    assert!(recorder(&d).unwrap().recording().is_none());
    d.lock(commonty_app_core::lock::Why::Asked);
}

#[test]
fn a_model_that_came_takes_back_that_it_was_missing_and_nothing_else() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let told = || ask(&d, json!({ "do": "status" })).unwrap()["notice"].clone();
    // by the shortcut
    notice(&d, can_hear(&d).unwrap_err());
    assert!(told().as_str().unwrap().contains("speech model"));
    model_came(&sitting(&d).unwrap());
    assert_eq!(told(), Value::Null);
    notice(&d, "What you said was not kept in your history: full.".into());
    model_came(&sitting(&d).unwrap());
    assert!(told().as_str().unwrap().contains("not kept"));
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
    fn keys_held(&mut self) -> bool {
        false
    }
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
    let engines = commonty_voice_run::Engines { ears: Arc::new(Hears(meanwhile)), brain: None, vad: None, warm: None, anew: None };
    let rec = Arc::new(Recorder::with_engines(Arc::new(Second), engines));
    sitting(d).unwrap().memory(|l: &mut Live| l.recorder = Some(rec.clone())).unwrap();
    let run = rec.start(Kind::Dictation, None).unwrap();
    drop(rec);
    let s = sitting(d).unwrap();
    let mut host = host::Hosted { sitting: &s, id: &id, platform: &mut Nowhere, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false };
    host.finish(run, None)
}

#[test]
fn a_tone_is_for_texts_typed_into_other_apps_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let mut account = ask(&d, json!({ "do": "state" })).unwrap()["account"].clone();
    account["tone"] = json!("small");
    ask(&d, json!({ "do": "setAccount", "account": account })).unwrap();
    assert_eq!(given_to_type(&d, || {}).unwrap(), "good morning");
    begin_as(&d, Kind::Dictation);
    assert_eq!(ask(&d, json!({ "do": "stop" })).unwrap()["text"], "Good morning.", "the Record page");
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

// a microphone that gives so many seconds at once, a second of speech and then quiet, and says whether it is open.
// Each time it opens the speech is louder by as much again, which tells the recordings apart (`Slow`)
struct Gives(usize, Arc<std::sync::atomic::AtomicBool>, AtomicU64);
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
        pcm[..16_000].fill(0.1 * (self.2.fetch_add(1, Ordering::SeqCst) + 1) as f32);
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
    let rec = Recorder::with_engines(Arc::new(Gives(seconds, open.clone(), Default::default())), commonty_voice_run::Engines { ears, brain: None, vad: None, warm: None, anew: None });
    sitting(d).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
    open
}

fn begin_as(d: &Device, kind: Kind) -> u64 {
    let id = device_id(d).unwrap();
    begin_recording(d, &Api { files: &Own::new(d), now: now(), sure: None, device: &id, mac: false }, kind, None).unwrap()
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
        fn keys_held(&mut self) -> bool {
            false
        }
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
        chord.edge_at(&mut host::Hosted { sitting: &sitting(&d).unwrap(), id: &id, platform: &mut types, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, edge, at);
    }
    assert!(types.0.is_empty(), "{:?}", types.0);
    assert_eq!(recorder(&d).unwrap().recording().map(|r| r.0), Some(Kind::Meeting), "it goes on");
    let text = ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("ask Sam") && text.contains("Good morning."), "{text}");
}

// A save beside them does not open, whose ever it is: the dictations go all the same, and it is not said that this was all
#[test]
fn a_history_is_not_said_to_be_cleared_while_something_here_does_not_open() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    keep_everything(&d);
    let damaged = d.storage_dir().join("saves").join("ab".repeat(16));
    std::fs::write(&damaged, b"damaged").unwrap();
    assert_eq!(ask(&d, json!({ "do": "clearHistory" })), Err(commonty_voice::api::LEFT.to_string()));
    assert!(Own::new(&d).list(commonty_voice::api::HISTORY).names.is_empty(), "what can be named is gone");
    assert!(ask(&d, json!({ "do": "state" })).is_ok(), "the settings are another matter");
    std::fs::rename(&damaged, tmp.path().join("gone")).unwrap();
    ask(&d, json!({ "do": "clearHistory" })).unwrap();
}

// The text waits for the shortcut's keys: locked, locked and unlocked, or turned off by then, it is neither typed nor pasted
#[test]
fn nothing_is_typed_once_the_sitting_is_over_while_the_keys_are_waited_for() {
    use commonty_voice::dictator::{Dictator, Edge, TypeError};
    struct Waits<'a>(&'a Device, u32, bool, Vec<String>);
    impl host::Platform for Waits<'_> {
        fn active_app(&mut self) -> Option<String> {
            Some("Firefox".into())
        }
        fn keys_held(&mut self) -> bool {
            self.2 = true;
            match self.1 {
                1 | 2 => self.0.lock(commonty_app_core::lock::Why::Asked),
                3 => turn(self.0, false),
                _ => {}
            }
            if self.1 == 2 {
                self.0.unlock(Some(PIN)).unwrap();
            }
            self.1 = 0;
            false
        }
        fn type_text(&mut self, text: &str, _: commonty_voice::pipeline::Mode) -> Result<(), TypeError> {
            self.3.push(text.into());
            Err(TypeError::Unsuitable)
        }
        fn paste_text(&mut self, text: &str) -> Result<(), String> {
            self.3.push(text.into());
            Ok(())
        }
    }
    for (what, typed) in [(0, 2), (1, 0), (2, 0), (3, 0)] {
        let tmp = tempfile::tempdir().unwrap();
        let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
        let (id, s) = (device_id(&d).unwrap(), sitting(&d).unwrap());
        // as the shortcut begins one
        let run = begin_as(&d, Kind::Dictation);
        let (mut p, mut chord) = (Waits(&d, what, false, vec![]), Dictator::holding(run, Some("Firefox".into())));
        chord.edge_at(&mut host::Hosted { sitting: &s, id: &id, platform: &mut p, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Up, std::time::Duration::from_secs(3));
        assert!(p.2, "it waited");
        assert_eq!(p.3.len(), typed, "{what}: {:?}", p.3);
        if !s.now() && d.this_sitting().is_none() {
            d.unlock(Some(PIN)).unwrap();
        }
        assert_eq!(Own::new(&d).list(commonty_voice::api::HISTORY).names.len(), 1, "{what}: it is in history");
    }
}

#[test]
fn the_shortcuts_thread_of_a_sitting_that_is_over_leaves_the_next_ones_recording_alone() {
    use commonty_voice::dictator::{Dictator, Edge};
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let (id, before) = (device_id(&d).unwrap(), sitting(&d).unwrap());
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    hears(&d, 1, Arc::new(Hears(|| {})));
    let run = begin_as(&d, Kind::Meeting);
    // it comes to its end only now: it slept, or waited for a key
    #[cfg(target_os = "linux")]
    x11::run(&before);
    #[cfg(target_os = "macos")]
    mac::run(&before);
    #[cfg(windows)]
    windows::run(&before);
    // nor does a key let go that late end it, though both are the first of their sitting
    let mut chord = Dictator::holding(run, None);
    chord.edge_at(&mut host::Hosted { sitting: &before, id: &id, platform: &mut Nowhere, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Up, std::time::Duration::from_secs(2));
    assert_eq!(ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().map(|t| t.contains("Good morning.")), Some(true));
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
        seen.store(!Own::new(&d).list(LIVE).names.is_empty(), Ordering::SeqCst);
    })));
    *disk.lock().unwrap() = Some(d.clone());
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "ask Sam" })).unwrap();
    assert_eq!(meetings(&d)["left"], json!([]), "a meeting going on is not left over");
    // Record pressed again, in another window: refused, and it takes nothing
    let id = device_id(&d).unwrap();
    assert!(begin_recording(&d, &Api { files: &Own::new(&d), now: now(), sure: None, device: &id, mac: false }, Kind::Meeting, None).is_err());
    ask(&d, json!({ "do": "note", "text": "and Kim" })).unwrap();
    let text = ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(there.load(Ordering::SeqCst), "kept until the meeting is saved");
    assert!(text.contains("ask Sam") && text.contains("and Kim"), "{text}");
    let list = meetings(&d);
    assert_eq!((list["entries"].as_array().unwrap().len(), &list["left"]), (1, &json!([])));
    let own = Own::new(&d);
    assert!(own.list(LIVE).names.iter().all(|p| own.get(p) == Ok(None)), "and gone after it");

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
    let rec = Recorder::new(Arc::new(Gives(1, Default::default(), Default::default())));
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
fn a_recording_that_failed_outlives_the_next_ones_and_its_notes_come_with_it() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let fails = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let kept = |d: &Device| ask(d, json!({ "do": "status" })).unwrap()["kept"] == true;
    let meet = |d: &Device, note: &str| {
        fails.store(true, Ordering::SeqCst);
        begin_as(d, Kind::Meeting);
        ask(d, json!({ "do": "note", "text": note })).unwrap();
        assert!(ask(d, json!({ "do": "stop" })).is_err());
        fails.store(false, Ordering::SeqCst);
    };
    hears(&d, 1, Arc::new(Fails(fails.clone())));
    meet(&d, "ask Sam");
    meet(&d, "ask Kim");
    // a dictation, and a meeting that is saved: neither takes the notes of those that wait
    begin_as(&d, Kind::Dictation);
    assert_eq!(ask(&d, json!({ "do": "stop" })).unwrap()["text"], "Good morning.");
    begin_as(&d, Kind::Meeting);
    assert!(!ask(&d, json!({ "do": "stop" })).unwrap()["text"].as_str().unwrap().contains("ask "));
    assert_eq!(meetings(&d)["left"], json!([]));
    assert!(kept(&d));
    let text = ask(&d, json!({ "do": "retry" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(text.contains("ask Sam") && text.contains("Good morning."), "{text}");
    // the other is thrown away: what the person wrote is offered
    assert!(kept(&d));
    ask(&d, json!({ "do": "dropKept" })).unwrap();
    assert!(!kept(&d) && ask(&d, json!({ "do": "dropKept" })).is_err());
    assert_eq!(meetings(&d)["left"].as_array().unwrap().len(), 1);
    // and a lock leaves none
    meet(&d, "ask Lee");
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert!(!kept(&d));
}

// `Hears`, which fails while this says so
struct Fails(Arc<std::sync::atomic::AtomicBool>);
impl commonty_ai_runtime::backend::Backend for Fails {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        Hears(|| {}).describe()
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        if self.0.load(Ordering::SeqCst) {
            return Err(commonty_ai_runtime::backend::Error::Engine("no".into()));
        }
        Hears(|| {}).run(job, out)
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

// a speech model is on this device, as far as the shortcut asks before it records: the engine is the test's own
fn has_a_model(d: &Device) {
    std::fs::create_dir_all(models_dir(d)).unwrap();
    for w in models::files(Role::Small) {
        std::fs::File::create(models_dir(d).join(&w.file.sha256)).unwrap().set_len(w.file.size).unwrap();
    }
}

#[test]
fn what_is_said_into_a_password_field_is_typed_and_kept_nowhere() {
    use commonty_voice::dictator::{Dictator, Edge, TypeError};
    // whether the field is one, as each question finds it; whether typing works
    struct Field(Vec<bool>, bool, Vec<String>);
    impl host::Platform for Field {
        fn active_app(&mut self) -> Option<String> {
            Some("Firefox".into())
        }
        fn keys_held(&mut self) -> bool {
            false
        }
        fn type_text(&mut self, text: &str, _: commonty_voice::pipeline::Mode) -> Result<(), TypeError> {
            self.2.push(text.into());
            if self.1 { Ok(()) } else { Err(TypeError::Refused("no: what you said is in your history".into())) }
        }
        fn paste_text(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn secret(&mut self) -> Option<host::Asked> {
            let yes = self.0.remove(0);
            Some(Box::new(move || Some(yes)))
        }
    }
    let s = std::time::Duration::from_secs;
    // at the press, and before it is typed: one yes is enough
    for (press, end) in [(false, false), (true, false), (false, true), (true, true)] {
        for (types, hears_it) in [(true, true), (false, true), (true, false)] {
            let what = format!("{press} {end}, typed {types}, heard {hears_it}");
            let secret = press || end;
            let tmp = tempfile::tempdir().unwrap();
            let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
            hears(&d, 1, Arc::new(Fails(Arc::new(std::sync::atomic::AtomicBool::new(!hears_it)))));
            has_a_model(&d);
            let id = device_id(&d).unwrap();
            let sitting = sitting(&d).unwrap();
            let (mut field, mut chord) = (Field(vec![press, end], types, vec![]), Dictator::default());
            let mut at = |field: &mut Field, edge, at| {
                chord.edge_at(&mut host::Hosted { sitting: &sitting, id: &id, platform: field, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, edge, at)
            };
            at(&mut field, Edge::Down, s(1));
            at(&mut field, Edge::Up, s(3));
            assert_eq!(field.2, vec!["Good morning."; hears_it as usize], "{what}");
            let status = ask(&d, json!({ "do": "status" })).unwrap();
            assert_eq!(status["kept"], !hears_it && !secret, "{what}: for another try, which would put it into the history");
            assert_eq!(Own::new(&d).list(commonty_voice::api::HISTORY).names.len(), (hears_it && !secret) as usize, "{what}");
            let told = status["notice"].as_str().unwrap_or("");
            assert_eq!(told.contains("history"), hears_it && !types && !secret, "{what}: {told}");
            assert_eq!(told == host::SECRET, hears_it && !types && secret, "{what}: {told}");
        }
    }
}

#[test]
fn a_password_field_that_gets_the_keyboard_after_the_press_ends_the_recording_and_nothing_is_kept() {
    use commonty_voice::dictator::{Dictator, Edge};
    static THERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    struct Changes(usize);
    impl host::Platform for Changes {
        fn active_app(&mut self) -> Option<String> {
            Some("Firefox".into())
        }
        fn keys_held(&mut self) -> bool {
            false
        }
        fn type_text(&mut self, _: &str, _: commonty_voice::pipeline::Mode) -> Result<(), commonty_voice::dictator::TypeError> {
            self.0 += 1;
            Ok(())
        }
        fn paste_text(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn refuses(&mut self) -> Option<String> {
            THERE.load(Ordering::SeqCst).then(|| "no".into())
        }
        fn guard(&self) -> Option<fn() -> bool> {
            Some(|| THERE.load(Ordering::SeqCst))
        }
        fn secret(&mut self) -> Option<host::Asked> {
            Some(Box::new(|| Some(THERE.load(Ordering::SeqCst))))
        }
    }
    let s = std::time::Duration::from_secs;
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let open = hears(&d, 1, Arc::new(Hears(|| {})));
    has_a_model(&d);
    let (id, sitting) = (device_id(&d).unwrap(), sitting(&d).unwrap());
    let (mut there, mut chord) = (Changes(0), Dictator::default());
    let kept = || Own::new(&d).list(commonty_voice::api::HISTORY).names.len();
    let notice = || ask(&d, json!({ "do": "status" })).unwrap()["notice"].as_str().unwrap_or("").to_string();
    let mut at = |there: &mut Changes, edge, at| {
        chord.edge_at(&mut host::Hosted { sitting: &sitting, id: &id, platform: there, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, edge, at)
    };
    // tapped in an ordinary field, then clicked into the other one: the second tap may never be heard of
    at(&mut there, Edge::Down, s(1));
    at(&mut there, Edge::Up, s(1));
    assert!(open.load(Ordering::SeqCst), "it goes on");
    THERE.store(true, Ordering::SeqCst);
    until("the microphone is still open", || !open.load(Ordering::SeqCst));
    until("nothing is said of it", || notice() == host::GUARDED);
    THERE.store(false, Ordering::SeqCst);
    // back in an ordinary field: a press begins anew, and what was said before comes nowhere
    assert_eq!((kept(), there.0), (0, 0));
    assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["kept"], false);
    at(&mut there, Edge::Down, s(9));
    at(&mut there, Edge::Up, s(12));
    assert_eq!((kept(), there.0), (1, 1));
    // let go before it is looked at again
    at(&mut there, Edge::Down, s(20));
    THERE.store(true, Ordering::SeqCst);
    at(&mut there, Edge::Up, s(23));
    THERE.store(false, Ordering::SeqCst);
    assert_eq!(kept(), 1, "nor then");
}

#[test]
fn where_no_field_answers_a_text_is_kept_unless_the_app_refuses_it() {
    use commonty_voice::dictator::{Dictator, Edge, TypeError};
    // what became of the typing; how much was in the history as it was typed
    struct Silent<'a>(&'a Device, Result<(), TypeError>, usize);
    impl host::Platform for Silent<'_> {
        fn active_app(&mut self) -> Option<String> {
            Some("Firefox".into())
        }
        fn keys_held(&mut self) -> bool {
            false
        }
        fn type_text(&mut self, _: &str, _: commonty_voice::pipeline::Mode) -> Result<(), TypeError> {
            self.2 = Own::new(self.0).list(commonty_voice::api::HISTORY).names.len();
            std::mem::replace(&mut self.1, Ok(()))
        }
        fn paste_text(&mut self, _: &str) -> Result<(), String> {
            Ok(())
        }
        fn secret(&mut self) -> Option<host::Asked> {
            Some(Box::new(|| None))
        }
    }
    for (typing, kept) in [(Ok(()), 1), (Err(TypeError::Unsuitable), 1), (Err(TypeError::Refused("run as administrator".into())), 0)] {
        let what = format!("{typing:?}");
        let tmp = tempfile::tempdir().unwrap();
        let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
        let (id, s) = (device_id(&d).unwrap(), sitting(&d).unwrap());
        let run = begin_as(&d, Kind::Dictation);
        let (mut there, mut chord) = (Silent(&d, typing, 9), Dictator::holding(run, Some("Firefox".into())));
        chord.edge_at(&mut host::Hosted { sitting: &s, id: &id, platform: &mut there, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Up, std::time::Duration::from_secs(3));
        assert_eq!(there.2, 0, "{what}: not before it is known");
        assert_eq!(Own::new(&d).list(commonty_voice::api::HISTORY).names.len(), kept, "{what}");
        let told = ask(&d, json!({ "do": "status" })).unwrap()["notice"].as_str().unwrap_or("").to_string();
        assert_eq!(told, if kept == 0 { host::UNSURE } else { "" }, "{what}");
    }
}

#[test]
fn where_the_system_lets_nothing_be_typed_nothing_is_recorded() {
    use commonty_voice::dictator::{Dictator, Edge};
    struct Refuses;
    impl host::Platform for Refuses {
        fn active_app(&mut self) -> Option<String> {
            None
        }
        fn keys_held(&mut self) -> bool {
            false
        }
        fn type_text(&mut self, _: &str, _: commonty_voice::pipeline::Mode) -> Result<(), commonty_voice::dictator::TypeError> {
            panic!("nothing was heard")
        }
        fn paste_text(&mut self, _: &str) -> Result<(), String> {
            panic!("nothing was heard")
        }
        fn refuses(&mut self) -> Option<String> {
            Some("Nothing was recorded: a password field".into())
        }
    }
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    has_a_model(&d);
    let (id, s) = (device_id(&d).unwrap(), sitting(&d).unwrap());
    let mut chord = Dictator::default();
    chord.edge_at(&mut host::Hosted { sitting: &s, id: &id, platform: &mut Refuses, typist: None, spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Down, std::time::Duration::from_secs(1));
    assert!(recorder(&d).unwrap().recording().is_none() && chord.run().is_none());
    assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["notice"], "Nothing was recorded: a password field");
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

// a clean-up model that, while it is at it, does `meanwhile`
struct Tidies<F>(F);
impl<F: Fn() + Send + Sync> commonty_ai_runtime::backend::Backend for Tidies<F> {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "test".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::{Done, Event, Finish, Job};
        match job {
            Job::Transcribe { pcm, .. } if pcm.iter().any(|s| *s != 0.0) => {
                out(Event::Segment { start: 0.0, end: 1.0, text: "um so I think we should ship it on monday".into(), lang: Some("en".into()) });
            }
            Job::Transcribe { .. } => {}
            _ => {
                (self.0)();
                out(Event::Text { text: "So I think we should ship it on Monday.".into() });
            }
        }
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

#[test]
fn a_dictation_deleted_while_it_is_tidied_stays_deleted_and_so_when_history_is_turned_off() {
    for how in ["nothing", "delete", "off"] {
        let tmp = tempfile::tempdir().unwrap();
        register();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let (of, done) = (d.clone(), Arc::new(std::sync::atomic::AtomicBool::new(false)));
        let told = done.clone();
        let both: Arc<dyn commonty_ai_runtime::backend::Backend> = Arc::new(Tidies(move || {
            until("kept first", || ask(&of, json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().len() == 1);
            match how {
                "delete" => {
                    let id = ask(&of, json!({ "do": "history" })).unwrap()["records"][0]["id"].clone();
                    ask(&of, json!({ "do": "deleteHistory", "id": id })).unwrap();
                }
                "off" => {
                    let mut a = ask(&of, json!({ "do": "state" })).unwrap()["account"].clone();
                    a["history"] = json!("off");
                    ask(&of, json!({ "do": "setAccount", "account": a })).unwrap();
                }
                _ => {}
            }
            told.store(true, Ordering::SeqCst);
        }));
        let rec = Recorder::with_engines(Arc::new(Second), commonty_voice_run::Engines { ears: both.clone(), brain: Some(both), vad: None, warm: None, anew: None });
        sitting(&d).unwrap().memory(|l: &mut Live| l.recorder = Some(Arc::new(rec))).unwrap();
        begin_as(&d, Kind::Dictation);
        ask(&d, json!({ "do": "stop" })).unwrap();
        until("tidied", || done.load(Ordering::SeqCst));
        let texts = || ask(&d, json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().iter().map(|r| r["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        if how == "nothing" {
            until("the tidied text", || texts() == ["So I think we should ship it on Monday."]);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(700));
            assert!(texts().is_empty() && Own::new(&d).list(commonty_voice::api::HISTORY).names.is_empty(), "{how}: {:?}", texts());
        }
        d.lock(commonty_app_core::lock::Why::Asked);
    }
}

#[test]
fn what_is_due_goes_at_an_unlock_and_after_the_next_dictation() {
    register();
    let tmp = tempfile::tempdir().unwrap();
    drop(alone(tmp.path()));
    let d = commonty_app_device::testing::told_the_time(tmp.path(), Arc::new(std::sync::Mutex::new(Some(0))));
    d.unlock(Some(PIN)).unwrap();
    hears(&d, 1, Arc::new(Hears(|| {})));
    let old = |id: &str| {
        let r = Record { id: id.into(), text: "old".into(), raw: "old".into(), lang: None, mode: commonty_voice::pipeline::Mode::Raw, app: None, device: "x".into(), at: now() - 40 * 86_400 };
        Own::new(&d).put(&r.path(), &serde_json::to_vec(&r).unwrap()).unwrap();
    };
    let left = || Own::new(&d).list(commonty_voice::api::HISTORY).names.len();
    old("o1");
    begin_as(&d, Kind::Dictation);
    ask(&d, json!({ "do": "stop" })).unwrap();
    until("the new one alone", || left() == 1);
    old("o2");
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    hooks::after_unlock(&d);
    until("the new one alone again", || left() == 1);
    d.lock(commonty_app_core::lock::Why::Asked);
}

#[test]
fn a_new_dictation_is_never_dated_back_by_a_sleep_or_by_a_clock_that_is_wrong() {
    let (now, year, week) = (1_800_000_000, 365 * 86_400, 7 * 86_400);
    assert_eq!(dated(None, now), now, "nobody told: this clock's own");
    assert_eq!(dated(Some((now, false)), now - year), now);
    assert_eq!(dated(Some((now, false)), now + year), now);
    // told a week ago, and asleep since
    assert_eq!(dated(Some((now - week, true)), now), now);
    // the clock fell back since
    assert_eq!(dated(Some((now, true)), now - year), now);
}

// This device's clock a year behind, a year ahead, nobody to ask, and right: only by the last is a dictation old. The list
// shows all the others meanwhile, and nobody is told of anything
#[test]
fn a_wrong_clock_neither_deletes_nor_hides_a_dictation() {
    const YEAR: i64 = 365 * 86_400;
    for (ahead, left) in [(Some(YEAR), 3), (Some(-YEAR), 3), (None, 3), (Some(0), 2)] {
        let tmp = tempfile::tempdir().unwrap();
        drop(alone(tmp.path()));
        let d = commonty_app_device::testing::told_the_time(tmp.path(), Arc::new(std::sync::Mutex::new(ahead)));
        d.unlock(Some(PIN)).unwrap();
        let own = Own::new(&d);
        // by the right time: forty days old, a day old, and dated ahead by another device
        let right = now().checked_add_signed(ahead.unwrap_or(0)).unwrap();
        for (id, at) in [("old", right - 40 * 86_400), ("new", right - 86_400), ("ahead", right + 86_400)] {
            let r = Record { id: id.into(), text: id.into(), raw: id.into(), lang: None, mode: commonty_voice::pipeline::Mode::Raw, app: None, device: "x".into(), at };
            own.put(&r.path(), &serde_json::to_vec(&r).unwrap()).unwrap();
        }
        let shown = || ask(&d, json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().len();
        // the look at an unlock and once a day, the one after a dictation, and a time chosen anew
        expire(&sitting(&d).unwrap());
        let account = ask(&d, json!({ "do": "state" })).unwrap()["account"].clone();
        ask(&d, json!({ "do": "setAccount", "account": account })).unwrap();
        assert_eq!((own.list(commonty_voice::api::HISTORY).names.len(), shown()), (left, left), "{ahead:?}");
        assert_eq!(ask(&d, json!({ "do": "status" })).unwrap()["notice"], Value::Null, "{ahead:?}");
        // one made now is dated by the time that was told, whatever the clock says; by the clock where nobody told it
        hears(&d, 1, Arc::new(Hears(|| {})));
        begin_as(&d, Kind::Dictation);
        ask(&d, json!({ "do": "stop" })).unwrap();
        let made = ask(&d, json!({ "do": "history" })).unwrap()["records"].as_array().unwrap().iter().find(|r| r["text"] == "Good morning.").unwrap()["at"].as_u64().unwrap();
        assert!(made.abs_diff(now().checked_add_signed(ahead.unwrap_or(0)).unwrap()) < 60, "{ahead:?}");
        d.lock(commonty_app_core::lock::Why::Asked);
    }
}

#[test]
fn a_dictation_that_cannot_be_read_now_is_not_said_to_be_deleted() {
    use std::os::unix::fs::PermissionsExt;
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    keep_everything(&d);
    let id = device_id(&d).unwrap();
    let own = Own::new(&d);
    let api = Api { files: &own, now: now(), sure: None, device: &id, mac: false };
    // every save waiting here, as it is while the disk gives none of them
    let mut files = vec![];
    let mut folders = vec![tmp.path().to_path_buf()];
    while let Some(f) = folders.pop() {
        for e in std::fs::read_dir(f).unwrap().flatten() {
            if e.path().is_dir() { folders.push(e.path()) } else if e.path().parent().unwrap().ends_with("saves") { files.push(e.path()) }
        }
    }
    let allow = |mode| files.iter().for_each(|f| std::fs::set_permissions(f, std::fs::Permissions::from_mode(mode)).unwrap());
    assert!(!files.is_empty());
    allow(0o000);
    if std::fs::read(&files[0]).is_ok() {
        return allow(0o600); // root reads anything
    }
    for act in [json!({ "do": "deleteHistory", "id": "d1" }), json!({ "do": "clearHistory" }), json!({ "do": "remove", "id": "n1" }), json!({ "do": "setVocabulary", "vocabulary": { "words": [], "corrections": [] } })] {
        assert!(api.run(&act).is_err(), "{act}");
    }
    allow(0o600);
    assert_eq!(api.run(&json!({ "do": "state" })).unwrap()["counts"]["history"], 1);
    api.run(&json!({ "do": "deleteHistory", "id": "d1" })).unwrap();
    assert_eq!(api.run(&json!({ "do": "state" })).unwrap()["counts"]["history"], 0);
    d.lock(commonty_app_core::lock::Why::Asked);
}

// Answers once `free` says so, with the number of the recording: not in what order it was asked, as the words shown of one may be
// asked for before the end of the one before
struct Slow(Arc<std::sync::atomic::AtomicBool>);
impl commonty_ai_runtime::backend::Backend for Slow {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "slow".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::{Done, Event, Finish, Job};
        let Job::Transcribe { pcm, .. } = job else { panic!("not a recording") };
        let n = (pcm.iter().copied().fold(0.0, f32::max) * 10.0).round();
        let began = std::time::Instant::now();
        while !self.0.load(Ordering::SeqCst) && began.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("Number {n}."), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

// types into a list; the keys count as held while `held` says so
struct Lists(Arc<std::sync::Mutex<Vec<String>>>, Arc<std::sync::atomic::AtomicBool>);
impl host::Platform for Lists {
    fn active_app(&mut self) -> Option<String> {
        Some("Firefox".into())
    }
    fn keys_held(&mut self) -> bool {
        self.1.load(Ordering::SeqCst)
    }
    fn type_text(&mut self, text: &str, _: commonty_voice::pipeline::Mode) -> Result<(), commonty_voice::dictator::TypeError> {
        self.0.lock().unwrap().push(text.into());
        Ok(())
    }
    fn paste_text(&mut self, _: &str) -> Result<(), String> {
        Ok(())
    }
}

#[test]
fn what_is_said_while_the_last_text_is_still_worked_out_is_heard_from_its_first_word_and_typed_after_it() {
    use commonty_voice::dictator::{Dictator, Edge};
    let tmp = tempfile::tempdir().unwrap();
    let (free, typed, held) = (Arc::new(std::sync::atomic::AtomicBool::new(false)), Arc::new(std::sync::Mutex::new(vec![])), Arc::new(std::sync::atomic::AtomicBool::new(false)));
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let open = hears(&d, 1, Arc::new(Slow(free.clone())));
    let (id, s) = (device_id(&d).unwrap(), sitting(&d).unwrap());
    let (to, keys) = (typed.clone(), held.clone());
    let typist = host::Typist::new(&s, &id, move |sitting, work| work.type_all(sitting, &mut Lists(to, keys)));
    let mut platform = Lists(typed.clone(), held.clone());
    for n in 0..3 {
        // as the shortcut begins one
        held.store(true, Ordering::SeqCst);
        let began = std::time::Instant::now();
        let mut chord = Dictator::holding(begin_as(&d, Kind::Dictation), Some("Firefox".into()));
        assert!(open.load(Ordering::SeqCst), "the microphone is open at once: {n}");
        if n == 1 {
            // the first is worked out while the keys of the second are held, longer than a text waits for keys let go of
            free.store(true, Ordering::SeqCst);
            std::thread::sleep(commonty_voice::dictator::LET_GO + std::time::Duration::from_millis(500));
            assert!(typed.lock().unwrap().is_empty(), "nothing is typed while they are held");
            free.store(false, Ordering::SeqCst);
        }
        held.store(false, Ordering::SeqCst);
        chord.edge_at(&mut host::Hosted { sitting: &s, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Up, std::time::Duration::from_secs(2));
        assert!(began.elapsed().as_secs() < 10, "the shortcut waits for nothing");
        assert!(!open.load(Ordering::SeqCst), "and closed when they are let go");
    }
    free.store(true, Ordering::SeqCst);
    until("all three", || typed.lock().unwrap().len() == 3);
    let heard = |r: &Value| r["text"].as_str().unwrap().to_string();
    let history = ask(&d, json!({ "do": "history" })).unwrap();
    let kept: BTreeSet<String> = history["records"].as_array().unwrap().iter().map(heard).collect();
    let typed = typed.lock().unwrap().clone();
    assert_eq!(kept, typed.iter().cloned().collect(), "each is in the history");
    let mut order = typed.clone();
    order.sort();
    assert_eq!(typed, order, "in the order they were said");
}

// A watch that never came to run, as at a lock that comes at once, ends as one that did: its own recording is closed and nothing of
// it is kept. A later recording goes on
#[test]
fn a_watch_that_goes_closes_its_own_recording_and_no_other() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let open = hears(&d, 1, Arc::new(Hears(|| {})));
    let r = recorder(&d).unwrap();
    let watch = |run| Watched(Arc::downgrade(&r), run);
    let first = r.start(Kind::Dictation, None).unwrap();
    let old = watch(first);
    r.end_run(first).unwrap();
    let second = r.start(Kind::Dictation, None).unwrap();
    drop(old);
    assert!(r.goes_on(second) && open.load(Ordering::SeqCst));
    drop(watch(second));
    assert!(!r.goes_on(second) && !open.load(Ordering::SeqCst) && !r.has_kept());
    drop(watch(second));
    let third = r.start(Kind::Dictation, None).unwrap();
    assert!(r.goes_on(third));
}

#[test]
fn a_lock_closes_the_microphone_while_an_earlier_recording_is_still_worked_out() {
    use commonty_voice::dictator::{Dictator, Edge};
    let tmp = tempfile::tempdir().unwrap();
    let (free, typed) = (Arc::new(std::sync::atomic::AtomicBool::new(false)), Arc::new(std::sync::Mutex::new(vec![])));
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    let open = hears(&d, 1, Arc::new(Slow(free.clone())));
    let (id, s) = (device_id(&d).unwrap(), sitting(&d).unwrap());
    let to = typed.clone();
    let typist = host::Typist::new(&s, &id, move |sitting, work| work.type_all(sitting, &mut Lists(to, Default::default())));
    let mut platform = Lists(typed.clone(), Default::default());
    let mut chord = Dictator::holding(begin_as(&d, Kind::Dictation), Some("Firefox".into()));
    chord.edge_at(&mut host::Hosted { sitting: &s, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false }, Edge::Up, std::time::Duration::from_secs(2));
    begin_as(&d, Kind::Dictation);
    assert!(open.load(Ordering::SeqCst));
    d.lock(commonty_app_core::lock::Why::Asked);
    until("the microphone is closed", || !open.load(Ordering::SeqCst));
    assert!(!free.load(Ordering::SeqCst));
    free.store(true, Ordering::SeqCst);
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert!(typed.lock().unwrap().is_empty());
}

#[test]
fn a_dictation_begun_while_a_meeting_is_worked_out_takes_neither_its_notes_nor_its_place() {
    let tmp = tempfile::tempdir().unwrap();
    let free = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    hears(&d, 1, Arc::new(Slow(free.clone())));
    begin_as(&d, Kind::Meeting);
    ask(&d, json!({ "do": "note", "text": "ask Sam" })).unwrap();
    std::thread::scope(|t| {
        let stop = t.spawn(|| ask(&d, json!({ "do": "stop" })).unwrap());
        until("the meeting is over", || recorder(&d).unwrap().recording().is_none());
        begin_as(&d, Kind::Dictation);
        assert_eq!(meetings(&d)["left"], json!([]), "its notes are not left over");
        free.store(true, Ordering::SeqCst);
        let said = ask(&d, json!({ "do": "stop" })).unwrap();
        assert!(!said["text"].as_str().unwrap().contains("ask Sam"), "{said}");
        let m = stop.join().unwrap();
        assert!(m["text"].as_str().unwrap().contains("ask Sam"), "{m}");
    });
    let all = meetings(&d);
    assert_eq!((all["entries"].as_array().unwrap().len(), &all["left"]), (1, &json!([])));
}

#[test]
fn a_no_to_a_correction_holds_until_a_lock_and_teaches_nothing() {
    let tmp = tempfile::tempdir().unwrap();
    let d = hearing(tmp.path(), 1, Arc::new(Hears(|| {})));
    begin_as(&d, Kind::Dictation);
    ask(&d, json!({ "do": "stop" })).unwrap();
    let id = ask(&d, json!({ "do": "history" })).unwrap()["records"][0]["id"].clone();
    let right = |text: &str| ask(&d, json!({ "do": "correct", "id": id, "text": text })).unwrap()["ask"].clone();
    let asks = || {
        right("Call Jon now.");
        right("Call John now.").as_array().unwrap().len()
    };
    assert_eq!(asks(), 1);
    ask(&d, json!({ "do": "dontLearn", "heard": "Jon", "written": "John" })).unwrap();
    assert_eq!(asks(), 0);
    d.lock(commonty_app_core::lock::Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(asks(), 1);
    assert_eq!(ask(&d, json!({ "do": "state" })).unwrap()["vocabulary"], json!({ "words": [], "corrections": [] }));
}

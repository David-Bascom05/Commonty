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
    fn run(&self, _: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::{Done, Event, Finish};
        (self.0)();
        out(Event::Segment { start: 0.0, end: 1.0, text: "Good morning.".into(), lang: Some("en".into()) });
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
    rec.start(Kind::Dictation, None).unwrap();
    drop(rec);
    host::Hosted { device: d, id: &id, platform: &mut Nowhere }.finish(None)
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

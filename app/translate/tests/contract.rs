//! What the translator promises the app, with the real engine and scripted
//! words: nothing of a talk is written, a lock leaves no word and closes the
//! microphone, what is saved is the words, the microphone is only opened with
//! the files there, and the voice says each committed piece once, where it
//! may
#![cfg(unix)]
use commonty_app_translate::models::Manifest;
use commonty_app_translate::voice::{self, Out, Utterance, Voice};
use commonty_app_core::lock::Why;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, PIN};
use commonty_app_translate::{Host, Translate, MEMORY};
use commonty_translate::pack::{File, Part};
use commonty_translate::standin::Plan;
use commonty_translate::{Engine, Error};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Phone {
    memory: u64,
    patience: Option<Duration>,
    battery: AtomicU8,
    short: AtomicBool,
    metered: AtomicBool,
    refuse: AtomicBool,
    /// it is allowed, and does not open
    broken: AtomicBool,
    mic: AtomicBool,
    earbuds: AtomicBool,
    missing: Option<&'static str>,
    /// what the folder a person picks holds as `m`; none: they pick none
    folder: Option<Vec<u8>>,
    said: Mutex<Vec<Utterance>>,
    /// the first piece is said until this is false
    slow: AtomicBool,
    paced: Mutex<Vec<(u64, u32)>>,
    /// its work is this device's `behind`; none: threads
    device: Option<Device>,
    used: std::sync::atomic::AtomicU64,
    /// a lock comes before the first step of its work
    dropped: AtomicBool,
    /// its work waits here until the test does it
    late: AtomicBool,
    kept: Mutex<Vec<Box<dyn FnOnce() + Send>>>,
    /// the person is still being asked for the microphone
    asked: AtomicBool,
    /// opening the microphone takes until this is false
    opening: AtomicBool,
    /// the talk it was opened for last
    talk: std::sync::atomic::AtomicU64,
    /// closing the microphone takes the phone a moment
    slow_mic: AtomicBool,
    // the voice's answers go back to the translator
    to: OnceLock<std::sync::Weak<Translate>>,
}

struct Shared(Arc<Phone>);

impl Host for Shared {
    fn battery(&self) -> Option<u8> {
        Some(self.0.battery.load(Ordering::SeqCst)).filter(|left| *left > 0)
    }
    fn patience(&self) -> Duration {
        self.0.patience.unwrap_or(Duration::from_secs(300))
    }
    fn memory(&self) -> Option<u64> {
        Some(self.0.memory)
    }
    fn short(&self) -> bool {
        self.0.short.load(Ordering::SeqCst)
    }
    fn metered(&self) -> bool {
        self.0.metered.load(Ordering::SeqCst)
    }
    fn pick(&self, into: &Path, _: &[File]) -> Result<bool, String> {
        let Some(bytes) = &self.0.folder else { return Ok(false) };
        std::fs::write(into.join("m.picked"), bytes).map_err(|e| e.to_string())?;
        Ok(true)
    }
    fn mic_ask(&self) -> Result<(), String> {
        if self.0.refuse.load(Ordering::SeqCst) {
            return Err("Allow the microphone to translate.".into());
        }
        while self.0.asked.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        Ok(())
    }
    fn mic_settings(&self) {}
    fn mic_start(&self, _: bool, talk: u64) -> Result<(), String> {
        self.0.talk.store(talk, Ordering::SeqCst);
        while self.0.opening.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        if self.0.broken.load(Ordering::SeqCst) {
            return Err("no microphone".into());
        }
        self.0.mic.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn mic_stop(&self) {
        if self.0.slow_mic.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(300));
        }
        self.0.mic.store(false, Ordering::SeqCst);
    }
    fn voice(&self) -> &dyn Voice {
        &*self.0
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        if self.0.dropped.load(Ordering::SeqCst) {
            return true;
        }
        if self.0.late.load(Ordering::SeqCst) {
            self.0.kept.lock().unwrap().push(work);
            return true;
        }
        if let Some(device) = &self.0.device {
            return device.behind("translate", |_| work());
        }
        std::thread::spawn(work);
        true
    }
    fn used(&self) {
        self.0.used.fetch_add(1, Ordering::SeqCst);
    }
}

impl Voice for Phone {
    fn can(&self) -> bool {
        true
    }
    fn missing(&self, lang: &'static str) -> bool {
        self.missing == Some(lang)
    }
    fn earbuds(&self) -> bool {
        self.earbuds.load(Ordering::SeqCst)
    }
    fn say(&self, u: &Utterance) {
        self.said.lock().unwrap().push(u.clone());
        if self.slow.load(Ordering::SeqCst) {
            return;
        }
        let (to, id) = (self.to.get().cloned(), u.id);
        std::thread::spawn(move || {
            if let Some(t) = to.and_then(|t| t.upgrade()) {
                t.said(id);
            }
        });
    }
    fn pace(&self, id: u64, speed: u32) {
        self.paced.lock().unwrap().push((id, speed));
    }
    fn hush(&self) {}
    fn settings(&self) {}
}

fn manifest() -> Manifest {
    let file = File { name: "m".into(), size: 3, sha256: "0".repeat(64), part: Part::Translate, model: String::new() };
    Manifest { address: "https://files.invalid/".into(), files: vec![file] }
}

fn translator(dir: &Path, plan: Plan, phone: Phone) -> (Arc<Translate>, Arc<Phone>) {
    let phone = Arc::new(phone);
    let load = Box::new(move |_: &Path| Engine::stand_in(plan.clone()));
    let t = Arc::new(Translate::new(dir.into(), manifest(), load, Box::new(Shared(phone.clone()))));
    phone.to.set(Arc::downgrade(&t)).unwrap();
    (t, phone)
}

fn phone() -> Phone {
    Phone { memory: MEMORY, ..Phone::default() }
}

fn with_files(dir: &Path) {
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(dir.join("models/m"), b"abc").unwrap();
}

fn ask(t: &Arc<Translate>, action: Value) -> Value {
    t.handle(&action).unwrap()
}

fn state(t: &Arc<Translate>) -> Value {
    ask(t, json!({ "do": "state" }))
}

fn lines(t: &Arc<Translate>) -> Vec<Value> {
    state(t)["lines"].as_array().unwrap().clone()
}

// sound, at several times the pace of speech, until `done`
fn hear_until(t: &Arc<Translate>, what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        t.hear(&[0; 3840]);
        std::thread::sleep(Duration::from_millis(30));
    }
}

fn hear_lines(t: &Arc<Translate>, n: usize) {
    hear_until(t, "the lines", || lines(t).len() >= n && lines(t)[n - 1]["said"] != "");
}

// every file under `dir`, and its bytes
fn files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut out = Vec::new();
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        if e.path().is_dir() {
            out.extend(files(&e.path()));
        } else {
            out.push((e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()));
        }
    }
    out.sort();
    out
}

#[test]
fn a_talk_shows_both_sides_and_nothing_is_written() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let before = files(dir.path());
    ask(&t, json!({ "do": "start" }));
    assert!(p.mic.load(Ordering::SeqCst));
    hear_lines(&t, 2);
    let got = lines(&t);
    assert_eq!((&got[0]["side"], &got[1]["side"]), (&json!("theirs"), &json!("yours")));
    assert!(got[0]["said"].as_str().unwrap().starts_with("Hello"));
    // only what changed since is sent again
    ask(&t, json!({ "do": "stop" }));
    let s = state(&t);
    let again = ask(&t, json!({ "do": "state", "talk": s["talk"], "rev": s["rev"] }));
    assert_eq!(again["lines"], json!([]));
    assert!(!p.mic.load(Ordering::SeqCst));
    assert_eq!(files(dir.path()), before);
    let text = t.text().unwrap();
    assert!(text.starts_with("Them: 你好"), "{text}");
    assert!(text.contains("\nYou: Yes, go straight"), "{text}");
    // not asked to speak
    assert_eq!(*p.said.lock().unwrap(), []);
}

#[test]
fn listening_only_leaves_your_words_untranslated() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "set", "listenOnly": true }));
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 3);
    let yours = &lines(&t)[1];
    assert_eq!((&yours["side"], &yours["said"], &yours["draft"]), (&json!("yours"), &json!(""), &json!("")));
}

// the translator of the sitting now, as the app asks for it, and its phone
fn of_device(device: &Device, dir: &Path, plan: Plan) -> (Arc<Translate>, Arc<Phone>) {
    let mut made = None;
    let t = commonty_app_translate::of(&device.this_sitting().unwrap(), || {
        let (t, p) = translator(dir, plan, Phone { device: Some(device.clone()), ..phone() });
        made = Some(p);
        t
    });
    (t.unwrap(), made.expect("a new one in each sitting"))
}

#[test]
fn work_of_an_old_sitting_ending_late_leaves_the_new_talk_alone() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    with_files(dir.path());
    commonty_app_translate::register();
    let device = alone(home.path());
    device.unlock(Some(PIN)).unwrap();
    // a line in work when the lock comes: its thread ends a second later
    let (old, was) = of_device(&device, dir.path(), Plan { slow: Duration::from_millis(1000), ..Plan::default() });
    ask(&old, json!({ "do": "start" }));
    hear_until(&old, "a line", || !lines(&old).is_empty());
    device.lock(Why::Asked);
    assert!(!old.running() && !was.mic.load(Ordering::SeqCst));
    assert_eq!(old.text(), None);
    device.unlock(Some(PIN)).unwrap();
    let (t, p) = of_device(&device, dir.path(), Plan::default());
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    // one who still holds the old one gets no talk from it
    let _ = old.start();
    assert!(!old.running() && !was.mic.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_millis(1500));
    assert!(t.running() && t.text().is_some() && p.mic.load(Ordering::SeqCst));
    device.lock(Why::Asked);
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst));
    assert_eq!((t.text(), old.text()), (None, None));
}

// a phone locks itself long before 1.2 GB are there
#[test]
fn a_download_cut_off_by_a_lock_goes_on_when_the_translator_is_opened_again() {
    use std::io::{BufRead, BufReader, Write};
    let dir = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut list = manifest();
    list.address = format!("http://{}/", listener.local_addr().unwrap());
    // sha256 of "abc"
    list.files[0].sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
    std::thread::spawn(move || {
        // the first time two bytes and then nothing more; then the rest
        for (n, stream) in listener.incoming().flatten().enumerate() {
            let mut stream = stream;
            let mut ask = BufReader::new(stream.try_clone().unwrap()).lines();
            while ask.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
            if n == 0 {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\nab").unwrap();
                std::thread::spawn(move || {
                    std::thread::sleep(Duration::from_secs(2));
                    let _ = stream.write_all(b"x");
                });
            } else {
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nc").unwrap();
            }
        }
    });
    let new = || {
        let load = Box::new(|_: &Path| Engine::stand_in(Plan::default()));
        Arc::new(Translate::new(dir.path().into(), list.clone(), load, Box::new(Shared(Arc::new(phone())))))
    };
    let old = new();
    ask(&old, json!({ "do": "download" }));
    hear_until(&old, "two bytes", || state(&old)["models"]["here"] == 2);
    old.over();
    let t = new();
    assert_eq!(state(&t)["models"]["downloading"], true);
    let m = settled(&t);
    assert_eq!((&m["ready"], &m["problem"]), (&json!(true), &json!(null)));
    // the old one's late byte is written nowhere
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(std::fs::read(dir.path().join("models/m")).unwrap(), b"abc");
    assert_eq!(std::fs::read_dir(dir.path().join("models")).unwrap().count(), 1);
}

#[test]
fn a_lock_closes_the_microphone_and_leaves_no_word() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    t.over();
    assert!(!p.mic.load(Ordering::SeqCst) && !t.running());
    assert_eq!(t.text(), None);
    // sound and words still on their way are dropped
    t.hear(&[0; 3840]);
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(lines(&t), Vec::<Value>::new());
}

#[test]
fn an_engine_that_breaks_off_closes_the_microphone_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan { break_after: Some(2), ..Plan::default() }, phone());
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "the break", || !t.running());
    assert!(!p.mic.load(Ordering::SeqCst));
    assert_eq!(state(&t)["error"], "The translator stopped working. Start it again.");
    // and the next start loads it again
    ask(&t, json!({ "do": "start" }));
    assert!(t.running() && state(&t)["error"].is_null());
}

#[test]
fn a_load_that_refuses_is_said_and_opens_nothing() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan { refuse: Some(Error::Unsupported), ..Plan::default() }, phone());
    assert_eq!(t.handle(&json!({ "do": "start" })).unwrap_err(), "This device can't run the translator.");
    assert!(!p.mic.load(Ordering::SeqCst));
}

#[test]
fn a_phone_with_too_little_memory_is_told_before_the_download() {
    let dir = tempfile::tempdir().unwrap();
    let (t, p) = translator(dir.path(), Plan::default(), Phone { memory: MEMORY - 1, ..phone() });
    assert_eq!(state(&t)["models"]["enoughMemory"], false);
    assert!(t.handle(&json!({ "do": "download" })).unwrap_err().contains("memory"));
    with_files(dir.path());
    assert!(t.handle(&json!({ "do": "start" })).is_err());
    assert!(!p.mic.load(Ordering::SeqCst));
}

// the engine is kept between two talks: a microphone refused for the second
// must not leave it in a talk nobody can stop
#[test]
fn a_microphone_refused_once_is_no_talk_for_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    ask(&t, json!({ "do": "stop" }));
    p.refuse.store(true, Ordering::SeqCst);
    assert_eq!(t.handle(&json!({ "do": "start" })).unwrap_err(), "Allow the microphone to translate.");
    assert!(!t.running());
    assert_eq!(state(&t)["refused"], true);
    p.refuse.store(false, Ordering::SeqCst);
    p.broken.store(true, Ordering::SeqCst);
    assert_eq!(t.handle(&json!({ "do": "start" })).unwrap_err(), "no microphone");
    assert!(!t.running());
    p.broken.store(false, Ordering::SeqCst);
    ask(&t, json!({ "do": "start" }));
    assert_eq!(state(&t)["refused"], false);
    hear_lines(&t, 1);
}

// the person is asked at once, not after the seconds the models take
#[test]
fn a_refused_microphone_is_known_before_the_models_are_read() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let load = Box::new(|_: &Path| -> Result<Engine, commonty_translate::Error> { panic!("read") });
    let t = Arc::new(Translate::new(dir.path().into(), manifest(), load, Box::new(Shared(Arc::new(Phone { refuse: true.into(), ..phone() })))));
    assert!(t.start().unwrap_err().contains("microphone"));
}

#[test]
fn a_call_silences_the_voice_and_the_talk_goes_on_after_it() {
    let (_dir, t, p) = spoken(phone(), json!({ "do": "set", "ownSpeaker": true }));
    assert_eq!(state(&t)["held"], false);
    let of = p.talk.load(Ordering::SeqCst);
    t.held(of, true);
    std::thread::sleep(Duration::from_millis(100));
    let (before, had) = (p.said.lock().unwrap().len(), lines(&t).len());
    hear_lines(&t, had + 2);
    assert_eq!((&state(&t)["held"], &state(&t)["running"]), (&json!(true), &json!(true)));
    assert_eq!(p.said.lock().unwrap().len(), before);
    t.held(of, false);
    assert_eq!(state(&t)["held"], false);
    hear_until(&t, "a piece after the call", || p.said.lock().unwrap().len() > before);
}

#[test]
fn a_microphone_that_fails_ends_the_talk_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    t.mic_lost(p.talk.load(Ordering::SeqCst));
    hear_until(&t, "the reason", || state(&t)["error"] != json!(null));
    let s = state(&t);
    assert_eq!((&s["running"], &s["error"]), (&json!(false), &json!("The microphone stopped. Press Start to go on.")));
    assert!(!lines(&t).is_empty());
    assert_eq!(ask(&t, json!({ "do": "start" }))["error"], json!(null));
}

#[test]
fn no_files_or_no_microphone_means_no_start() {
    let dir = tempfile::tempdir().unwrap();
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    assert!(t.handle(&json!({ "do": "start" })).unwrap_err().contains("Download"));
    assert!(!p.mic.load(Ordering::SeqCst));
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), Phone { refuse: true.into(), ..phone() });
    assert!(t.handle(&json!({ "do": "start" })).unwrap_err().contains("microphone"));
    assert!(!t.running());
}

#[test]
fn the_languages_are_named_in_both_and_how_the_two_sit_is_kept() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    let s = state(&t);
    assert_eq!(s["choices"]["beside"], false);
    assert!(s["typed"]["tongues"].as_array().unwrap().contains(&json!(["es", "Español", "Spanish"])));
    ask(&t, json!({ "do": "set", "beside": true }));
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    assert_eq!(state(&t)["choices"]["beside"], true);
}

#[test]
fn deleting_the_files_leaves_the_choices_and_the_voice_is_off_at_first() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    let s = state(&t);
    assert_eq!((&s["choices"]["speak"], &s["choices"]["ownSpeaker"]), (&json!(false), &json!(false)));
    ask(&t, json!({ "do": "set", "yours": "zh", "textSize": 9 }));
    let s = ask(&t, json!({ "do": "delete" }));
    assert_eq!(s["models"]["ready"], false);
    assert_eq!((&s["choices"]["yours"], &s["choices"]["textSize"]), (&json!("zh"), &json!(3)));
}

#[test]
fn only_a_save_writes_the_words_and_only_text() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    let never = |_: &str, _: &[u8]| -> Result<(), String> { panic!("nothing to write") };
    assert!(t.save("2026-12-23 14.05.09", "", never).is_err());
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    assert!(t.save("../../etc", "", never).is_err());
    let mut written = Vec::new();
    t.save("2026-12-23 14.05.09", "", |name, bytes| {
        written.push((name.to_string(), String::from_utf8(bytes.to_vec()).unwrap()));
        Ok(())
    })
    .unwrap();
    assert_eq!(written.len(), 1);
    assert_eq!(written[0].0, "Translations/2026-12-23 14.05.09.txt");
    assert!(written[0].1.contains("你好"));
}

// what was said on `out`, run together
fn on(p: &Phone, out: Out) -> String {
    p.said.lock().unwrap().iter().filter(|u| u.out == out).map(|u| u.text.as_str()).collect()
}

// a talk with the voice on, until three lines are done
fn spoken(phone: Phone, set: Value) -> (tempfile::TempDir, Arc<Translate>, Arc<Phone>) {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone);
    ask(&t, json!({ "do": "set", "speak": true }));
    ask(&t, set);
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 3);
    (dir, t, p)
}

#[test]
fn their_words_go_to_the_earbuds_and_yours_to_the_speaker_each_once() {
    let earbuds = phone();
    earbuds.earbuds.store(true, Ordering::SeqCst);
    let (_dir, t, p) = spoken(earbuds, json!({ "do": "set" }));
    hear_until(&t, "both voices", || on(&p, Out::Speaker).contains("直走") && on(&p, Out::Earbuds).contains("About how long"));
    let mine = on(&p, Out::Earbuds);
    assert_eq!(mine.matches("Hello, is there").count(), 1, "{mine}");
    assert!(!mine.contains('有'), "{mine}");
    assert!(p.said.lock().unwrap().iter().all(|u| (u.out == Out::Earbuds) == (u.lang == "en")));
}

#[test]
fn the_voice_says_a_doubted_line_only_after_its_sign_was_seen() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan { wrong: true, ..Plan::default() }, phone());
    ask(&t, json!({ "do": "set", "speak": true }));
    ask(&t, json!({ "do": "start" }));
    let sign = || lines(&t).into_iter().find(|l| l["doubts"].as_array().unwrap().iter().any(|d| d["thing"] == "left")).map(|l| l["line"].clone());
    let mut seen = None;
    hear_until(&t, "the wrong word said", || {
        let said = on(&p, Out::Speaker).contains('右');
        if seen.is_none() && sign().is_some() {
            assert!(!said, "before its sign");
            seen = Some(Instant::now());
        }
        said
    });
    let waited = seen.expect("a sign").elapsed();
    assert!((300..2000).contains(&waited.as_millis()), "{waited:?}");
    ask(&t, json!({ "do": "stop" }));
    ask(&t, json!({ "do": "clear" }));
    // the phrase that is sure, pressed meanwhile: that is said, and not the line
    p.said.lock().unwrap().clear();
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "its sign", || sign().is_some());
    ask(&t, json!({ "do": "tell", "text": "Turn left.", "fixed": "请左转。", "of": sign().unwrap() }));
    hear_until(&t, "the phrase said", || on(&p, Out::Speaker).contains("请左转"));
    assert!(!on(&p, Out::Speaker).contains('右'), "{}", on(&p, Out::Speaker));
}

#[test]
fn without_earbuds_theirs_is_text_unless_the_speaker_is_allowed() {
    let (_dir, t, p) = spoken(phone(), json!({ "do": "set" }));
    hear_until(&t, "your voice", || on(&p, Out::Speaker).contains("直走"));
    assert!(p.said.lock().unwrap().iter().all(|u| u.lang == "zh"));
    let (_dir, t, p) = spoken(phone(), json!({ "do": "set", "ownSpeaker": true }));
    hear_until(&t, "both on the speaker", || on(&p, Out::Speaker).contains("Hello"));
}

#[test]
fn a_line_is_said_again_when_asked_also_after_the_talk() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let said = || std::mem::take(&mut *p.said.lock().unwrap()).into_iter().map(|u| (u.text, u.lang, u.out, u.speed)).collect::<Vec<_>>();
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 3);
    let of = |n: usize| (lines(&t)[n]["line"].clone(), lines(&t)[n]["said"].as_str().unwrap().to_string());
    let (theirs, yours) = (of(0), of(1));
    // the voice is off, and still says what is asked for
    assert_eq!(said(), []);
    ask(&t, json!({ "do": "again", "line": theirs.0 }));
    assert_eq!(said(), [(theirs.1.clone(), "en", Out::Speaker, 100)]);
    p.earbuds.store(true, Ordering::SeqCst);
    std::thread::sleep(Duration::from_millis(100));
    ask(&t, json!({ "do": "stop" }));
    ask(&t, json!({ "do": "again", "line": theirs.0 }));
    ask(&t, json!({ "do": "again", "line": yours.0 }));
    assert_eq!(said(), [(theirs.1, "en", Out::Earbuds, 100), (yours.1, "zh", Out::Speaker, 100)]);
    // not into a call, and nothing once the words are gone
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    t.held(p.talk.load(Ordering::SeqCst), true);
    assert!(t.handle(&json!({ "do": "again", "line": of(0).0 })).is_err());
    t.over();
    assert!(t.handle(&json!({ "do": "again", "line": 0 })).is_err());
    assert_eq!(said(), []);
}

#[test]
fn a_line_is_not_said_again_with_no_voice_or_aloud_when_only_listening() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), Phone { missing: Some("zh"), ..phone() });
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 2);
    let of = |n: usize| lines(&t)[n]["line"].clone();
    assert_eq!(t.handle(&json!({ "do": "again", "line": of(1) })).unwrap_err(), "No offline voice for 中文.");
    ask(&t, json!({ "do": "set", "listenOnly": true }));
    assert_eq!(t.handle(&json!({ "do": "again", "line": of(0) })).unwrap_err(), "Put earbuds in to hear it.");
    assert_eq!(*p.said.lock().unwrap(), []);
    p.earbuds.store(true, Ordering::SeqCst);
    ask(&t, json!({ "do": "again", "line": of(0) }));
    assert_eq!(p.said.lock().unwrap()[0].out, Out::Earbuds);
}

#[test]
fn listening_only_never_speaks_on_the_speaker() {
    let (_dir, t, p) = spoken(phone(), json!({ "do": "set", "listenOnly": true, "ownSpeaker": true }));
    t.stop();
    assert_eq!(*p.said.lock().unwrap(), []);
}

#[test]
fn a_faster_voice_is_kept_and_changes_what_is_being_said() {
    let slow = phone();
    slow.slow.store(true, Ordering::SeqCst);
    let (dir, t, p) = spoken(slow, json!({ "do": "set", "ownSpeaker": true }));
    assert_eq!(state(&t)["choices"]["faster"], false);
    hear_until(&t, "a piece", || !p.said.lock().unwrap().is_empty());
    let u = p.said.lock().unwrap()[0].clone();
    assert!(u.speed <= voice::NORMAL);
    ask(&t, json!({ "do": "set", "faster": true }));
    let paced = p.paced.lock().unwrap().clone();
    assert!(matches!(paced[..], [(id, speed)] if id == u.id && speed >= u.speed), "{paced:?}");
    // another choice leaves the voice alone
    ask(&t, json!({ "do": "set", "textSize": 2 }));
    assert_eq!(p.paced.lock().unwrap().len(), 1);
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    assert_eq!(state(&t)["choices"]["faster"], true);
}

#[test]
fn a_language_with_no_voice_on_the_phone_is_named_and_not_spoken() {
    let (_dir, t, p) = spoken(Phone { missing: Some("zh"), ..phone() }, json!({ "do": "set", "ownSpeaker": true }));
    assert_eq!(state(&t)["voice"]["missing"], json!(["zh"]));
    assert!(p.said.lock().unwrap().iter().all(|u| u.lang == "en"));
}

// the models' state once nothing is being fetched or added
fn settled(t: &Arc<Translate>) -> Value {
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let m = state(t)["models"].clone();
        if m["downloading"] == false {
            return m;
        }
        assert!(Instant::now() < end, "never over");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn not_downloaded_half_downloaded_and_offline_are_each_said() {
    let dir = tempfile::tempdir().unwrap();
    // a port on this machine with nothing behind it
    let mut gone = manifest();
    gone.address = "http://127.0.0.1:1/".into();
    let load = Box::new(|_: &Path| Engine::stand_in(Plan::default()));
    let t = Arc::new(Translate::new(dir.path().into(), gone, load, Box::new(Shared(Arc::new(phone())))));
    let m = state(&t)["models"].clone();
    assert_eq!((&m["here"], &m["ready"], &m["problem"]), (&json!(0), &json!(false), &json!(null)));
    std::fs::create_dir_all(dir.path().join("models")).unwrap();
    std::fs::write(dir.path().join("models/m.part"), b"ab").unwrap();
    assert_eq!(state(&t)["models"]["here"], 2);
    assert!(t.start().unwrap_err().contains("Download"));
    ask(&t, json!({ "do": "download" }));
    hear_until(&t, "no connection", || state(&t)["models"]["problem"] == "No connection. It goes on by itself.");
    // it waits, until Cancel
    assert_eq!(state(&t)["models"]["downloading"], true);
    ask(&t, json!({ "do": "cancel" }));
    let m = settled(&t);
    assert_eq!((&m["here"], &m["problem"]), (&json!(2), &json!(null)));
}

// the Wi-Fi gone in the middle, then only mobile data, then Wi-Fi again
#[test]
fn a_download_goes_on_by_itself_when_the_network_is_back() {
    use std::io::{BufRead, BufReader, Write};
    let dir = tempfile::tempdir().unwrap();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let mut list = manifest();
    list.address = format!("http://{}/", listener.local_addr().unwrap());
    // sha256 of "abc"
    list.files[0].sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
    let p = Arc::new(phone());
    let net = p.clone();
    std::thread::spawn(move || {
        for (n, mut stream) in listener.incoming().flatten().enumerate() {
            let mut ask = BufReader::new(stream.try_clone().unwrap()).lines();
            while ask.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
            if n == 0 {
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: 3\r\nConnection: close\r\n\r\nab").unwrap();
                net.metered.store(true, Ordering::SeqCst);
            } else {
                write!(stream, "HTTP/1.1 206 Partial Content\r\nContent-Length: 1\r\nConnection: close\r\n\r\nc").unwrap();
            }
        }
    });
    let load = Box::new(|_: &Path| Engine::stand_in(Plan::default()));
    let t = Arc::new(Translate::new(dir.path().into(), list, load, Box::new(Shared(p.clone()))));
    ask(&t, json!({ "do": "download" }));
    hear_until(&t, "Wi-Fi is waited for", || state(&t)["models"]["problem"] == "Waiting for Wi-Fi.");
    assert_eq!((&state(&t)["models"]["downloading"], &state(&t)["models"]["here"]), (&json!(true), &json!(2)));
    p.metered.store(false, Ordering::SeqCst);
    let m = settled(&t);
    assert_eq!((&m["ready"], &m["problem"]), (&json!(true), &json!(null)));
}

#[test]
fn files_picked_from_a_folder_are_checked_before_they_count() {
    let dir = tempfile::tempdir().unwrap();
    let mut list = manifest();
    list.address = String::new();
    // sha256 of "abc"
    list.files[0].sha256 = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into();
    for (holds, ready, problem) in [(None, false, json!(null)), (Some(b"abd".to_vec()), false, json!("Not the right file: m.")), (Some(b"abc".to_vec()), true, json!(null))] {
        let load = Box::new(|_: &Path| Engine::stand_in(Plan::default()));
        let t = Arc::new(Translate::new(dir.path().into(), list.clone(), load, Box::new(Shared(Arc::new(Phone { folder: holds, ..phone() })))));
        ask(&t, json!({ "do": "add" }));
        let m = settled(&t);
        assert_eq!((&m["ready"], &m["problem"]), (&json!(ready), &problem));
    }
}

#[test]
fn stop_answers_at_once_and_drops_what_was_not_yet_translated() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan { slow: Duration::from_secs(1), ..Plan::default() }, phone());
    t.start().unwrap();
    for _ in 0..80 {
        t.hear(&[0; 3840]);
    }
    hear_until(&t, "a line", || !lines(&t).is_empty());
    let from = Instant::now();
    t.stop();
    assert!(from.elapsed() < Duration::from_millis(200), "{:?}", from.elapsed());
    assert!(!p.mic.load(Ordering::SeqCst) && !t.running());
    std::thread::sleep(Duration::from_millis(100));
    let kept = lines(&t);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(lines(&t), kept, "nothing more comes");
    t.start().unwrap();
    hear_lines(&t, kept.len() + 1);
    assert_eq!(lines(&t)[..kept.len()], kept[..], "nor later, into what stands");
}

// the engine's own list and its own load: with no native libraries here it
// refuses, as a phone it cannot run on would
#[test]
fn a_start_while_a_stop_is_still_closing_the_microphone_is_a_whole_talk() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    p.slow_mic.store(true, Ordering::SeqCst);
    t.start().unwrap();
    hear_lines(&t, 1);
    let stopping = std::thread::spawn({
        let t = t.clone();
        move || t.stop()
    });
    // Start is offered again from here on
    while t.running() {
        std::thread::yield_now();
    }
    t.start().unwrap();
    stopping.join().unwrap();
    assert!(t.running() && p.mic.load(Ordering::SeqCst), "the old stop closed the new talk's microphone");
    // what was said stays above, and no late word of it comes any more
    let old = lines(&t);
    hear_lines(&t, old.len() + 1);
    assert_eq!(lines(&t)[..old.len()], old[..], "the old talk's late words came into the new one");
    t.stop();
    assert!(!p.mic.load(Ordering::SeqCst));
}

#[test]
fn a_lock_waits_for_no_start_and_closes_the_microphone_it_comes_back_with() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    p.asked.store(true, Ordering::SeqCst);
    let starting = std::thread::spawn({
        let t = t.clone();
        move || t.start()
    });
    std::thread::sleep(Duration::from_millis(300));
    let from = Instant::now();
    t.over();
    assert!(from.elapsed() < Duration::from_millis(200), "{:?}", from.elapsed());
    p.asked.store(false, Ordering::SeqCst);
    let _ = starting.join().unwrap();
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst));
}

#[test]
fn a_microphone_the_phone_closed_ends_its_own_talk_and_no_later_one() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let kept = || std::mem::take(&mut *p.kept.lock().unwrap()).into_iter().for_each(|work| work());
    t.start().unwrap();
    // told, and stopped and started again before that is worked on
    p.late.store(true, Ordering::SeqCst);
    t.closed();
    p.late.store(false, Ordering::SeqCst);
    t.stop();
    t.start().unwrap();
    kept();
    assert!(t.running() && p.mic.load(Ordering::SeqCst), "an old end closed the new talk's microphone");
    // its own
    p.late.store(true, Ordering::SeqCst);
    t.closed();
    p.late.store(false, Ordering::SeqCst);
    kept();
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst));
    // while the talk is still being started: it does not come to run
    p.asked.store(true, Ordering::SeqCst);
    let starting = std::thread::spawn({
        let t = t.clone();
        move || t.start()
    });
    std::thread::sleep(Duration::from_millis(300));
    p.late.store(true, Ordering::SeqCst);
    t.closed();
    p.late.store(false, Ordering::SeqCst);
    kept();
    p.asked.store(false, Ordering::SeqCst);
    starting.join().unwrap().unwrap();
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst), "it runs with no microphone");
}

// the microphone of the talk before fails late: while the new start still asks
// for its own, and once the new talk is on
#[test]
fn a_microphone_that_fails_late_leaves_a_new_start_alone() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    t.start().unwrap();
    let old = p.talk.load(Ordering::SeqCst);
    t.stop();
    // after the person's own Stop there is nothing to say
    t.mic_lost(old);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(state(&t)["error"], json!(null));
    p.asked.store(true, Ordering::SeqCst);
    let starting = std::thread::spawn({
        let t = t.clone();
        move || t.start()
    });
    std::thread::sleep(Duration::from_millis(100));
    t.mic_lost(old);
    t.held(old, true);
    std::thread::sleep(Duration::from_millis(100));
    p.asked.store(false, Ordering::SeqCst);
    starting.join().unwrap().unwrap();
    assert!(t.running() && p.mic.load(Ordering::SeqCst), "the old microphone ended the new start");
    t.mic_lost(old);
    t.held(old, true);
    hear_lines(&t, 1);
    let s = state(&t);
    assert_eq!((&s["running"], &s["held"], &s["error"]), (&json!(true), &json!(false), &json!(null)));
}

// the new start's own microphone fails before the talk is on
#[test]
fn a_microphone_that_fails_as_it_opens_ends_that_start_and_says_so() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    p.opening.store(true, Ordering::SeqCst);
    let starting = std::thread::spawn({
        let t = t.clone();
        move || t.start()
    });
    std::thread::sleep(Duration::from_millis(300));
    t.mic_lost(p.talk.load(Ordering::SeqCst));
    std::thread::sleep(Duration::from_millis(100));
    p.opening.store(false, Ordering::SeqCst);
    starting.join().unwrap().unwrap();
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst), "it runs with no microphone");
    assert_eq!(state(&t)["error"], "The microphone stopped. Press Start to go on.");
    assert_eq!(ask(&t, json!({ "do": "start" }))["error"], json!(null));
    assert!(t.running());
}

// a call that was on before Start
#[test]
fn a_call_already_on_when_the_microphone_opens_is_said() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    p.opening.store(true, Ordering::SeqCst);
    let starting = std::thread::spawn({
        let t = t.clone();
        move || t.start()
    });
    std::thread::sleep(Duration::from_millis(300));
    t.held(p.talk.load(Ordering::SeqCst), true);
    p.opening.store(false, Ordering::SeqCst);
    starting.join().unwrap().unwrap();
    assert_eq!(state(&t)["held"], true);
}

#[test]
fn the_real_engine_refusing_to_load_is_said_in_plain_words() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("models")).unwrap();
    let mut list = commonty_app_translate::models::shipped();
    for f in &list.files {
        std::fs::File::create(dir.path().join("models").join(&f.name)).unwrap().set_len(f.size).unwrap();
    }
    list.address = String::new();
    let p = Arc::new(phone());
    let t = Arc::new(Translate::new(dir.path().into(), list, Box::new(Engine::load), Box::new(Shared(p.clone()))));
    assert_eq!(state(&t)["models"]["ready"], true);
    let said = t.start().unwrap_err();
    assert!(said == "This device can't run the translator." || said.starts_with("Not enough free memory"), "{said}");
    assert!(!t.running() && !p.mic.load(Ordering::SeqCst));
}

#[test]
fn a_running_talk_counts_as_use_and_nothing_else_of_it_does() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let used = || p.used.load(Ordering::SeqCst);
    t.hear(&[0; 3840]);
    state(&t);
    assert_eq!(used(), 0, "no talk runs");
    t.start().unwrap();
    state(&t);
    assert_eq!(used(), 0, "the screen asking is not use");
    for _ in 0..50 {
        t.hear(&[0; 3840]);
    }
    assert_eq!(used(), 1, "once, not at every piece of sound");
    t.stop();
    t.hear(&[0; 3840]);
    assert_eq!(used(), 1);
}

// whoever is given a model file is told whose it is (Apache-2.0, 4)
#[test]
fn the_apps_licence_page_names_every_model_and_keeps_its_notice() {
    let page = include_str!("../../web/licences/translator.txt");
    for m in &commonty_translate::pack::pack().models {
        for words in [&m.name, &m.source, &m.licence, &m.changed] {
            assert!(page.contains(words.as_str()), "{words}");
        }
        for line in m.notice.lines() {
            assert!(page.contains(line), "{line}");
        }
    }
}

// the typed text's translation, once nobody works on it any more
fn written(t: &Arc<Translate>, text: &str) -> Value {
    ask(t, json!({ "do": "write", "text": text }));
    let end = Instant::now() + Duration::from_secs(20);
    loop {
        let typed = state(t)["typed"].clone();
        if typed["working"] == false {
            return typed;
        }
        assert!(Instant::now() < end, "never translated");
        std::thread::sleep(Duration::from_millis(10));
    }
}

const TYPED: &str = "你好，请问附近有没有地铁站？\n\n太好了，谢谢你！";

#[test]
fn typed_text_is_translated_line_by_line_with_no_microphone_and_written_nowhere() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let before = files(dir.path());
    let typed = written(&t, TYPED);
    assert_eq!(typed["said"], "Hello, is there a subway station nearby?\n\nGreat, thank you!");
    assert_eq!((&typed["lang"], &typed["draft"], &typed["error"]), (&json!("en"), &json!(""), &Value::Null));
    assert_eq!(written(&t, "Ten minutes, you have enough time.")["said"], "十分钟，你的时间够。");
    assert!(!p.mic.load(Ordering::SeqCst) && p.said.lock().unwrap().is_empty());
    // the screen left and come back to: still there, until it is closed
    ask(&t, json!({ "do": "leave" }));
    assert_eq!(state(&t)["typed"]["said"], "十分钟，你的时间够。");
    let closed = ask(&t, json!({ "do": "clear" }))["typed"].clone();
    assert_eq!((&closed["text"], &closed["said"]), (&json!(""), &json!("")));
    assert_eq!(files(dir.path()), before);
    assert!(t.handle(&json!({ "do": "write", "text": "x".repeat(5001) })).is_err());
}

#[test]
fn a_lock_wipes_typed_text_in_work_and_none_is_taken_after_it() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    with_files(dir.path());
    commonty_app_translate::register();
    let device = alone(home.path());
    device.unlock(Some(PIN)).unwrap();
    let (t, _) = of_device(&device, dir.path(), Plan { slow: Duration::from_millis(500), ..Plan::default() });
    ask(&t, json!({ "do": "write", "text": TYPED }));
    assert_eq!(state(&t)["typed"]["working"], true);
    device.lock(Why::Asked);
    assert!(t.handle(&json!({ "do": "write", "text": TYPED })).is_err());
    std::thread::sleep(Duration::from_millis(800));
    let typed = state(&t)["typed"].clone();
    assert_eq!((&typed["text"], &typed["said"], &typed["draft"], &typed["working"]), (&json!(""), &json!(""), &json!(""), &json!(false)));
}

#[test]
fn text_whose_worker_a_lock_dropped_is_wiped_and_in_nobodys_work() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    p.dropped.store(true, Ordering::SeqCst);
    let typed = ask(&t, json!({ "do": "write", "text": TYPED }))["typed"].clone();
    assert_eq!((&typed["text"], &typed["working"]), (&json!(""), &json!(false)));
    p.dropped.store(false, Ordering::SeqCst);
    assert_eq!(written(&t, TYPED)["said"], "Hello, is there a subway station nearby?\n\nGreat, thank you!");
}

#[test]
fn a_lock_and_close_stop_the_piece_in_work() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    with_files(dir.path());
    commonty_app_translate::register();
    let device = alone(home.path());
    device.unlock(Some(PIN)).unwrap();
    // a piece takes far longer than anyone here waits
    let (t, _) = of_device(&device, dir.path(), Plan { slow: Duration::from_secs(600), ..Plan::default() });
    let stopped = || (0..3000).any(|_| state(&t)["typed"]["working"] == false || { std::thread::sleep(Duration::from_millis(10)); false });
    for lock in [false, true] {
        ask(&t, json!({ "do": "write", "text": TYPED }));
        std::thread::sleep(Duration::from_millis(100));
        assert_eq!(state(&t)["typed"]["working"], true);
        if lock {
            device.lock(Why::Asked);
        } else {
            ask(&t, json!({ "do": "clear" }));
        }
        assert!(stopped(), "still translating, lock: {lock}");
    }
}

#[test]
fn typed_text_the_translator_breaks_at_says_why_and_a_talk_refuses_it() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan { break_after: Some(1), ..Plan::default() }, phone());
    let typed = written(&t, TYPED);
    assert_eq!(typed["error"], "The translator stopped working. Start it again.");
    // the next text reads the models again
    assert_eq!(written(&t, "太好了，谢谢你！")["said"], "Great, thank you!");
    ask(&t, json!({ "do": "start" }));
    assert!(t.handle(&json!({ "do": "write", "text": TYPED })).is_err());
    assert!(t.running() && p.mic.load(Ordering::SeqCst));
}

// how often the models were read, and a read that waits until it is let go on
struct Reads {
    begun: Arc<AtomicUsize>,
    go: std::sync::mpsc::Sender<()>,
}

fn reading(dir: &Path) -> (Arc<Translate>, Arc<Phone>, Reads) {
    let (go, wait) = std::sync::mpsc::channel::<()>();
    let (begun, wait) = (Arc::new(AtomicUsize::new(0)), Mutex::new(wait));
    let count = begun.clone();
    let load = Box::new(move |_: &Path| {
        count.fetch_add(1, Ordering::SeqCst);
        wait.lock().unwrap().recv().unwrap();
        Engine::stand_in(Plan::default())
    });
    let phone = Arc::new(phone());
    let t = Arc::new(Translate::new(dir.into(), manifest(), load, Box::new(Shared(phone.clone()))));
    phone.to.set(Arc::downgrade(&t)).unwrap();
    (t, phone, Reads { begun, go })
}

fn soon(what: &str, done: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_models_are_read_once_when_the_screen_opens_and_start_waits_for_that_read() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _, r) = reading(dir.path());
    // it answers at once, and asked twice it reads once
    ask(&t, json!({ "do": "warm" }));
    ask(&t, json!({ "do": "warm" }));
    soon("read", || r.begun.load(Ordering::SeqCst) == 1);
    let starter = { let t = t.clone(); std::thread::spawn(move || ask(&t, json!({ "do": "start" }))["running"].clone()) };
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(state(&t)["running"], false);
    r.go.send(()).unwrap();
    assert_eq!(starter.join().unwrap(), true);
    ask(&t, json!({ "do": "stop" }));
    // a second talk, a finished one closed: still the same read
    ask(&t, json!({ "do": "clear" }));
    assert_eq!(ask(&t, json!({ "do": "start" }))["running"], true);
    ask(&t, json!({ "do": "stop" }));
    assert_eq!(r.begun.load(Ordering::SeqCst), 1);
    // the screen left: their memory is given back, so the next one reads again
    ask(&t, json!({ "do": "leave" }));
    r.go.send(()).unwrap();
    ask(&t, json!({ "do": "start" }));
    assert_eq!(r.begun.load(Ordering::SeqCst), 2);
    ask(&t, json!({ "do": "stop" }));
}

#[test]
fn a_screen_left_or_files_deleted_while_the_models_are_read_keep_none() {
    for how in ["leave", "delete"] {
        let dir = tempfile::tempdir().unwrap();
        with_files(dir.path());
        let (t, _, r) = reading(dir.path());
        ask(&t, json!({ "do": "warm" }));
        soon("read", || r.begun.load(Ordering::SeqCst) == 1);
        ask(&t, json!({ "do": how }));
        r.go.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(100));
        with_files(dir.path());
        // had they been kept, this would read nothing
        ask(&t, json!({ "do": "warm" }));
        soon("read again", || r.begun.load(Ordering::SeqCst) == 2);
        r.go.send(()).unwrap();
    }
}

#[test]
fn a_phrase_is_said_with_no_model_there_and_only_with_a_voice_that_is() {
    let dir = tempfile::tempdir().unwrap();
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    assert_eq!(state(&t)["models"]["ready"], false);
    ask(&t, json!({ "do": "phrase", "text": "谢谢。", "lang": "zh" }));
    let said = p.said.lock().unwrap().clone();
    assert_eq!(said.len(), 1);
    assert_eq!((said[0].text.as_str(), said[0].lang, said[0].speed), ("谢谢。", "zh", 100));
    // and in a language nobody listens for
    let id = said[0].id;
    t.said(id);
    ask(&t, json!({ "do": "phrase", "text": "Gracias.", "lang": "es" }));
    assert_eq!(p.said.lock().unwrap().last().map(|u| (u.text.clone(), u.lang)), Some(("Gracias.".into(), "es")));
    assert!(t.handle(&json!({ "do": "phrase", "text": "x".repeat(201), "lang": "en" })).is_err());
    assert!(t.handle(&json!({ "do": "phrase", "text": "x", "lang": "xx" })).is_err());
    let none = tempfile::tempdir().unwrap();
    let (t, p) = translator(none.path(), Plan::default(), Phone { missing: Some("zh"), ..phone() });
    assert_eq!(t.handle(&json!({ "do": "phrase", "text": "谢谢。", "lang": "zh" })).unwrap_err(), "No offline voice for 中文.");
    assert!(p.said.lock().unwrap().is_empty());
}

#[test]
fn a_phone_short_of_memory_gets_it_back_but_not_during_a_talk() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p, r) = reading(dir.path());
    let reads = || r.begun.load(Ordering::SeqCst);
    // short already: nothing is read ahead
    p.short.store(true, Ordering::SeqCst);
    ask(&t, json!({ "do": "warm" }));
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(reads(), 0);
    // a talk goes on for longer than it is looked at
    r.go.send(()).unwrap();
    ask(&t, json!({ "do": "start" }));
    std::thread::sleep(Duration::from_millis(2500));
    assert_eq!(state(&t)["running"], true);
    ask(&t, json!({ "do": "stop" }));
    assert_eq!(reads(), 1);
    // over, they lie idle: given back, so the next talk reads them again
    std::thread::sleep(Duration::from_millis(2500));
    r.go.send(()).unwrap();
    ask(&t, json!({ "do": "start" }));
    assert_eq!(reads(), 2);
    ask(&t, json!({ "do": "stop" }));
}

#[test]
fn every_language_of_typed_text_has_the_phrases_and_is_known_to_the_phones_voice() {
    let phrases = include_str!("../../web/screens/translate/phrases.js");
    let voice = include_str!("../../android/app/src/main/java/org/commonty/app/TranslateVoice.kt");
    let known = voice.lines().find(|l| l.contains("val LANGUAGES = ")).unwrap();
    for t in commonty_translate::tongues::TONGUES {
        assert!(known.contains(&format!("\"{}\"", t.code)), "{}", t.code);
        let line = phrases.lines().find_map(|l| l.trim().strip_prefix(&format!("{}: ", t.code))).expect(t.code);
        let all: Vec<String> = serde_json::from_str(line.trim_end_matches(',')).unwrap();
        assert_eq!(all.len(), 40, "{}", t.code);
        assert!(all.iter().all(|p| !p.trim().is_empty() && p.chars().count() <= 80), "{}", t.code);
    }
}

// `code: [..]` of each language in a script of the window
fn listed(script: &str, code: &str) -> Vec<String> {
    let line = script.lines().find_map(|l| l.trim().strip_prefix(&format!("{code}: "))).expect(code);
    serde_json::from_str(line.trim_end_matches(',')).unwrap()
}

/// One table a language, for a native speaker to go through. After a change:
/// WRITE_PHRASES=1 cargo test -p commonty-app-translate one_table
#[test]
fn one_table_has_every_fixed_phrase_for_a_native_speaker_to_read() {
    let parts = [include_str!("../../web/screens/translate/phrases.js"), include_str!("../../web/screens/translate/words.js")];
    // and the words a wrong translation is found by, as the sign shows them
    let shown = |code: &str| commonty_app_translate::careful::shown(commonty_translate::Tongue::of(code).unwrap());
    let all = |code: &str| parts.iter().flat_map(|p| listed(p, code)).chain(shown(code).into_iter().map(Into::into)).collect::<Vec<_>>();
    let mut table = String::from("# Every fixed phrase, for native speakers

No native speaker has read these yet. They were written for the app, and are
shown and said to people as they stand here. For your language: read each line,
and say what is wrong or what one would say instead. Polite, to a stranger; the
last lines are words on buttons, and single words that matter.

Made from the app's own files by a test (`one_table_has_every_fixed_phrase`).
");
    let english = all("en");
    for t in commonty_translate::tongues::TONGUES.iter().filter(|t| t.code != "en") {
        table += &format!("\n## {}\n\n| | English | {} | Wrong? |\n| --- | --- | --- | --- |\n", t.english, t.name);
        for (i, (en, it)) in english.iter().zip(all(t.code)).enumerate() {
            table += &format!("| {} | {en} | {it} | |\n", i + 1);
        }
    }
    let file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/design/translator-phrases.md");
    if std::env::var_os("WRITE_PHRASES").is_some() {
        std::fs::write(&file, &table).unwrap();
    }
    assert_eq!(std::fs::read_to_string(file).unwrap().replace("\r\n", "\n"), table);
}

#[test]
fn a_talk_goes_on_under_what_was_said_until_it_is_closed() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "two lines", || lines(&t).len() >= 2);
    ask(&t, json!({ "do": "stop" }));
    let before = lines(&t);
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "two more", || lines(&t).len() >= before.len() + 2);
    ask(&t, json!({ "do": "stop" }));
    let after = lines(&t);
    assert_eq!(after[..before.len()], before[..]);
    let numbers: Vec<u64> = after.iter().map(|l| l["line"].as_u64().unwrap()).collect();
    assert!(numbers.windows(2).all(|w| w[0] < w[1]), "{numbers:?}");
    // the other's language is now the person's: nothing of that talk under it
    ask(&t, json!({ "do": "set", "yours": "zh" }));
    ask(&t, json!({ "do": "start" }));
    assert!(lines(&t).len() < before.len());
    ask(&t, json!({ "do": "stop" }));
    ask(&t, json!({ "do": "clear" }));
    assert!(lines(&t).is_empty());
}

#[test]
fn a_talk_nobody_speaks_in_ends_and_says_so_but_not_during_a_call() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), Phone { patience: Some(Duration::from_millis(400)), ..phone() });
    ask(&t, json!({ "do": "start" }));
    let talk = p.talk.load(Ordering::SeqCst);
    t.held(talk, true);
    std::thread::sleep(Duration::from_millis(900));
    assert_eq!(state(&t)["running"], true);
    t.held(talk, false);
    soon("ended", || state(&t)["running"] == false);
    soon("said", || state(&t)["error"] == "Nobody spoke for 5 minutes. Press Start to go on.");
    assert!(!p.mic.load(Ordering::SeqCst));
    assert_eq!(ask(&t, json!({ "do": "start" }))["error"], json!(null));
    ask(&t, json!({ "do": "stop" }));
}

#[test]
fn while_the_phone_speaks_aloud_it_says_that_it_does_not_listen() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    t.playing(Out::Earbuds, true);
    assert_eq!(state(&t)["speaking"], false, "in the ears it hears on");
    t.playing(Out::Speaker, true);
    assert_eq!(state(&t)["speaking"], true);
    t.playing(Out::Speaker, false);
    assert_eq!(state(&t)["speaking"], false);
    // a stop in the middle of a sentence leaves nothing behind for the next talk
    t.playing(Out::Speaker, true);
    ask(&t, json!({ "do": "stop" }));
    assert_eq!(ask(&t, json!({ "do": "start" }))["speaking"], false);
    ask(&t, json!({ "do": "stop" }));
}

fn typed_line(t: &Arc<Translate>, heard: &str) -> Option<Value> {
    lines(t).into_iter().find(|l| l["heard"] == heard)
}

#[test]
fn what_is_typed_into_a_talk_stands_in_it_and_the_talk_goes_on() {
    const ADDRESS: &str = "12 Garden Road";
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let tell = |text: &str| t.handle(&json!({ "do": "tell", "text": text }));
    assert_eq!(tell("Hello").unwrap_err(), "Start first.");
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    let first = lines(&t)[0].clone();
    // as typed, at once, and then what it means
    let told = tell(&format!("  {ADDRESS}\n")).unwrap();
    assert!(told["lines"].as_array().unwrap().iter().any(|l| l["heard"] == ADDRESS && l["side"] == "yours" && l["typed"] == true));
    soon("translated", || typed_line(&t, ADDRESS).unwrap()["said"] == "花园路12号");
    // in their language already: read as it is
    tell("花园路14号").unwrap();
    assert_eq!(typed_line(&t, "花园路14号").unwrap()["said"], "花园路14号");
    assert!(t.running());
    hear_until(&t, "two more spoken", || lines(&t).iter().filter(|l| l["typed"] == false).count() >= 3);
    assert!(lines(&t)[0]["heard"].as_str().unwrap().starts_with(first["heard"].as_str().unwrap()), "the first line is still the first");
    assert_eq!(*p.said.lock().unwrap(), [], "the voice says none of it by itself");
    // after Stop too, and what was typed stays over the next Start
    ask(&t, json!({ "do": "stop" }));
    tell("Yes, go straight and turn left at the bank.").unwrap();
    soon("translated after Stop", || typed_line(&t, "Yes, go straight and turn left at the bank.").is_some_and(|l| l["said"] == "有，直走，到银行左转。"));
    let before = lines(&t).len();
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "it goes on", || lines(&t).len() > before);
    assert!(typed_line(&t, ADDRESS).is_some());
    let numbers: std::collections::BTreeSet<u64> = lines(&t).iter().map(|l| l["line"].as_u64().unwrap()).collect();
    assert_eq!(numbers.len(), lines(&t).len(), "no line's number comes twice");
    assert!(tell(&"x".repeat(501)).is_err());
    let text = t.text().unwrap();
    assert!(text.contains(&format!("You: {ADDRESS}\n    ")) && text.contains("You: 花园路14号\nYou"), "{text}");
    ask(&t, json!({ "do": "stop" }));
}

#[test]
fn a_lock_wipes_what_is_typed_into_a_talk_and_none_is_taken_after_it() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    // a piece that takes ten minutes
    let (t, _) = translator(dir.path(), Plan { slow: Duration::from_secs(600), ..Plan::default() }, phone());
    ask(&t, json!({ "do": "start" }));
    ask(&t, json!({ "do": "tell", "text": "Where are we now?" }));
    std::thread::sleep(Duration::from_millis(100));
    let from = Instant::now();
    t.over();
    assert!(from.elapsed() < Duration::from_millis(300), "{:?}", from.elapsed());
    assert!(lines(&t).is_empty());
    assert_eq!(t.handle(&json!({ "do": "tell", "text": "no" })).unwrap_err(), "locked");
    std::thread::sleep(Duration::from_millis(500));
    assert!(lines(&t).is_empty());
}

#[test]
fn a_low_battery_is_said_once_in_a_talk() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    // looked at every 200 ms, said for 400
    let (t, p) = translator(dir.path(), Plan::default(), Phone { patience: Some(Duration::from_secs(2)), ..phone() });
    let said = |t: &Arc<Translate>| state(t)["battery"].clone();
    p.battery.store(11, Ordering::SeqCst);
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    assert_eq!(said(&t), json!(null));
    p.battery.store(10, Ordering::SeqCst);
    // while words come, too
    hear_until(&t, "low", || said(&t) == 10);
    p.battery.store(5, Ordering::SeqCst);
    hear_until(&t, "said long enough", || said(&t) == json!(null));
    ask(&t, json!({ "do": "stop" }));
    ask(&t, json!({ "do": "start" }));
    for _ in 0..12 {
        t.hear(&[0; 3840]);
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(said(&t), json!(null), "the same talk goes on: said already");
    }
    ask(&t, json!({ "do": "stop" }));
    ask(&t, json!({ "do": "clear" }));
    ask(&t, json!({ "do": "start" }));
    hear_until(&t, "a new talk says it again", || said(&t) == 5);
    ask(&t, json!({ "do": "stop" }));
}

#[test]
fn a_place_too_loud_for_the_talk_is_said_until_it_is_quieter() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    // words come, and the place is as loud between them as in them
    let until = |loud: i16, noisy: bool| {
        let end = Instant::now() + Duration::from_secs(20);
        while state(&t)["noisy"] != noisy {
            assert!(Instant::now() < end, "never {noisy}");
            t.hear(&[loud; 3840]);
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    until(1500, true);
    until(0, false);
    until(1500, true);
    ask(&t, json!({ "do": "stop" }));
    assert_eq!(state(&t)["noisy"], json!(false));
}

#[test]
fn a_talk_is_saved_under_what_it_is_called_and_said_more_into_the_same_file() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    assert_eq!(state(&t)["unsaved"], false, "not asked while it goes on");
    ask(&t, json!({ "do": "stop" }));
    assert_eq!((&state(&t)["unsaved"], &state(&t)["file"]), (&json!(true), &json!(null)));
    // what could not be written is not taken for saved
    assert!(t.save("2026-12-23 14.05.09", "x", |_, _| Err("full".into())).is_err());
    assert_eq!((&state(&t)["unsaved"], &state(&t)["file"]), (&json!(true), &json!(null)));
    let save = |when: &str, called: &str| {
        let mut out = (String::new(), 0);
        t.save(when, called, |name, bytes| {
            out = (name.into(), bytes.len());
            Ok(())
        })
        .unwrap();
        out
    };
    let (name, first) = save("2026-12-23 14.05.09", " ../Hotel: 9/F\n");
    assert_eq!(name, "Translations/2026-12-23 14.05.09 .. Hotel 9 F.txt");
    assert_eq!((&state(&t)["unsaved"], &state(&t)["file"]), (&json!(false), &json!(name)));
    // it goes on, and is saved again: one file, with all of it
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 2);
    ask(&t, json!({ "do": "stop" }));
    assert_eq!(state(&t)["unsaved"], true);
    let (again, more) = save("2026-12-23 15.00.00", "other");
    assert_eq!(again, name);
    assert!(more > first, "{more} {first}");
    assert_eq!(state(&t)["unsaved"], false);
    // the next talk is another file
    ask(&t, json!({ "do": "clear" }));
    assert_eq!((&state(&t)["unsaved"], &state(&t)["file"]), (&json!(false), &json!(null)));
    ask(&t, json!({ "do": "start" }));
    hear_lines(&t, 1);
    assert_eq!(save("2026-12-23 16.00.00", "").0, "Translations/2026-12-23 16.00.00.txt");
}

#[test]
fn a_translation_comes_back_to_the_one_who_typed_it_after_it_is_there_to_read() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, _) = translator(dir.path(), Plan::default(), phone());
    ask(&t, json!({ "do": "set", "into": "es" }));
    ask(&t, json!({ "do": "write", "text": "Where is the station?" }));
    soon("translated", || state(&t)["typed"]["said"] == "¿Dónde está la estación?");
    let typed = state(&t)["typed"].clone();
    assert_eq!((&typed["working"], &typed["checking"], &typed["back"]), (&json!(false), &json!(true), &Value::Null), "copied and shown without waiting");
    soon("back", || state(&t)["typed"]["back"] == "Where is the station?" && state(&t)["typed"]["checking"] == false);
    // what they answer is read by the person: it is in their language already
    ask(&t, json!({ "do": "set", "into": "en" }));
    assert_eq!(written(&t, "¿Dónde está la estación?")["back"], Value::Null);
    ask(&t, json!({ "do": "clear" }));
    // typed into a talk too
    ask(&t, json!({ "do": "start" }));
    ask(&t, json!({ "do": "tell", "text": "12 Garden Road" }));
    let line = || state(&t)["lines"].as_array().unwrap().iter().find(|l| l["typed"] == true).unwrap().clone();
    soon("the line's", || line()["back"] == "12 Garden Road");
    assert_eq!(line()["said"], "花园路12号");
}

#[test]
fn two_people_type_to_each_other_in_a_language_nobody_listens_for() {
    let dir = tempfile::tempdir().unwrap();
    with_files(dir.path());
    let (t, p) = translator(dir.path(), Plan::default(), phone());
    let tell = |side: &str, text: &str| t.handle(&json!({ "do": "tell", "side": side, "text": text }));
    assert!(tell("yours", "no").is_err() && t.handle(&json!({ "do": "open", "with": "en" })).is_err());
    ask(&t, json!({ "do": "set", "listenOnly": true }));
    assert_eq!(ask(&t, json!({ "do": "open", "with": "es" }))["with"], "es");
    tell("yours", "Where is the station?").unwrap();
    let line = |i: usize| state(&t)["lines"][i].clone();
    soon("theirs to read", || line(0)["back"] == "Where is the station?");
    assert_eq!((&line(0)["side"], &line(0)["said"]), (&json!("yours"), &json!("¿Dónde está la estación?")));
    tell("theirs", "¿Dónde está la estación?").unwrap();
    soon("mine to read", || line(1)["said"] == "Where is the station?");
    assert_eq!((&line(1)["side"], &line(1)["back"]), (&json!("theirs"), &Value::Null));
    // said aloud in the language of the one who reads it
    ask(&t, json!({ "do": "again", "line": line(0)["line"] }));
    soon("said", || p.said.lock().unwrap().iter().any(|u| u.lang == "es" && u.text.contains("estación")));
    // a word that would hurt was lost: it says so, with the phrase that is sure
    assert_eq!(line(0)["doubts"], json!([]));
    tell("yours", "Peanuts too.").unwrap();
    let doubt = json!([{ "thing": "peanuts", "said": "peanuts", "meant": "cacahuetes", "not": false, "phrase": "allergic" }]);
    soon("doubted", || line(2)["doubts"] == doubt);
    assert_eq!(line(2)["said"], "Las manzanas también.");
    ask(&t, json!({ "do": "tell", "text": "I am allergic to peanuts.", "fixed": "Tengo alergia a los cacahuetes." }));
    assert_eq!((&line(3)["said"], &line(3)["doubts"]), (&json!("Tengo alergia a los cacahuetes."), &json!([])));
    // and a time and a day
    tell("yours", "The train leaves on Thursday at ten to eight.").unwrap();
    let wrong = |i: usize| line(i)["doubts"].as_array().unwrap().iter().map(|d| (d["said"].clone(), d["meant"].clone())).collect::<Vec<_>>();
    soon("doubted", || wrong(4) == [(json!("7:50"), json!("7:50")), (json!("Thursday"), json!("jueves"))]);
    // nobody listens, and no talk that is listened to begins over it
    assert!(t.handle(&json!({ "do": "start" })).is_err() && !p.mic.load(Ordering::SeqCst));
    assert!(t.handle(&json!({ "do": "open", "with": "fr" })).is_err());
    assert_eq!(state(&t)["unsaved"], true);
    let closed = ask(&t, json!({ "do": "clear" }));
    assert_eq!((&closed["with"], &closed["lines"]), (&Value::Null, &json!([])));
    // a talk that is listened to: the other one speaks
    ask(&t, json!({ "do": "start" }));
    assert!(tell("theirs", "no").is_err());
    t.over();
    assert!(t.handle(&json!({ "do": "open", "with": "es" })).is_err());
}

//! What every app's Translate is promised, with the real engine over scripted
//! words: a text comes back in the language asked for, as many lines as went
//! in, one engine whoever asks, its memory given back, and after a lock no
//! word of it anywhere
#![cfg(unix)]
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use commonty_app_translation::files::Manifest;
use commonty_app_translation::one::Fresh;
use commonty_app_translation::{made, register, Host, Load, Made, Pack, Translation, APP, MOST};
use commonty_translate::pack::{File, Part};
use commonty_translate::{Engine, Error, Lang, Talk, Tongue, Translator};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct World {
    /// every piece a model was given, and the language said to be its own
    given: Mutex<Vec<(String, Option<&'static str>)>>,
    loads: AtomicUsize,
    /// engines whose models are in memory now
    here: AtomicUsize,
    ended: AtomicUsize,
    /// a piece is made only once this is false
    slow: AtomicBool,
    breaks: AtomicBool,
    metered: AtomicBool,
}

struct Model(Arc<World>);

impl Drop for Model {
    fn drop(&mut self) {
        self.0.here.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Model {
    fn say(&self, from: Option<&'static str>, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.0.given.lock().unwrap().push((source.into(), from));
        if self.0.breaks.swap(false, Ordering::SeqCst) {
            return Err(Error::Broke { detail: "as planned".into() });
        }
        let end = Instant::now() + Duration::from_secs(20);
        while self.0.slow.load(Ordering::SeqCst) && Instant::now() < end {
            if !made("so far") {
                return Ok("so far".into());
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(format!("{}<{source}>", to.code))
    }
}

impl Translator for Model {
    fn translate(&mut self, _: Lang, _: Lang, _: &str, _: &str, _: bool, _: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        unreachable!("no talk runs on it")
    }
    fn write(&mut self, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.say(None, to, source, made)
    }
    fn write_from(&mut self, from: &Tongue, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.say(Tongue::of(from.code).map(|t| t.code), to, source, made)
    }
}

struct Threads(Arc<World>, Option<commonty_app_device::device::Device>);

impl Host for Threads {
    fn metered(&self) -> bool {
        self.0.metered.load(Ordering::SeqCst)
    }
    fn behind(&self, work: Box<dyn FnOnce() + Send>) -> bool {
        match &self.1 {
            Some(d) => d.behind(APP, |_| work()),
            None => {
                std::thread::spawn(work);
                true
            }
        }
    }
    fn language(&self) -> String {
        "en".into()
    }
    fn free(&self) -> Option<u64> {
        None
    }
}

// sha256 of "abc"
const ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

fn pack(w: &Arc<World>, address: &str) -> Pack {
    let w = w.clone();
    let load: Load = Box::new(move |_| {
        w.loads.fetch_add(1, Ordering::SeqCst);
        w.here.fetch_add(1, Ordering::SeqCst);
        let ends = w.clone();
        Ok(Fresh { engine: Engine::text(Box::new(Model(w.clone()))), end: Some(Arc::new(move || {
            ends.ended.fetch_add(1, Ordering::SeqCst);
        })) })
    });
    let file = File { name: "m".into(), size: 3, sha256: ABC.into(), part: Part::Translate, model: String::new() };
    Pack { manifest: Manifest { address: address.into(), files: vec![file] }, load, made: None }
}

fn with_files(dir: &Path) {
    std::fs::create_dir_all(dir.join("models")).unwrap();
    std::fs::write(dir.join("models/m"), b"abc").unwrap();
}

fn translation(dir: &Path, idle: Duration) -> (Arc<Translation>, Arc<World>) {
    with_files(dir);
    let w = Arc::new(World::default());
    (Arc::new(Translation::new(dir.into(), Some(pack(&w, "https://files.invalid/")), Box::new(Threads(w.clone(), None)), idle)), w)
}

const LONG: Duration = Duration::from_secs(600);

fn until(what: &str, mut is: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "never: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn done(t: &Arc<Translation>, action: Value) -> Value {
    let mut seen = t.handle(&action).unwrap();
    until("translated", || {
        seen = t.handle(&json!({ "do": "more", "id": seen["id"] })).unwrap();
        seen["working"] == false
    });
    seen
}

#[test]
fn a_text_comes_back_in_the_persons_language_or_the_one_asked_for() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    let text = "¿Dónde está la estación? Gracias.\n\nAdiós.";
    let seen = done(&t, json!({ "do": "ask", "text": text }));
    assert_eq!(seen["said"], "en<¿Dónde está la estación? Gracias.>\n\nen<Adiós.>");
    assert_eq!((&seen["from"], &seen["to"], &seen["same"], &seen["lines"], &seen["error"]), (&json!("es"), &json!("en"), &json!(false), &Value::Null, &Value::Null));
    assert_eq!(done(&t, json!({ "do": "ask", "text": "Adiós.", "to": "nl", "from": "pt" }))["said"], "nl<Adiós.>");
    assert_eq!(w.given.lock().unwrap().last(), Some(&("Adiós.".into(), Some("pt"))), "the language corrected is not told to the model");
    // the callers with no window
    let mut told = Vec::new();
    assert_eq!(t.translate("Adiós.", Some("fr"), None, &mut |s| { told.push(s.to_string()); true }).as_deref(), Ok("fr<Adiós.>"));
    assert!(!told.is_empty());
    assert!(t.translate("Adiós.", Some("xx"), None, &mut |_| true).is_err());
    assert!(t.translate(&"x".repeat(MOST + 1), None, None, &mut |_| true).is_err());
    assert_eq!(w.loads.load(Ordering::SeqCst), 1, "one engine for them all");
}

#[test]
fn what_is_in_the_language_already_says_so_and_no_model_is_asked() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    let seen = done(&t, json!({ "do": "ask", "text": "Where is the station?" }));
    assert_eq!((&seen["same"], &seen["said"]), (&json!(true), &json!("Where is the station?")));
    assert_eq!(w.loads.load(Ordering::SeqCst), 0);
}

#[test]
fn a_list_of_lines_has_one_translation_for_each() {
    let dir = tempfile::tempdir().unwrap();
    let (t, _) = translation(dir.path(), LONG);
    let lines: Vec<String> = ["Salida", "", "Andén 2\nCuidado", "42"].map(Into::into).into();
    let want = ["en<Salida>", "", "en<Andén 2 Cuidado>", "42"];
    assert_eq!(t.lines(&lines, None, None).unwrap(), want);
    assert_eq!(done(&t, json!({ "do": "ask", "lines": lines }))["lines"], json!(want));
    assert!(t.lines(&[], None, None).unwrap().is_empty());
}

#[test]
fn nothing_is_written_to_the_disk() {
    let dir = tempfile::tempdir().unwrap();
    let (t, _) = translation(dir.path(), LONG);
    let all = || -> Vec<(std::path::PathBuf, Vec<u8>)> {
        let of = |d: &Path| std::fs::read_dir(d).unwrap().map(|e| e.unwrap().path()).collect::<Vec<_>>();
        let mut all: Vec<_> = of(dir.path()).into_iter().chain(of(&dir.path().join("models"))).filter(|p| p.is_file()).map(|p| (p.clone(), std::fs::read(p).unwrap())).collect();
        all.sort();
        all
    };
    let before = all();
    done(&t, json!({ "do": "ask", "text": "Un secreto." }));
    t.translate("Un secreto.", None, None, &mut |_| true).unwrap();
    assert_eq!(all(), before);
}

#[test]
fn the_memory_is_given_back_when_nobody_asked_for_a_while() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), Duration::from_millis(300));
    for n in 1..=2 {
        done(&t, json!({ "do": "ask", "text": "Hola." }));
        assert_eq!((w.loads.load(Ordering::SeqCst), w.here.load(Ordering::SeqCst)), (n, 1));
        until("given back", || w.here.load(Ordering::SeqCst) == 0);
        assert_eq!(w.ended.load(Ordering::SeqCst), n, "its process too");
    }
}

#[test]
fn a_model_that_breaks_says_so_and_the_next_text_reads_it_again() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    w.breaks.store(true, Ordering::SeqCst);
    assert_eq!(done(&t, json!({ "do": "ask", "text": "Hola." }))["error"], "The translator stopped working. Start it again.");
    assert_eq!(done(&t, json!({ "do": "ask", "text": "Hola." }))["said"], "en<Hola.>");
    assert_eq!(w.loads.load(Ordering::SeqCst), 2);
}

#[test]
fn a_text_closed_stops_and_its_words_go() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    w.slow.store(true, Ordering::SeqCst);
    let id = t.handle(&json!({ "do": "ask", "text": "Hola. Adiós.\nOtra." })).unwrap()["id"].clone();
    until("begun", || t.handle(&json!({ "do": "more", "id": id })).unwrap()["draft"] == "so far");
    t.handle(&json!({ "do": "stop", "id": id })).unwrap();
    assert!(t.handle(&json!({ "do": "more", "id": id })).is_err());
    // it stops at its next word, though the model is as slow as ever, and another gets its turn
    let began = Instant::now();
    let t2 = t.clone();
    let next = std::thread::spawn(move || t2.translate("Ya.", None, None, &mut |_| true));
    until("its turn", || w.given.lock().unwrap().iter().any(|(s, _)| s == "Ya."));
    assert!(began.elapsed() < Duration::from_secs(10));
    w.slow.store(false, Ordering::SeqCst);
    assert!(next.join().unwrap().is_ok());
    assert!(!w.given.lock().unwrap().iter().any(|(s, _)| s == "Otra."), "the rest of it was still translated");
}

#[test]
fn a_lock_wipes_every_word_ends_the_engine_and_nothing_begins_after_it() {
    let (dir, home) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    with_files(dir.path());
    register();
    let device = alone(home.path());
    device.unlock(Some(PIN)).unwrap();
    let w = Arc::new(World::default());
    let sitting = device.this_sitting().unwrap();
    let make = || Arc::new(Translation::new(dir.path().into(), Some(pack(&w, "https://files.invalid/")), Box::new(Threads(w.clone(), Some(device.clone()))), LONG));
    let t = made(&sitting, make).unwrap();
    w.slow.store(true, Ordering::SeqCst);
    let id = t.handle(&json!({ "do": "ask", "text": "Hola.\nOtra." })).unwrap()["id"].clone();
    until("begun", || w.here.load(Ordering::SeqCst) == 1 && !w.given.lock().unwrap().is_empty());
    device.lock(Why::Asked);
    assert_eq!(w.ended.load(Ordering::SeqCst), 1, "its process lives past the lock");
    assert!(t.handle(&json!({ "do": "more", "id": id })).is_err(), "its words are still there");
    assert!(t.handle(&json!({ "do": "ask", "text": "Hola." })).is_err() && t.translate("Hola.", None, None, &mut |_| true).is_err());
    until("the memory given back", || w.here.load(Ordering::SeqCst) == 0);
    assert_eq!(w.given.lock().unwrap().len(), 1, "the rest of it went to a model after the lock");
    assert!(made(&sitting, make).is_none());
}

// work begun for the sitting before comes late: the device's `behind` still has its thread
#[test]
fn once_over_it_takes_no_text_though_work_still_begins() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    t.over();
    assert_eq!(t.handle(&json!({ "do": "ask", "text": "Hola." })), Err("locked".into()));
    assert!(t.translate("Hola.", None, None, &mut |_| true).is_err());
    assert!(w.given.lock().unwrap().is_empty());
}

#[test]
fn a_talks_engine_takes_the_place_of_the_texts_and_there_are_never_two() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w) = translation(dir.path(), LONG);
    t.translate("Hola.", None, None, &mut |_| true).unwrap();
    let (one, _) = t.shared();
    let begin = |work: Box<dyn FnOnce() + Send>| {
        std::thread::spawn(work);
        true
    };
    let here = w.clone();
    let talk = one.load(true, &|| {
        assert_eq!(here.here.load(Ordering::SeqCst), 0, "the text's is still in memory");
        Engine::stand_in(Default::default()).map(Into::into)
    }, &begin).unwrap();
    let events = talk.start(Talk { theirs: Lang::Zh, mine: Lang::En, listen_only: false }, &begin).unwrap();
    // texts use the same one, and wait their turn in words
    assert_eq!(t.translate("Hola.", None, None, &mut |_| true), Err("A translation is already running.".into()));
    assert_eq!(w.loads.load(Ordering::SeqCst), 1);
    talk.stop();
    drop(events);
}

/// The file, sent on one connection after another
fn serve(bytes: &'static [u8]) -> (String, Arc<AtomicUsize>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let (address, asked) = (format!("http://{}/", listener.local_addr().unwrap()), Arc::new(AtomicUsize::new(0)));
    let count = asked.clone();
    std::thread::spawn(move || {
        for s in listener.incoming() {
            let mut s = s.unwrap();
            BufReader::new(s.try_clone().unwrap()).lines().map_while(Result::ok).find(|l| l.is_empty());
            count.fetch_add(1, Ordering::SeqCst);
            let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", bytes.len()).and_then(|()| s.write_all(bytes));
        }
    });
    (address, asked)
}

fn without_files(dir: &Path, bytes: &'static [u8]) -> (Arc<Translation>, Arc<World>, Arc<AtomicUsize>) {
    let (w, (address, asked)) = (Arc::new(World::default()), serve(bytes));
    (Arc::new(Translation::new(dir.into(), Some(pack(&w, &address)), Box::new(Threads(w.clone(), None)), LONG)), w, asked)
}

#[test]
fn the_first_press_fetches_the_files_once_for_all_and_then_translates() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w, asked) = without_files(dir.path(), b"abc");
    w.metered.store(true, Ordering::SeqCst);
    let able = t.handle(&json!({ "do": "able" })).unwrap();
    assert_eq!((&able["can"], &able["to"], &able["files"]["ready"], &able["files"]["size"]), (&json!(true), &json!("en"), &json!(false), &json!(3)));
    // a program does not begin a download of a gigabyte
    assert!(t.translate("Hola.", None, None, &mut |_| true).is_err());
    let ids: Vec<Value> = ["Hola.", "Adiós."].iter().map(|s| t.handle(&json!({ "do": "ask", "text": s })).unwrap()["id"].clone()).collect();
    until("waiting for Wi-Fi", || t.handle(&json!({ "do": "more", "id": ids[0] })).unwrap()["files"]["waits"] == "Waiting for Wi-Fi.");
    assert_eq!(asked.load(Ordering::SeqCst), 0);
    t.handle(&json!({ "do": "mobile" })).unwrap();
    for (id, said) in ids.iter().zip(["en<Hola.>", "en<Adiós.>"]) {
        until("translated", || t.handle(&json!({ "do": "more", "id": id })).unwrap()["said"] == said);
    }
    assert_eq!(asked.load(Ordering::SeqCst), 1);
    assert!(t.ready());
    t.handle(&json!({ "do": "remove" })).unwrap();
    assert!(!t.ready() && std::fs::read_dir(dir.path().join("models")).unwrap().count() == 0);
}

#[test]
fn a_file_that_is_not_the_right_one_is_never_run() {
    let dir = tempfile::tempdir().unwrap();
    let (t, w, _) = without_files(dir.path(), b"abd");
    assert_eq!(done(&t, json!({ "do": "ask", "text": "Hola." }))["error"], "A downloaded file was damaged. Try again.");
    assert_eq!(w.loads.load(Ordering::SeqCst), 0);
}

// what is fetched is the makers' file; the engine reads another, made of it
#[test]
fn a_file_made_of_the_fetched_one_is_held_to_its_own_hash_and_stands_alone() {
    for (made, right) in [(ABC, true), ("00", false)] {
        let dir = tempfile::tempdir().unwrap();
        let (w, (address, asked)) = (Arc::new(World::default()), serve(b"abc"));
        let file = File { name: "made".into(), size: 3, sha256: made.into(), part: Part::Translate, model: String::new() };
        let pack = Pack { made: Some(Made { file, make: |from, to| std::fs::copy(from, to).map(|_| ()).map_err(|e| Error::Broke { detail: e.to_string() }) }), ..pack(&w, &address) };
        let t = Arc::new(Translation::new(dir.path().into(), Some(pack), Box::new(Threads(w.clone(), None)), LONG));
        let seen = done(&t, json!({ "do": "ask", "text": "Hola." }));
        let here = || -> Vec<String> { std::fs::read_dir(dir.path().join("models")).unwrap().map(|f| f.unwrap().file_name().into_string().unwrap()).collect() };
        assert_eq!((seen["error"].is_null(), t.ready(), w.loads.load(Ordering::SeqCst)), (right, right, usize::from(right)), "{seen}");
        // the fetched one is not fetched again for a second try
        assert_eq!(here(), [if right { "made" } else { "m" }]);
        done(&t, json!({ "do": "ask", "text": "Adiós." }));
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        t.handle(&json!({ "do": "remove" })).unwrap();
        assert!(here().is_empty() && !t.ready());
    }
}

#[test]
fn the_licence_page_names_the_small_model_and_keeps_its_notice() {
    let (page, m) = (include_str!("../../web/licences/translator.txt"), commonty_translate::pack::small().model);
    for words in [&m.name, &m.source, &m.licence, &m.changed].into_iter().map(String::as_str).chain(m.notice.lines()) {
        assert!(page.contains(words), "{words}");
    }
}

#[test]
fn a_device_too_small_offers_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let w = Arc::new(World::default());
    let t = Arc::new(Translation::new(dir.path().into(), None, Box::new(Threads(w, None)), LONG));
    assert_eq!(t.handle(&json!({ "do": "able" })).unwrap()["can"], false);
    assert!(t.handle(&json!({ "do": "ask", "text": "Hola." })).is_err() && t.translate("Hola.", None, None, &mut |_| true).is_err());
}

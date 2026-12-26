//! A recording from start to typed text, with the real engine on the CPU
//! and a script standing in for the microphone (the cloud has none).
use commonty_ai_engine::Ggml;
use commonty_ai_runtime::backend::{Backend, LoadSpec};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use commonty_voice_run::{Capture, Context, Engines, Finished, Kind, Recorder, Source};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en.bin";
const SHA256: &str = "921e4cf8686fdd993dcd081a5da5b6c365bfde1162e72b08d75ac75289920b1f";

fn model() -> PathBuf {
    let hex = |b: &[u8]| -> String { Sha256::digest(b).iter().map(|x| format!("{x:02x}")).collect() };
    if let Ok(given) = std::env::var("COMMONTY_TEST_WHISPER_MODEL") {
        let p = PathBuf::from(given);
        assert_eq!(hex(&std::fs::read(&p).unwrap()), SHA256);
        return p;
    }
    let dir = option_env!("CARGO_TARGET_TMPDIR").map(PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let path = dir.join("ggml-tiny.en.bin");
    if std::fs::read(&path).is_ok_and(|b| hex(&b) == SHA256) {
        return path;
    }
    let mut body = Vec::new();
    ureq::get(URL).call().expect("model download").into_body().into_reader().read_to_end(&mut body).unwrap();
    assert_eq!(hex(&body), SHA256, "the downloaded model is not the pinned file");
    // a name of its own: tests that start together each fetch it, and one must not rename the other's half-written file
    let tmp = path.with_extension(format!("part-{}-{:?}", std::process::id(), std::thread::current().id()));
    std::fs::write(&tmp, &body).unwrap();
    std::fs::rename(&tmp, &path).unwrap();
    path
}

fn jfk() -> Vec<f32> {
    include_bytes!("data/jfk.wav")[44..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect()
}

fn words(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect()
}

/// Plays the recording into the sink when opened, and notes when it is closed.
struct Script {
    pcm: Vec<f32>,
    closed: Arc<AtomicBool>,
}

struct Open(Arc<AtomicBool>);

impl Capture for Open {
    fn level(&self) -> f32 {
        0.5
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

impl Source for Script {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        for chunk in self.pcm.chunks(1600) {
            sink(chunk);
        }
        self.closed.store(false, Ordering::SeqCst);
        Ok(Box::new(Open(self.closed.clone())))
    }
}

fn recorder(closed: &Arc<AtomicBool>) -> Recorder {
    let ears = Ggml::new();
    ears.load(&LoadSpec { sha256: "t".into(), context: 0, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: 4 }, &model(), None).unwrap();
    Recorder::with_engines(Arc::new(Script { pcm: jfk(), closed: closed.clone() }), Engines { ears: Arc::new(ears), brain: None, vad: None, warm: None })
}

fn ctx<'a>(account: &'a Account, device: &'a Device, vocab: &'a Vocabulary) -> Context<'a> {
    Context { account, device, vocab, device_name: "test", app: Some("Firefox"), id: "r1", title: "Standup", now: 7, notes: &[] }
}

#[test]
fn a_dictation_closes_the_microphone_first_and_types_what_was_said() {
    let closed = Arc::new(AtomicBool::new(false));
    let r = recorder(&closed);
    assert!(r.stop(std::path::Path::new("/nonexistent"), &ctx(&Account::default(), &Device::default(), &Vocabulary::default())).is_err(), "not recording");
    r.start(Kind::Dictation, None).unwrap();
    assert_eq!(r.recording().map(|x| x.0), Some(Kind::Dictation));
    assert_eq!(r.level(), 0.5);
    assert!(r.start(Kind::Dictation, None).is_err(), "one at a time");
    assert!(!closed.load(Ordering::SeqCst));
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
    assert!(closed.load(Ordering::SeqCst), "the microphone is closed when recognition runs");
    assert!(words(&done.outcome.text).contains("ask not what your country can do for you"), "{:?}", done.outcome.text);
    assert_eq!(done.record.unwrap().app.as_deref(), Some("Firefox"));
    assert!(r.recording().is_none());
}

#[test]
fn a_meeting_is_a_transcript_with_the_persons_notes() {
    let closed = Arc::new(AtomicBool::new(false));
    let r = recorder(&closed);
    r.start(Kind::Meeting, None).unwrap();
    let (a, d, v) = (Account::default(), Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
    let notes = [(3.0, "ask Sam".to_string())];
    let c = Context { notes: &notes, ..ctx(&a, &d, &v) };
    let Finished::Meeting(m) = r.stop(std::path::Path::new("/nonexistent"), &c).unwrap() else { panic!("not a meeting") };
    assert!(words(&m.transcript()).contains("your country"), "{}", m.transcript());
    assert!(m.document().contains("ask Sam") && m.document().contains("# Standup"));
}

#[test]
fn cancel_closes_the_microphone_and_keeps_nothing() {
    let closed = Arc::new(AtomicBool::new(false));
    let r = recorder(&closed);
    r.start(Kind::Dictation, None).unwrap();
    r.cancel();
    assert!(closed.load(Ordering::SeqCst));
    assert!(r.recording().is_none());
    // and with nothing downloaded, stop says so rather than guessing
    let fresh = Recorder::new(Arc::new(Script { pcm: jfk(), closed: closed.clone() }));
    fresh.start(Kind::Dictation, None).unwrap();
    let (a, d, v) = (Account::default(), Device::default(), Vocabulary::default());
    let e = fresh.stop(&std::env::temp_dir().join("voice-run-empty-models"), &ctx(&a, &d, &v)).err().unwrap();
    assert!(e.contains("not downloaded"), "{e}");
}

#[test]
fn a_decoded_file_becomes_a_transcript_without_the_microphone() {
    let closed = Arc::new(AtomicBool::new(false));
    let r = recorder(&closed);
    let t = r.transcribe(std::path::Path::new("/nonexistent"), &jfk(), &Device { languages: vec!["en".into()], ..Device::default() }, &Vocabulary::default(), &|| true).unwrap();
    assert!(words(&t.text).contains("ask not what your country can do for you"), "{}", t.text);
    assert!(t.vtt.starts_with("WEBVTT"));
    assert_eq!(t.language.as_deref(), Some("en"));
    assert!(r.recording().is_none(), "nothing was opened");
}

/// A helper that answers from a script, as another of the member's devices would.
struct Helped(std::sync::Mutex<usize>);

impl commonty_ai_runtime::backend::Backend for Helped {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "h".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::*;
        let Job::Transcribe { pcm, .. } = job else { return Err(Error::Unsupported("chat")) };
        assert!(!pcm.is_empty());
        *self.0.lock().unwrap() += 1;
        out(Event::Segment { start: 0.0, end: 1.0, text: "said on the helper".into(), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

#[test]
fn a_device_with_no_speech_model_has_its_dictation_recognised_by_a_helper_and_a_meeting_is_not() {
    let closed = Arc::new(AtomicBool::new(false));
    // no engines here and no model in the folder: this device cannot recognise
    let dir = std::env::temp_dir().join(format!("helped-{}", std::process::id()));
    let r = Recorder::new(Arc::new(Script { pcm: jfk(), closed: closed.clone() }));
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
    r.start(Kind::Dictation, None).unwrap();
    assert!(r.stop(&dir, &ctx(&a, &d, &v)).is_err(), "with no helper there is nothing to recognise it");
    let helper = Arc::new(Helped(Default::default()));
    r.use_helper(helper.clone());
    r.start(Kind::Dictation, None).unwrap();
    let Finished::Dictation(done) = r.stop(&dir, &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.text.trim(), "said on the helper");
    assert_eq!(*helper.0.lock().unwrap(), 1);
    assert!(closed.load(Ordering::SeqCst), "the microphone was closed before the audio left");
    // a meeting stays on this device: it is long, and it is the person's notes beside it
    r.start(Kind::Meeting, None).unwrap();
    assert!(r.stop(&dir, &ctx(&a, &d, &v)).is_err());
    assert_eq!(*helper.0.lock().unwrap(), 1, "the helper was not asked for a meeting");
}

/// An engine that answers each pass with the number of samples it was given, and takes a moment over it.
struct Counting(std::sync::Mutex<Vec<usize>>, std::time::Duration);

impl commonty_ai_runtime::backend::Backend for Counting {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "c".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::*;
        let Job::Transcribe { pcm, .. } = job else { return Err(Error::Unsupported("chat")) };
        std::thread::sleep(self.1);
        self.0.lock().unwrap().push(pcm.len());
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("{} samples", pcm.len()), lang: None });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
}

/// A source that gives its samples a little at a time, as a microphone does, for as long as it is open.
struct Live(Arc<AtomicBool>);
struct Mic(Arc<AtomicBool>);
impl Capture for Mic {
    fn level(&self) -> f32 {
        0.5
    }
}
impl Drop for Mic {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}
impl Source for Live {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        let open = self.0.clone();
        open.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            while open.load(Ordering::SeqCst) {
                sink(&vec![0.1f32; 1600]);
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        });
        Ok(Box::new(Mic(self.0.clone())))
    }
}

#[test]
fn the_words_so_far_come_while_a_dictation_is_spoken_and_are_gone_when_it_ends() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(50)));
    let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    assert_eq!(r.heard(), "", "nothing yet");
    // a second and a half is the least that is asked for, and a pass comes every second
    std::thread::sleep(std::time::Duration::from_millis(3300));
    let heard = r.heard();
    assert!(heard.ends_with(" samples") && !heard.starts_with('0'), "words while speaking: {heard:?}");
    let first = ears.0.lock().unwrap().len();
    assert!((1..=3).contains(&first), "one a second: {first}");
    // the sentence's own end is recognised whole, and the words so far are gone
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert!(done.outcome.text.ends_with(" samples"));
    assert_eq!(r.heard(), "");
    let sounds = || ears.0.lock().unwrap().iter().filter(|n| **n > 0).count();
    let at_stop = sounds();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(sounds(), at_stop, "no pass after the recording ended");
    assert_eq!(ears.0.lock().unwrap().last(), Some(&0), "and the engine was told to keep nothing of it");
}

#[test]
fn a_lock_in_the_middle_of_a_recording_ends_all_that_listens_to_it() {
    let open = Arc::new(AtomicBool::new(false));
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(10)));
    let r = Recorder::with_engines(Arc::new(Live(open.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1800));
    assert!(Arc::strong_count(&ears) > 1);
    // the lock drops the recorder
    let asked = ears.0.lock().unwrap().len();
    drop(r);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!open.load(Ordering::SeqCst), "the microphone is closed");
    assert_eq!(Arc::strong_count(&ears), 1, "nothing holds the engine any more");
    assert_eq!(ears.0.lock().unwrap().len(), asked, "and nothing was asked of it since");
}

#[test]
fn a_computer_too_slow_to_hear_while_the_words_are_spoken_shows_none_and_keeps_its_engine_for_the_end() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(2600)));
    let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5500));
    assert_eq!(r.heard(), "", "a pass of 2.6 s is over the limit: nothing shown");
    assert_eq!(ears.0.lock().unwrap().len(), 1, "and no second pass: the engine is the sentence's");
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    assert!(r.stop(std::path::Path::new("/nonexistent"), &ctx).is_ok());
}

// ---- words while the person speaks: the streaming recogniser (a stand-in of its three calls) ----

mod stream {
    use super::*;
    use commonty_voice_run::listen::Listener;
    use std::ffi::{c_char, c_int, c_void};

    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static CLOSED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static FAIL: AtomicBool = AtomicBool::new(false);
    static SLOW: AtomicBool = AtomicBool::new(false);

    // one word for each 0.4 s of sound, and the last held back until the end
    unsafe extern "C" fn hear(model: *mut c_void, _pcm: *const i16, n: usize, end: c_int, out: *mut c_char, room: usize) -> c_int {
        CALLS.fetch_add(1, Ordering::SeqCst);
        if SLOW.load(Ordering::SeqCst) && end != 0 {
            std::thread::sleep(std::time::Duration::from_secs(6));
        }
        if FAIL.load(Ordering::SeqCst) {
            let why = b"the recogniser broke\0";
            std::ptr::copy_nonoverlapping(why.as_ptr(), out.cast(), why.len().min(room));
            return -1;
        }
        let held = &mut *(model as *mut usize);
        *held += n;
        let words = if end != 0 { " last".to_string() } else { " word".repeat(*held / 6400) };
        if end == 0 {
            *held %= 6400;
        }
        let b = words.as_bytes();
        std::ptr::copy_nonoverlapping(b.as_ptr(), out.cast(), b.len().min(room));
        b.len() as c_int
    }
    unsafe extern "C" fn close(model: *mut c_void) {
        CLOSED.fetch_add(1, Ordering::SeqCst);
        drop(Box::from_raw(model as *mut usize));
    }
    fn stand_in() -> Listener {
        // SAFETY: the two functions are the library's calls, and `close` frees what the model is
        unsafe { Listener::from_functions(Box::into_raw(Box::new(0usize)).cast(), hear, close) }
    }
    fn ctx<'a>(a: &'a Account, d: &'a Device, v: &'a Vocabulary) -> Context<'a> {
        Context { account: a, device: d, vocab: v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] }
    }

    // the one test that uses the shared statics: they are not for two at once
    #[test]
    fn the_words_come_while_speaking_the_sentence_is_final_at_once_and_the_second_look_comes_behind() {
        let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
        let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(20)));
        let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
        r.hear_with_listener(stand_in());
        r.hint(vec!["en".into()], vec![]);
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let heard = r.heard();
        assert!(heard.starts_with("word"), "words while speaking: {heard:?}");
        assert!(ears.0.lock().unwrap().is_empty(), "the heavier recogniser is not asked while the person speaks");
        let t = std::time::Instant::now();
        let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
        assert!(t.elapsed() < std::time::Duration::from_millis(900), "the end waits for no model: {:?}", t.elapsed());
        assert!(done.outcome.text.contains("word") && done.outcome.text.trim_end().ends_with("last"), "{:?}", done.outcome.text);
        assert!(ears.0.lock().unwrap().is_empty(), "no recognition at the end: the words were heard while they were spoken");
        assert_eq!(r.heard(), "");
        // the second look: the heavier recogniser hears the kept sound once, behind, and the sound is gone after
        let said = r.second_look(std::path::Path::new("/nonexistent"), &d, &v).expect("a second look");
        assert!(said.ends_with(" samples"), "{said}");
        assert_eq!(ears.0.lock().unwrap().len(), 1);
        assert!(r.second_look(std::path::Path::new("/nonexistent"), &d, &v).is_none(), "the sound is not kept for a second one");
        // the model is back in its place: the next dictation has words too
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(900));
        assert!(r.heard().starts_with("word"), "the next one: {:?}", r.heard());
        // cancel gives the model back and keeps nothing
        r.cancel();
        assert_eq!(r.heard(), "");
        assert!(r.second_look(std::path::Path::new("/nonexistent"), &d, &v).is_none());
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(700));
        assert!(r.heard().starts_with("word"), "after a cancel: {:?}", r.heard());
        r.cancel();
        assert_eq!(CLOSED.load(Ordering::SeqCst), 0, "the model was kept all the time");

        // a language it does not know: the heavier recogniser hears the sentence, as when there is none
        r.hint(vec!["fr".into()], vec![]);
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let Finished::Dictation(f) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!() };
        assert!(f.outcome.text.contains("samples"), "{:?}", f.outcome.text);
        r.hint(vec!["en".into()], vec![]);

        // a recogniser that breaks: the sentence is heard by the heavier one, nothing is lost
        FAIL.store(true, Ordering::SeqCst);
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(800));
        let Finished::Dictation(f) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!() };
        assert!(f.outcome.text.contains("samples"), "{:?}", f.outcome.text);
        FAIL.store(false, Ordering::SeqCst);
        assert!(CLOSED.load(Ordering::SeqCst) >= 1, "a model that broke is dropped");

        // one that does not answer at the end is given up after a moment, and the sentence is heard by the heavier one
        r.hear_with_listener(stand_in());
        SLOW.store(true, Ordering::SeqCst);
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(600));
        let t = std::time::Instant::now();
        let Finished::Dictation(f) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!() };
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "{:?}", t.elapsed());
        assert!(f.outcome.text.contains("samples"), "{:?}", f.outcome.text);
        SLOW.store(false, Ordering::SeqCst);
        assert!(CALLS.load(Ordering::SeqCst) > 5);
        with_no_language_set();
    }

    /// The heavier recogniser: hears `0`, and keeps how many samples it was given each time
    struct Tells(std::sync::Mutex<&'static str>, std::sync::Mutex<Vec<usize>>);
    impl commonty_ai_runtime::backend::Backend for Tells {
        fn describe(&self) -> commonty_ai_runtime::backend::Described {
            commonty_ai_runtime::backend::Described { engine: "t".into(), version: String::new(), model: None, slots: 1, context: 0 }
        }
        fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
            Ok(())
        }
        fn unload(&self) {}
        fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
            use commonty_ai_runtime::backend::*;
            let Job::Transcribe { pcm, .. } = job else { return Err(Error::Unsupported("chat")) };
            self.1.lock().unwrap().push(pcm.len());
            if pcm.is_empty() {
                return Ok(Done { usage: Default::default(), finish: Finish::Stop });
            }
            // "later": nothing was said yet in the first three and a half seconds; "slow": English, after a second and a half
            let mut says = self.0.lock().unwrap();
            let lang = match *says {
                "later" => {
                    if pcm.len() == 56_000 {
                        *says = "de";
                    }
                    None
                }
                "slow" => {
                    std::thread::sleep(std::time::Duration::from_millis(1400));
                    Some("en".to_string())
                }
                l => Some(l.to_string()),
            };
            out(Event::Segment { start: 0.0, end: 1.0, text: "whole sentence".into(), lang });
            Ok(Done { usage: Default::default(), finish: Finish::Stop })
        }
        fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
            Ok(())
        }
    }

    // called by the one test above: it uses the same shared statics
    fn with_no_language_set() {
        let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
        let ears = Arc::new(Tells(std::sync::Mutex::new("en"), Default::default()));
        let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
        r.hear_with_listener(stand_in());
        let say = |ms: u64| {
            r.start(Kind::Dictation, None).unwrap();
            std::thread::sleep(std::time::Duration::from_millis(ms));
            let shown = r.heard();
            let Finished::Dictation(f) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!() };
            (shown, f.outcome.text.clone())
        };
        // the first one, too short to tell its language, and none was heard before: the heavier one writes it
        let (shown, text) = say(900);
        assert!(shown.starts_with("word") && text.contains("sentence"), "{shown:?} {text:?}");
        let asked = |from: usize| ears.1.lock().unwrap()[from..].to_vec();
        // English was heard: the next short one is the streamed text, once its language was asked for
        let before = asked(0).len();
        let (_, text) = say(900);
        assert!(text.trim_end().ends_with("last"), "{text:?}");
        assert_eq!(asked(before).len(), 1);
        // one of two seconds was asked about while it was spoken: nothing is asked at its end
        let before = asked(0).len();
        let (_, text) = say(1900);
        assert!(text.trim_end().ends_with("last"), "{text:?}");
        assert_eq!(asked(before), [24_000]);
        // a short one in another language straight after an English one is the heavier one's, and so is the English one after it, which it
        // writes as well
        *ears.0.lock().unwrap() = "de";
        for (ms, now) in [(900, "en"), (900, "de"), (1900, "en"), (900, "en")] {
            let (_, text) = say(ms);
            assert!(text.contains("sentence"), "{ms} {text:?}");
            *ears.0.lock().unwrap() = now;
        }
        // a computer that is slow to tell is asked once, and does not make the person wait again
        *ears.0.lock().unwrap() = "slow";
        say(900);
        let before = asked(0).len();
        let (_, text) = say(900);
        assert!(text.trim_end().ends_with("last"), "{text:?}");
        assert!(asked(before).is_empty());
        // then another language: it is told once something was said, the wrong words go away, and the sentence is the heavier one's
        *ears.0.lock().unwrap() = "later";
        let before = asked(0).len();
        let (shown, text) = say(6500);
        assert!(!shown.contains("word"), "no words of the wrong language stay: {shown:?}");
        assert!(text.contains("sentence"), "{text:?}");
        assert_eq!(asked(before)[..4], [24_000, 40_000, 56_000, 56_000], "sooner, in case it ends; then three and a half seconds each time");
        // thrown away: what the recogniser kept of it between its passes is let go
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(2500));
        r.cancel();
        let over = std::time::Instant::now();
        while asked(0).last() != Some(&0) {
            assert!(over.elapsed().as_secs() < 5, "{:?}", asked(before));
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // the next is known to be in it from its start, and once English is heard again its words stream again
        *ears.0.lock().unwrap() = "en";
        let (shown, text) = say(900);
        assert!(!shown.contains("word") && text.contains("sentence"), "{shown:?} {text:?}");
        let (shown, text) = say(900);
        assert!(shown.starts_with("word") && text.trim_end().ends_with("last"), "{shown:?} {text:?}");
    }
}

// ---- the measuring tool: the real streaming recogniser through the recorder, a recording played in real time ----

/// A recording played to the recorder as a microphone does: a tenth of a second of sound each tenth of a second.
struct Playing(Arc<std::sync::Mutex<Vec<f32>>>, Arc<AtomicBool>);
impl Source for Playing {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        let (pcm, open) = (self.0.clone(), self.1.clone());
        open.store(true, Ordering::SeqCst);
        std::thread::spawn(move || {
            let pcm = pcm.lock().unwrap().clone();
            let start = std::time::Instant::now();
            for (i, c) in pcm.chunks(1600).enumerate() {
                // each chunk is given when it has been spoken
                let due = std::time::Duration::from_millis(100 * (i as u64 + 1));
                if let Some(wait) = due.checked_sub(start.elapsed()) {
                    std::thread::sleep(wait);
                }
                if !open.load(Ordering::SeqCst) {
                    return;
                }
                sink(c);
            }
        });
        Ok(Box::new(Mic(self.1.clone())))
    }
}

/// `COMMONTY_LISTEN_LIB` (libcommonty_listen.so), `COMMONTY_LISTEN_DIR` (encoder-480ms.onnx, decoder-480ms.onnx, joiner-480ms.onnx, tokens.txt)
/// and `COMMONTY_WAV_DIR` (16 kHz mono 16-bit wavs): for each of the ten shortest and ten longest, when the first words show after the
/// speech begins and when the text is ready after the speech ends. Real time: a recording of 30 s takes 30 s.
/// With `COMMONTY_TEST_ASR_MODEL` and `COMMONTY_TEST_ASR_PROJECTOR` too, no language is set and Qwen3-ASR tells it, as in the app; else
/// English is set.
/// `cargo test -p commonty-voice-run --test record -- --ignored --nocapture the_first_words`
#[test]
#[ignore = "a measuring tool"]
fn the_first_words_and_the_final_text_through_the_recorder() {
    use commonty_voice_run::listen::Listener;
    let (lib, dir, wavs) = (std::env::var("COMMONTY_LISTEN_LIB").unwrap(), std::env::var("COMMONTY_LISTEN_DIR").unwrap(), std::env::var("COMMONTY_WAV_DIR").unwrap());
    let d = std::path::PathBuf::from(dir);
    let files = ["encoder-480ms.onnx", "decoder-480ms.onnx", "joiner-480ms.onnx", "tokens.txt"].map(|n| d.join(n));
    let t = std::time::Instant::now();
    let listener = Listener::open(&files, Some(std::path::Path::new(&lib))).expect("the recogniser opens");
    println!("the recogniser opened in {:.1} s (once, behind, at unlock)", t.elapsed().as_secs_f32());
    let mut all: Vec<(f32, Vec<f32>)> = std::fs::read_dir(wavs).unwrap().filter_map(|e| {
        let p = e.ok()?.path();
        let b = std::fs::read(&p).ok()?;
        // the samples start after the "data" chunk's header, wherever it is
        let at = b.windows(4).position(|w| w == b"data").unwrap() + 8;
        let pcm: Vec<f32> = b[at..].as_chunks::<2>().0.iter().map(|c| i16::from_le_bytes(*c) as f32 / 32768.0).collect();
        Some((pcm.len() as f32 / 16000.0, pcm))
    }).collect();
    all.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    let n = all.len();
    let picks: Vec<_> = all.iter().take(10).chain(all.iter().skip(n.saturating_sub(10).max(10))).collect();
    let qwen = std::env::var("COMMONTY_TEST_ASR_MODEL").ok().zip(std::env::var("COMMONTY_TEST_ASR_PROJECTOR").ok());
    let languages: Vec<String> = if qwen.is_some() { vec![] } else { vec!["en".into()] };
    let (a, dv, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: languages.clone(), ..Device::default() }, Vocabulary::default());
    let ears: Arc<dyn commonty_ai_runtime::backend::Backend> = match qwen {
        Some((model, projector)) => {
            let g = Ggml::new();
            g.load(&LoadSpec { sha256: "q".into(), context: 0, slots: 1, gpu_layers: Some(0), cpu_moe: 0, threads: 4 }, std::path::Path::new(&model), Some(std::path::Path::new(&projector))).unwrap();
            Arc::new(g)
        }
        None => Arc::new(Counting(Default::default(), std::time::Duration::from_millis(1))),
    };
    let shared = Arc::new(std::sync::Mutex::new(Vec::new()));
    let r = Recorder::with_engines(Arc::new(Playing(shared.clone(), Arc::new(AtomicBool::new(false)))), Engines { ears, brain: None, vad: None, warm: None });
    r.hear_with_listener(listener);
    r.hint(languages, vec![]);
    let (mut first, mut ready) = (Vec::new(), Vec::new());
    for (secs, pcm) in picks {
        // 0.3 s of quiet first, as when the key is pressed before the person speaks
        let mut p = vec![0.0f32; 4800];
        p.extend_from_slice(pcm);
        let onset = p.iter().position(|s| s.abs() > 0.025).unwrap() as f32 / 16000.0;
        let end = p.len() as f32 / 16000.0;
        *shared.lock().unwrap() = p;
        let began = std::time::Instant::now();
        r.start(Kind::Dictation, None).unwrap();
        let mut at = None;
        while began.elapsed().as_secs_f32() < end {
            if at.is_none() && !r.heard().is_empty() {
                at = Some(began.elapsed().as_secs_f32() - onset);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let stopped = std::time::Instant::now();
        let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &Context { account: &a, device: &dv, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] }).unwrap() else { panic!() };
        let after = stopped.elapsed().as_secs_f32();
        println!("{secs:5.1} s: first words {:?} s after the speech began; text ready {after:.2} s after the end: {}", at.map(|x| (x * 100.0).round() / 100.0), done.outcome.text);
        if let Some(x) = at {
            first.push(x);
        }
        ready.push(after);
        r.forget_second();
    }
    let stat = |name: &str, mut v: Vec<f32>| {
        v.sort_by(|a, b| a.partial_cmp(b).unwrap());
        if v.is_empty() {
            return println!("{name}: none");
        }
        println!("{name}: median {:.2} s, worst {:.2} s ({} of 20)", v[v.len() / 2], v[v.len() - 1], v.len());
    };
    stat("first words after the speech began", first);
    stat("final text after the end", ready);
}

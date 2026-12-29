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
    // the tests run side by side: each its own, or one takes the file another still writes
    let tmp = path.with_extension(format!("part-{:?}", std::thread::current().id()));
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
    Recorder::with_engines(Arc::new(Script { pcm: jfk(), closed: closed.clone() }), Engines { ears: Arc::new(ears), brain: None, vad: None, warm: None, anew: None })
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
    let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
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
    let at_stop = ears.0.lock().unwrap().len();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(ears.0.lock().unwrap().len(), at_stop, "no pass after the recording ended");
}

/// An engine that says "Sentence N." for every second of loud sound and counts what it was asked for; told to forget, it says so.
#[derive(Default)]
struct Talking {
    asked: std::sync::Mutex<Vec<usize>>,
    forgot: AtomicBool,
    /// How long the first answer takes, in ms
    first: std::sync::atomic::AtomicU64,
}

impl commonty_ai_runtime::backend::Backend for Talking {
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
        self.asked.lock().unwrap().push(pcm.len());
        std::thread::sleep(std::time::Duration::from_millis(self.first.swap(0, Ordering::SeqCst)));
        // each sentence is a tone as loud as its number
        let mut said: Vec<i32> = pcm.chunks(1600).map(|c| (c.iter().fold(0.0f32, |m, s| m.max(s.abs())) * 100.0).round() as i32).filter(|n| *n >= 10).collect();
        said.dedup();
        let text = said.iter().map(|n| format!("Sentence {n}.")).collect::<Vec<_>>().join(" ");
        out(Event::Segment { start: 0.0, end: 1.0, text, lang: None });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        self.forgot.store(true, Ordering::SeqCst);
        Ok(())
    }
}

/// Gives its samples ten times as fast as they are spoken, and says when it has given all.
struct Fast(Vec<f32>, Arc<AtomicBool>);
impl Source for Fast {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        let (pcm, all) = (self.0.clone(), self.1.clone());
        std::thread::spawn(move || {
            for chunk in pcm.chunks(1600) {
                sink(chunk);
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            all.store(true, Ordering::SeqCst);
        });
        Ok(Box::new(Open(Arc::new(AtomicBool::new(false)))))
    }
}

/// The small model begins anew with each piece: it is not asked every second, only where the person stops, and
/// its pieces are short, so that little is left to do at the end.
#[test]
fn the_small_model_is_asked_where_the_person_stops_and_in_short_pieces() {
    let mut pcm = Vec::new();
    for n in 1..=8 {
        pcm.extend((0..16_000 * 3).map(|i| if i % 2 == 0 { 0.1 } else { -0.1 } * n as f32));
        pcm.extend(vec![0.0; 8_000]);
    }
    let all = Arc::new(AtomicBool::new(false));
    let ears = Arc::new(Talking::default());
    let r = Recorder::with_engines(Arc::new(Fast(pcm, all.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: Some(Arc::new(|_| true)) });
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    r.start(Kind::Dictation, None).unwrap();
    while !all.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let before = ears.asked.lock().unwrap().len();
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
    let each: Vec<String> = (1..=8).map(|n| format!("Sentence {}.", n * 10)).collect();
    assert_eq!(done.outcome.raw, each.join(" "), "every sentence, once, in order");
    let asked = ears.asked.lock().unwrap();
    assert!(before > 0 && asked[0] >= 16_000 * 2, "not before the person stops: {asked:?}");
    assert!(asked.iter().all(|n| *n <= 16_000 * 11), "{asked:?}");
    let left: usize = asked[before..].iter().sum();
    assert!(left <= 16_000 * 11, "{left} samples were left to the end: {asked:?}");
}

/// It now and then hears a piece twice, which takes seconds: the rest is still heard while it is spoken, not all of it at the end.
#[test]
fn one_slow_answer_of_the_small_model_does_not_leave_the_rest_to_the_end() {
    let mut pcm = Vec::new();
    for n in 1..=8 {
        pcm.extend((0..16_000 * 3).map(|i| if i % 2 == 0 { 0.1 } else { -0.1 } * n as f32));
        pcm.extend(vec![0.0; 8_000]);
    }
    let ears = Arc::new(Talking { first: 1500.into(), ..Default::default() });
    let r = Recorder::with_engines(Arc::new(Fast(pcm, Default::default())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: Some(Arc::new(|_| true)) });
    r.start(Kind::Dictation, None).unwrap();
    let began = std::time::Instant::now();
    while !r.heard().contains("Sentence 70.") {
        assert!(began.elapsed() < std::time::Duration::from_secs(30), "it stopped listening: {:?}", ears.asked.lock().unwrap());
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    r.cancel();
}

#[test]
fn what_was_said_is_written_down_while_it_is_spoken_and_only_the_last_stretch_is_left_at_the_end() {
    let mut pcm = Vec::new();
    for n in 1..=8 {
        pcm.extend((0..16_000 * 3).map(|i| if i % 2 == 0 { 0.1 } else { -0.1 } * n as f32));
        pcm.extend(vec![0.0; 8_000]);
    }
    let (whole, all) = (pcm.len(), Arc::new(AtomicBool::new(false)));
    let ears = Arc::new(Talking::default());
    let r = Recorder::with_engines(Arc::new(Fast(pcm, all.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    r.start(Kind::Dictation, None).unwrap();
    while !all.load(Ordering::SeqCst) {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let before = ears.asked.lock().unwrap().len();
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
    let each: Vec<String> = (1..=8).map(|n| format!("Sentence {}.", n * 10)).collect();
    assert_eq!(done.outcome.raw, each.join(" "), "every sentence, once, in order");
    let asked = ears.asked.lock().unwrap();
    assert!(before > 0 && asked.iter().all(|n| *n <= 16_000 * 20), "{asked:?}");
    let left: usize = asked[before..].iter().sum();
    assert!(left < whole / 2, "{left} of {whole} samples were left to the end: {asked:?}");
    assert!(ears.forgot.load(Ordering::SeqCst), "the engine is told to keep nothing of it");
}

#[test]
fn what_was_heard_with_other_words_to_expect_is_heard_again() {
    let pcm: Vec<f32> = [vec![0.1f32; 32_000], vec![0.0; 16_000]].concat();
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    for (languages, again) in [(vec![], 0), (vec!["de".to_string()], 1)] {
        let all = Arc::new(AtomicBool::new(false));
        let ears = Arc::new(Talking::default());
        let r = Recorder::with_engines(Arc::new(Fast(pcm.clone(), all.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
        r.hint(languages, v.context(400));
        r.start(Kind::Dictation, None).unwrap();
        let began = std::time::Instant::now();
        while !(all.load(Ordering::SeqCst) && ears.asked.lock().unwrap().last().is_some_and(|n| *n > 32_000)) {
            assert!(began.elapsed() < std::time::Duration::from_secs(30), "heard to its last word while it was spoken");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let before = ears.asked.lock().unwrap().len();
        let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx(&a, &d, &v)).unwrap() else { panic!("not a dictation") };
        assert_eq!(done.outcome.raw, "Sentence 10.");
        assert_eq!(ears.asked.lock().unwrap().len() - before, again);
    }
}

/// An engine whose every answer takes a minute, unless it is told that it is no longer wanted.
#[derive(Default)]
struct Endless {
    begun: AtomicBool,
    hurried: AtomicBool,
    forgot: AtomicBool,
}

impl commonty_ai_runtime::backend::Backend for Endless {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "e".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, _: &commonty_ai_runtime::backend::Job, _: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::*;
        let began = std::time::Instant::now();
        self.begun.store(true, Ordering::SeqCst);
        while !self.hurried.load(Ordering::SeqCst) && began.elapsed() < std::time::Duration::from_secs(60) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Ok(Done { usage: Default::default(), finish: Finish::Stopped })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        self.forgot.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn hurry(&self) {
        self.hurried.store(true, Ordering::SeqCst);
    }
}

#[test]
fn a_recording_thrown_away_or_locked_ends_the_pass_that_runs_and_leaves_nothing_in_the_engine() {
    for lock in [false, true] {
        let ears = Arc::new(Endless::default());
        let r = Recorder::with_engines(Arc::new(Fast(vec![0.1; 48_000], Default::default())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
        r.start(Kind::Dictation, None).unwrap();
        let began = std::time::Instant::now();
        while !ears.begun.load(Ordering::SeqCst) {
            assert!(began.elapsed() < std::time::Duration::from_secs(30), "it is heard while it is spoken");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let t = std::time::Instant::now();
        if lock { drop(r) } else { r.cancel() }
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "nothing is waited for");
        assert!(ears.hurried.load(Ordering::SeqCst) && ears.forgot.load(Ordering::SeqCst));
    }
}

#[test]
fn a_lock_in_the_middle_of_a_recording_ends_all_that_listens_to_it() {
    let open = Arc::new(AtomicBool::new(false));
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(10)));
    let r = Recorder::with_engines(Arc::new(Live(open.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
    r.start(Kind::Dictation, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(1800));
    assert!(Arc::strong_count(&ears) > 1);
    // the lock drops the recorder
    drop(r);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!open.load(Ordering::SeqCst), "the microphone is closed");
    assert_eq!(Arc::strong_count(&ears), 1, "nothing holds the engine any more");
}

#[test]
fn a_computer_too_slow_to_hear_while_the_words_are_spoken_shows_none_and_keeps_its_engine_for_the_end() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(1500)));
    let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
    r.start(Kind::Dictation, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5500));
    assert_eq!(r.heard(), "", "a pass of 1.5 s is over the limit: nothing shown");
    assert_eq!(ears.0.lock().unwrap().len(), 1, "and no second pass: the engine is the sentence's");
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    assert!(r.stop(std::path::Path::new("/nonexistent"), &ctx).is_ok());
}

#[test]
fn a_recording_is_ended_only_by_whoever_began_it() {
    let closed = Arc::new(AtomicBool::new(false));
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::ZERO));
    let r = Recorder::with_engines(Arc::new(Script { pcm: vec![0.1; 16_000], closed: closed.clone() }), Engines { ears, brain: None, vad: None, warm: None, anew: None });
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let dir = std::path::Path::new("/nonexistent");
    let first = r.start(Kind::Dictation, None).unwrap();
    r.stop_run(first, dir, &ctx(&a, &d, &v)).unwrap();
    let meeting = r.start(Kind::Meeting, None).unwrap();
    assert!(r.stop_run(first, dir, &ctx(&a, &d, &v)).is_err() && !r.goes_on(first));
    r.cancel_run(first);
    assert!(r.goes_on(meeting) && !closed.load(Ordering::SeqCst), "the meeting goes on");
    assert!(matches!(r.stop_run(meeting, dir, &ctx(&a, &d, &v)), Ok(Finished::Meeting(_))));
}

#[test]
fn a_recording_says_when_nothing_more_of_it_is_kept() {
    let closed = Arc::new(AtomicBool::new(false));
    let most = commonty_voice::audio::MAX_SECONDS * 16_000;
    for (samples, full) in [(most - 1, false), (most, true), (most + 1600, true)] {
        let ears = Arc::new(Counting(Default::default(), std::time::Duration::ZERO));
        let r = Recorder::with_engines(Arc::new(Script { pcm: vec![0.1; samples], closed: closed.clone() }), Engines { ears, brain: None, vad: None, warm: None, anew: None });
        let run = r.start(Kind::Dictation, None).unwrap();
        assert_eq!(r.is_full(run), full, "{samples}");
        assert!(!r.is_full(run + 1));
        r.cancel();
    }
}

/// Hears each recording by its loudness, in its own time, and gives up what runs when it is told to hurry, whosever it is.
#[derive(Default)]
struct Loudness {
    free: AtomicBool,
    hurried: AtomicBool,
    runs: std::sync::Mutex<Vec<f32>>,
}

impl commonty_ai_runtime::backend::Backend for Loudness {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "l".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::*;
        let Job::Transcribe { pcm, .. } = job else { return Err(Error::Unsupported("chat")) };
        let loud = pcm.iter().copied().fold(0.0, f32::max);
        self.hurried.store(false, Ordering::SeqCst);
        self.runs.lock().unwrap().push(loud);
        let began = std::time::Instant::now();
        while !self.free.load(Ordering::SeqCst) && began.elapsed().as_secs() < 30 {
            if self.hurried.load(Ordering::SeqCst) {
                return Ok(Done { usage: Default::default(), finish: Finish::Stopped });
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("loud {loud}"), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn hurry(&self) {
        self.hurried.store(true, Ordering::SeqCst);
    }
}

/// Each recording is louder than the one before.
struct Louder(std::sync::atomic::AtomicUsize);
impl Source for Louder {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        sink(&vec![n as f32 / 10.0; 32_000]);
        Ok(Box::new(Open(Default::default())))
    }
}

#[test]
fn a_recording_begun_and_ended_while_the_last_one_is_worked_out_takes_no_word_from_it() {
    let nowhere = std::path::Path::new("/nonexistent");
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let text = |f: Result<Finished, String>| match f {
        Ok(Finished::Dictation(done)) => done.outcome.text,
        Ok(_) => panic!("not a dictation"),
        Err(e) => format!("lost: {e}"),
    };
    for thrown_away in [false, true] {
        let ears = Arc::new(Loudness::default());
        let r = Recorder::with_engines(Arc::new(Louder(Default::default())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None, anew: None });
        let first = r.start(Kind::Dictation, None).unwrap();
        std::thread::scope(|s| {
            let one = s.spawn(|| text(r.stop_run(first, nowhere, &ctx(&a, &d, &v))));
            let began = std::time::Instant::now();
            while ears.runs.lock().unwrap().is_empty() || r.recording().is_some() {
                assert!(began.elapsed().as_secs() < 30);
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let second = r.start(Kind::Dictation, None).unwrap();
            // it is listened to while it is spoken, and waits for the engine
            std::thread::sleep(std::time::Duration::from_millis(400));
            if thrown_away {
                r.cancel_run(second);
            } else {
                let (r, a, d, v) = (&r, &a, &d, &v);
                let two = s.spawn(move || text(r.stop_run(second, nowhere, &ctx(a, d, v))));
                std::thread::sleep(std::time::Duration::from_millis(200));
                ears.free.store(true, Ordering::SeqCst);
                assert_eq!(two.join().unwrap(), "loud 0.2");
            }
            ears.free.store(true, Ordering::SeqCst);
            assert_eq!(one.join().unwrap(), "loud 0.1", "thrown away: {thrown_away}");
        });
        assert!(!r.has_kept());
    }
}

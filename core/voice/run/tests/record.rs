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
    let tmp = path.with_extension("part");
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
    let at_stop = ears.0.lock().unwrap().len();
    std::thread::sleep(std::time::Duration::from_millis(1500));
    assert_eq!(ears.0.lock().unwrap().len(), at_stop, "no pass after the recording ended");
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
    drop(r);
    std::thread::sleep(std::time::Duration::from_millis(500));
    assert!(!open.load(Ordering::SeqCst), "the microphone is closed");
    assert_eq!(Arc::strong_count(&ears), 1, "nothing holds the engine any more");
}

#[test]
fn a_computer_too_slow_to_hear_while_the_words_are_spoken_shows_none_and_keeps_its_engine_for_the_end() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::from_millis(1500)));
    let r = Recorder::with_engines(Arc::new(Live(Arc::new(AtomicBool::new(false)))), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5500));
    assert_eq!(r.heard(), "", "a pass of 1.5 s is over the limit: nothing shown");
    assert_eq!(ears.0.lock().unwrap().len(), 1, "and no second pass: the engine is the sentence's");
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    assert!(r.stop(std::path::Path::new("/nonexistent"), &ctx).is_ok());
}

/// An engine that can be ended in the middle of a pass, as the real one can: it says how many samples it was given, whether more of the
/// recording was to come, and whether it finished.
struct Stoppable {
    asked: std::sync::Mutex<Vec<(usize, bool, bool)>>,
    /// in milliseconds
    pass: std::sync::atomic::AtomicU64,
    stop: AtomicBool,
    cleared: AtomicBool,
}

impl commonty_ai_runtime::backend::Backend for Stoppable {
    fn describe(&self) -> commonty_ai_runtime::backend::Described {
        commonty_ai_runtime::backend::Described { engine: "s".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &commonty_ai_runtime::backend::LoadSpec, _: &std::path::Path, _: Option<&std::path::Path>) -> Result<(), commonty_ai_runtime::backend::Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &commonty_ai_runtime::backend::Job, out: &mut dyn FnMut(commonty_ai_runtime::backend::Event) -> commonty_ai_runtime::backend::Flow) -> Result<commonty_ai_runtime::backend::Done, commonty_ai_runtime::backend::Error> {
        use commonty_ai_runtime::backend::*;
        let Job::Transcribe { pcm, more, .. } = job else { return Err(Error::Unsupported("chat")) };
        let begun = std::time::Instant::now();
        while *more && begun.elapsed() < std::time::Duration::from_millis(self.pass.load(Ordering::SeqCst)) {
            if self.stop.load(Ordering::SeqCst) {
                self.asked.lock().unwrap().push((pcm.len(), *more, false));
                return Ok(Done { usage: Default::default(), finish: Finish::Stopped });
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        self.asked.lock().unwrap().push((pcm.len(), *more, true));
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("{} samples", pcm.len()), lang: None });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), commonty_ai_runtime::backend::Error> {
        self.cleared.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn stopping(&self, on: bool) -> bool {
        self.stop.store(on, Ordering::SeqCst);
        true
    }
}

fn stoppable(pass_ms: u64) -> Arc<Stoppable> {
    Arc::new(Stoppable { asked: Default::default(), pass: pass_ms.into(), stop: AtomicBool::new(false), cleared: AtomicBool::new(false) })
}

/// Gives all it has at once
struct Said(Vec<f32>);
impl Source for Said {
    fn open(&self, _: Option<&str>, mut sink: commonty_voice_run::Sink) -> Result<Box<dyn Capture>, String> {
        sink(&self.0);
        Ok(Box::new(Mic(Arc::new(AtomicBool::new(true)))))
    }
}

fn until(what: &str, mut so: impl FnMut() -> bool) {
    let began = std::time::Instant::now();
    while !so() {
        assert!(began.elapsed() < std::time::Duration::from_secs(30), "{what}");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn letting_go_ends_the_pass_that_runs_and_never_waits_for_it() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    // a pass of a minute: waited for, this test would not end in time
    let ears = stoppable(60_000);
    let r = Recorder::with_engines(Arc::new(Said(vec![0.1; 48_000])), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    for after in [1500, 0] {
        r.start(Kind::Dictation, None).unwrap();
        // in the middle of a pass, and before the first
        std::thread::sleep(std::time::Duration::from_millis(after));
        let t = std::time::Instant::now();
        let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "{:?}", t.elapsed());
        assert_eq!(done.outcome.raw, "48000 samples", "all that was said, once");
    }
    assert_eq!(*ears.asked.lock().unwrap(), [(48_000, true, false), (48_000, false, true), (48_000, false, true)]);
}

#[test]
fn a_computer_that_becomes_slow_shows_no_words_and_goes_on_listening() {
    // quick for the first passes, then not
    let ears = stoppable(1);
    let r = Recorder::with_engines(Arc::new(Said(vec![0.1; 48_000])), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    until("the words so far are shown", || !r.heard().is_empty());
    ears.pass.store(900, Ordering::SeqCst);
    until("words that stand still are not", || r.heard().is_empty());
    let n = ears.asked.lock().unwrap().len();
    until("it is listened to all the same", || ears.asked.lock().unwrap().len() > n);
    assert_eq!(r.heard(), "");
    r.cancel();
}

#[test]
fn a_stretch_as_long_as_the_engine_takes_at_once_is_recognised_while_the_person_speaks_and_not_again_at_the_end() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    // a minute of it, with a quiet place at 27 s
    let mut pcm = vec![0.1f32; 16_000 * 60];
    pcm[16_000 * 27..16_000 * 27 + 1600].fill(0.0);
    let parts = commonty_ai_engine::asr_lang::windows(&pcm);
    assert!(parts.len() > 2, "{parts:?}");
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r", title: "t", now: 1, notes: &[] };
    let text = |parts: &[(usize, usize)]| parts.iter().map(|(from, to)| format!("{} samples", to - from)).collect::<Vec<_>>().join(" ");
    let ears = stoppable(1);
    let r = Recorder::with_engines(Arc::new(Said(pcm.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.start(Kind::Dictation, None).unwrap();
    until("the last stretch is listened to", || ears.asked.lock().unwrap().iter().any(|a| a.1));
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.raw, text(&parts), "every stretch, in order, once");
    let asked = ears.asked.lock().unwrap().clone();
    let last = parts.last().unwrap().1 - parts.last().unwrap().0;
    assert_eq!(asked.last(), Some(&(last, false, true)), "at the end only the rest is asked for");
    // other words to expect than the passes had: nothing of them is used
    let ears = stoppable(1);
    let r = Recorder::with_engines(Arc::new(Said(pcm.clone())), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
    r.hint(vec!["de".into()], vec![]);
    r.start(Kind::Dictation, None).unwrap();
    until("the last stretch is listened to", || ears.asked.lock().unwrap().iter().any(|a| a.1));
    let Finished::Dictation(done) = r.stop(std::path::Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.raw, format!("{} samples", pcm.len()));
}

#[test]
fn a_recording_thrown_away_or_locked_leaves_nothing_of_it_in_the_engine() {
    for lock in [false, true] {
        let ears = stoppable(60_000);
        let r = Recorder::with_engines(Arc::new(Said(vec![0.1; 48_000])), Engines { ears: ears.clone(), brain: None, vad: None, warm: None });
        r.start(Kind::Dictation, None).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(1500));
        let t = std::time::Instant::now();
        if lock { drop(r) } else { r.cancel() }
        assert!(t.elapsed() < std::time::Duration::from_secs(5), "nothing is waited for");
        until("the engine let go of it", || ears.cleared.load(Ordering::SeqCst));
        assert!(ears.asked.lock().unwrap().iter().all(|a| !a.2), "the pass was ended");
        assert!(!ears.stop.load(Ordering::SeqCst), "and the next recording is heard");
    }
}

#[test]
fn a_recording_is_ended_only_by_whoever_began_it() {
    let closed = Arc::new(AtomicBool::new(false));
    let ears = Arc::new(Counting(Default::default(), std::time::Duration::ZERO));
    let r = Recorder::with_engines(Arc::new(Script { pcm: vec![0.1; 16_000], closed: closed.clone() }), Engines { ears, brain: None, vad: None, warm: None });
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
        let r = Recorder::with_engines(Arc::new(Script { pcm: vec![0.1; samples], closed: closed.clone() }), Engines { ears, brain: None, vad: None, warm: None });
        let run = r.start(Kind::Dictation, None).unwrap();
        assert_eq!(r.is_full(run), full, "{samples}");
        assert!(!r.is_full(run + 1));
        r.cancel();
    }
}

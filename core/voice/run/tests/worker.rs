//! The engine in a process of its own: one that does not answer is ended by its process id and
//! started again with the same audio, and the recording is kept when it cannot be recognised.
//! The stand-in worker is its own program (src/bin/commonty-voice-stand-in.rs), which hangs or exits
//! when the test says so, so a real process is really ended.
use commonty_ai_runtime::backend::{Backend, Error, Event, Flow, Job};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use commonty_voice_run::worker::{Init, Worker, NOT_ANSWERING};
use commonty_voice_run::{Capture, Context, Engines, Finished, Kind, Recorder, Sink, Source};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

fn command(count: &Path, bad: u64, how: &str) -> Arc<dyn Fn() -> Command + Send + Sync> {
    let (count, how) = (count.to_path_buf(), how.to_string());
    Arc::new(move || {
        let mut c = Command::new(env!("CARGO_BIN_EXE_commonty-voice-stand-in"));
        c.env("COMMONTY_TEST_COUNT", &count).env("COMMONTY_TEST_BAD", bad.to_string()).env("COMMONTY_TEST_HOW", &how);
        c
    })
}

fn fresh(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("worker-{name}-{}", std::process::id()));
    let _ = std::fs::remove_file(&d);
    d
}

fn worker(count: &Path, bad: u64, how: &str) -> Worker {
    Worker::new(command(count, bad, how), Init { dir: String::new(), brain: false }).with_deadlines(Duration::from_secs(30), Arc::new(|_| Duration::from_millis(1500)))
}

fn transcribe(n: usize) -> Job {
    Job::Transcribe { pcm: vec![0.25; n], languages: vec![], context: vec![] }
}

fn heard(w: &dyn Backend, n: usize) -> Result<Vec<String>, Error> {
    let mut texts = Vec::new();
    w.run(&transcribe(n), &mut |e| {
        if let Event::Segment { text, .. } = e {
            texts.push(text);
        }
        Flow::Go
    })?;
    Ok(texts)
}

fn alive(pid: u32) -> bool {
    Path::new(&format!("/proc/{pid}")).exists()
}

#[test]
fn an_answering_worker_gives_what_the_model_said() {
    let w = worker(&fresh("ok"), 0, "hang");
    assert_eq!(heard(&w, 16_000).unwrap(), ["heard 16000"]);
    assert_eq!(heard(&w, 8_000).unwrap(), ["heard 8000"], "the same process takes the next");
    assert!(w.ended().is_empty());
    w.unload();
    assert!(w.pid().is_none());
}

#[test]
fn a_worker_that_hangs_is_ended_by_its_pid_and_started_again_with_the_same_audio() {
    let count = fresh("hang");
    let w = worker(&count, 1, "hang");
    // the first process hangs on this request
    let t = std::time::Instant::now();
    let texts = heard(&w, 16_000).unwrap();
    assert_eq!(texts, ["heard 16000 on the processor"], "the same audio, whole, once, from a process told to use the processor only (the graphics card may be what failed)");
    assert!(t.elapsed() >= Duration::from_millis(1500) && t.elapsed() < Duration::from_secs(20), "{:?}", t.elapsed());
    let ended = w.ended();
    assert_eq!(ended.len(), 1);
    assert!(!alive(ended[0]), "the hung process is gone");
    let now = w.pid().expect("a new one runs");
    assert_ne!(now, ended[0]);
    assert!(alive(now));
    w.unload();
    assert!(!alive(now), "unloading ends it too");
    // and a worker let go of (the lock drops the recorder) takes its process with it
    let w2 = worker(&fresh("drop"), 0, "hang");
    heard(&w2, 100).unwrap();
    let pid = w2.pid().unwrap();
    assert!(alive(pid));
    drop(w2);
    assert!(!alive(pid), "dropped, gone");
}

#[test]
fn a_request_that_is_no_longer_wanted_is_given_up_in_the_process_and_the_same_process_takes_the_next() {
    let w = Worker::new(command(&fresh("hurry"), 1, "wait"), Init { dir: String::new(), brain: false });
    // with nothing running there is nobody to tell
    w.hurry();
    w.clear(0).unwrap();
    std::thread::scope(|s| {
        let first = s.spawn(|| w.run(&transcribe(16_000), &mut |e| panic!("{e:?}")));
        while !first.is_finished() {
            w.hurry();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(first.join().unwrap().unwrap().finish, commonty_ai_runtime::backend::Finish::Stopped);
    });
    let pid = w.pid();
    assert_eq!(heard(&w, 8_000).unwrap(), ["heard 8000"]);
    w.clear(0).unwrap();
    assert_eq!(heard(&w, 4_000).unwrap(), ["heard 4000 cleared 1"], "told before the next request, taken before it");
    assert!(w.pid() == pid && w.ended().is_empty());
}

#[test]
fn a_worker_that_dies_is_started_again() {
    let w = worker(&fresh("exit"), 1, "exit");
    assert_eq!(heard(&w, 4000).unwrap(), ["heard 4000 on the processor"]);
    assert_eq!(w.ended().len(), 1);
}

#[test]
fn a_process_that_dies_or_hangs_while_it_loads_is_started_again_on_the_processor() {
    for how in ["exit", "hang"] {
        let start: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(move || {
            let mut c = Command::new(env!("CARGO_BIN_EXE_commonty-voice-stand-in"));
            c.env("COMMONTY_TEST_START", how);
            c
        });
        let w = Worker::new(start, Init { dir: String::new(), brain: false }).with_deadlines(Duration::from_millis(1500), Arc::new(|_| Duration::from_secs(10)));
        assert_eq!(heard(&w, 4000).unwrap(), ["heard 4000 on the processor"], "{how}");
        assert_eq!(heard(&w, 2000).unwrap(), ["heard 2000 on the processor"], "{how}: and stays there");
        assert_eq!(w.ended().len(), 1, "{how}: one process went wrong, once");
    }
}

#[test]
fn what_the_card_refuses_is_asked_once_more_on_the_processor_and_stays_there() {
    let w = worker(&fresh("card"), 99, "card");
    assert_eq!(heard(&w, 4000).unwrap(), ["heard 4000 on the processor"]);
    assert_eq!(heard(&w, 2000).unwrap(), ["heard 2000 on the processor"]);
}

#[test]
fn a_model_that_says_no_on_the_processor_too_is_asked_no_more_and_the_card_is_not_blamed() {
    let count = fresh("fail");
    let w = worker(&count, 2, "fail");
    let e = heard(&w, 4000).unwrap_err().to_string();
    assert!(e.contains("the model refused"), "{e}");
    assert!(w.ended().is_empty(), "nothing hung");
    assert_eq!(std::fs::metadata(&count).unwrap().len(), 2, "asked twice, once without the card");
    assert_eq!(heard(&w, 2000).unwrap(), ["heard 2000"], "the next may use the card again");
}

#[test]
fn a_worker_that_never_answers_is_given_up_after_two_tries() {
    let w = worker(&fresh("never"), 99, "hang");
    let e = heard(&w, 4000).unwrap_err().to_string();
    assert!(e.contains(NOT_ANSWERING), "{e}");
    let ended = w.ended();
    assert_eq!(ended.len(), 2, "two processes, each ended");
    assert!(ended.iter().all(|p| !alive(*p)));
}

struct Script(Vec<f32>);
struct Open;
impl Capture for Open {
    fn level(&self) -> f32 {
        0.0
    }
}
impl Source for Script {
    fn open(&self, _: Option<&str>, mut sink: Sink) -> Result<Box<dyn Capture>, String> {
        for chunk in self.0.chunks(1600) {
            sink(chunk);
        }
        Ok(Box::new(Open))
    }
}

#[test]
fn the_recording_is_kept_when_the_engine_cannot_answer_and_tried_again_on_request() {
    let count = fresh("kept");
    // the first two processes hang (one request, two tries); the third answers
    let w = Arc::new(worker(&count, 2, "hang"));
    let engines = Engines { ears: w.clone(), brain: None, vad: None, warm: None, anew: None };
    let r = Recorder::with_engines(Arc::new(Script(vec![0.5; 16_000])), engines);
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: Some("Firefox"), id: "r1", title: "t", now: 1, notes: &[] };
    r.start(Kind::Dictation, None).unwrap();
    let e = r.stop(Path::new("/nonexistent"), &ctx).err().expect("it could not be recognised");
    assert!(e.contains(NOT_ANSWERING), "{e}");
    assert!(r.has_kept(), "the recording is kept in memory");
    assert_eq!(w.ended().len(), 2);
    let Finished::Dictation(done) = r.retry(Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.text, "heard 16000 on the processor", "the whole recording, as it was");
    assert!(!r.has_kept(), "and gone once it is recognised");
    // a recording kept is thrown away by a cancel, and not by the next one: nothing said is lost
    let w2 = Arc::new(worker(&fresh("kept2"), 99, "hang"));
    let r2 = Recorder::with_engines(Arc::new(Script(vec![0.5; 8000])), Engines { ears: w2, brain: None, vad: None, warm: None, anew: None });
    r2.start(Kind::Dictation, None).unwrap();
    assert!(r2.stop(Path::new("/nonexistent"), &ctx).is_err());
    assert!(r2.has_kept());
    r2.cancel();
    assert!(!r2.has_kept());
    r2.start(Kind::Dictation, None).unwrap();
    assert!(r2.stop(Path::new("/nonexistent"), &ctx).is_err());
    r2.start(Kind::Dictation, None).unwrap();
    assert!(r2.has_kept(), "a new recording leaves the kept one alone");
}

#[test]
fn the_recording_is_kept_too_when_the_engine_does_not_start_or_cannot_load_its_model() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r1", title: "t", now: 1, notes: &[] };
    let given = |w: Worker| Engines { ears: Arc::new(w), brain: None, vad: None, warm: None, anew: None };
    let gone: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(|| Command::new("/nonexistent/engine"));
    // the engine itself, where its model is not
    let ends: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(|| Command::new(env!("CARGO_BIN_EXE_commonty-voice-worker")));
    let init = || Init { dir: "/nonexistent/models".into(), brain: false };
    for (what, engines) in [("no program", given(Worker::new(gone, init()))), ("no model", given(Worker::new(ends, init()))), ("the model says no", given(worker(&fresh("no"), 99, "fail")))] {
        for kind in [Kind::Dictation, Kind::Meeting] {
            let engines = Engines { ears: engines.ears.clone(), brain: None, vad: None, warm: None, anew: None };
            let r = Recorder::with_engines(Arc::new(Script(vec![0.5; 16_000])), engines);
            r.start(kind, None).unwrap();
            assert!(r.stop(Path::new("/nonexistent"), &ctx).is_err(), "{what}");
            assert!(r.has_kept(), "{what}: the recording is kept in memory");
        }
    }
    // no engine to be had at all (nothing downloaded), and then it is there: the same recording, whole
    let r = Recorder::new(Arc::new(Script(vec![0.5; 16_000])));
    r.start(Kind::Dictation, None).unwrap();
    assert!(r.stop(Path::new("/nonexistent"), &ctx).is_err() && r.has_kept());
    r.use_helper(Arc::new(worker(&fresh("later"), 0, "hang")));
    let Finished::Dictation(done) = r.retry(Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.text, "heard 16000");
    assert!(!r.has_kept());
}

#[test]
fn what_is_said_while_the_model_still_loads_is_heard_whole() {
    let start: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(|| {
        let mut c = Command::new(env!("CARGO_BIN_EXE_commonty-voice-stand-in"));
        c.env("COMMONTY_TEST_START", "slow");
        c
    });
    let w = Arc::new(Worker::new(start, Init { dir: String::new(), brain: false }));
    let r = Recorder::with_engines(Arc::new(Script(vec![0.5; 16_000])), Engines { ears: w, brain: None, vad: None, warm: None, anew: None });
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r1", title: "t", now: 1, notes: &[] };
    // the first, and another one: both begin and end before the model is there
    let t = std::time::Instant::now();
    let ended: Vec<_> = (0..2).map(|_| r.start(Kind::Dictation, None).and_then(|run| r.end_run(run)).unwrap()).collect();
    assert!(t.elapsed() < Duration::from_millis(900), "nobody waits for it: {:?}", t.elapsed());
    for e in ended {
        let Finished::Dictation(done) = r.work_out(e, Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
        assert!(done.outcome.text.to_lowercase().starts_with("heard 16000"), "{}", done.outcome.text);
    }
    assert!(t.elapsed() >= Duration::from_secs(1), "it was slow");
}

#[test]
fn two_recordings_the_engine_fails_one_after_the_other_are_both_kept_and_tried_in_their_order() {
    let w = Arc::new(worker(&fresh("both"), 4, "hang"));
    let r = Recorder::with_engines(Arc::new(Longer(Default::default())), Engines { ears: w, brain: None, vad: None, warm: None, anew: None });
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r1", title: "t", now: 1, notes: &[] };
    let ended: Vec<_> = (0..2).map(|_| r.start(Kind::Meeting, None).and_then(|run| r.end_run(run)).unwrap()).collect();
    // each is asked for twice, and each time the process hangs
    for e in ended {
        assert!(r.work_out(e, Path::new("/nonexistent"), &ctx).is_err());
    }
    for n in [8000, 16_000] {
        assert!(r.has_kept());
        let Finished::Meeting(m) = r.retry(Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a meeting") };
        assert!(m.transcript().contains(&format!("heard {n}")), "{}", m.transcript());
    }
    assert!(!r.has_kept());
}

/// Each recording is half a second longer than the one before.
struct Longer(std::sync::atomic::AtomicUsize);
impl Source for Longer {
    fn open(&self, _: Option<&str>, mut sink: Sink) -> Result<Box<dyn Capture>, String> {
        let n = self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        sink(&vec![0.5; 8000 * n]);
        Ok(Box::new(Open))
    }
}

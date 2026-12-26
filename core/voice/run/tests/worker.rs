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
    Job::Transcribe { pcm: vec![0.25; n], languages: vec![], context: vec![], more: false }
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
fn a_worker_that_dies_is_started_again() {
    let w = worker(&fresh("exit"), 1, "exit");
    assert_eq!(heard(&w, 4000).unwrap(), ["heard 4000 on the processor"]);
    assert_eq!(w.ended().len(), 1);
}

#[test]
fn a_model_that_says_no_is_not_asked_again_on_a_new_process() {
    let count = fresh("fail");
    let w = worker(&count, 1, "fail");
    let e = heard(&w, 4000).unwrap_err().to_string();
    assert!(e.contains("the model refused"), "{e}");
    assert!(w.ended().is_empty(), "nothing hung, nothing ended");
    assert_eq!(std::fs::metadata(&count).unwrap().len(), 1, "it was asked once");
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
    let engines = Engines { ears: w.clone(), brain: None, vad: None, warm: None };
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
    // a recording kept is thrown away by a cancel and by the next one
    let w2 = Arc::new(worker(&fresh("kept2"), 99, "hang"));
    let r2 = Recorder::with_engines(Arc::new(Script(vec![0.5; 8000])), Engines { ears: w2, brain: None, vad: None, warm: None });
    r2.start(Kind::Dictation, None).unwrap();
    assert!(r2.stop(Path::new("/nonexistent"), &ctx).is_err());
    assert!(r2.has_kept());
    r2.cancel();
    assert!(!r2.has_kept());
    r2.start(Kind::Dictation, None).unwrap();
    assert!(r2.stop(Path::new("/nonexistent"), &ctx).is_err());
    r2.start(Kind::Dictation, None).unwrap();
    assert!(!r2.has_kept(), "a new recording replaces the kept one");
}

#[test]
fn the_recording_is_kept_too_when_the_engine_does_not_start_or_cannot_load_its_model() {
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device::default(), Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: None, id: "r1", title: "t", now: 1, notes: &[] };
    let given = |w: Worker| Engines { ears: Arc::new(w), brain: None, vad: None, warm: None };
    let gone: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(|| Command::new("/nonexistent/engine"));
    // the engine itself, where its model is not
    let ends: Arc<dyn Fn() -> Command + Send + Sync> = Arc::new(|| Command::new(env!("CARGO_BIN_EXE_commonty-voice-worker")));
    let init = || Init { dir: "/nonexistent/models".into(), brain: false };
    for (what, engines) in [("no program", given(Worker::new(gone, init()))), ("no model", given(Worker::new(ends, init()))), ("the model says no", given(worker(&fresh("no"), 2, "fail")))] {
        for kind in [Kind::Dictation, Kind::Meeting] {
            let engines = Engines { ears: engines.ears.clone(), brain: None, vad: None, warm: None };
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
fn a_request_told_to_stop_ends_at_once_in_the_same_process_and_the_next_one_is_answered() {
    let make = command(&fresh("stop"), 0, "hang");
    let slow = Arc::new(move || {
        let mut c = make();
        c.env("COMMONTY_TEST_SLOW_MS", "20000");
        c
    });
    let w = Arc::new(Worker::new(slow, Init { dir: String::new(), brain: false }));
    // nothing runs: a stop is for nothing, and the next request is not its
    assert!(w.stopping(true));
    assert_eq!(heard(w.as_ref(), 16_000).unwrap(), ["heard 16000"]);
    w.stopping(true);
    assert_eq!(heard(w.as_ref(), 8_000).unwrap(), ["heard 8000"], "a stop after its request stops nothing");
    let pid = w.pid();
    let other = w.clone();
    let running = std::thread::spawn(move || other.run(&transcribe(32_000), &mut |_| panic!("a stopped request says nothing")));
    std::thread::sleep(Duration::from_millis(300));
    assert!(!running.is_finished());
    let t = std::time::Instant::now();
    w.stopping(true);
    assert_eq!(running.join().unwrap().unwrap().finish, commonty_ai_runtime::backend::Finish::Stopped);
    assert!(t.elapsed() < Duration::from_secs(5), "ended, not waited for: {:?}", t.elapsed());
    assert_eq!(heard(w.as_ref(), 4_000).unwrap(), ["heard 4000"]);
    assert_eq!((w.pid(), w.ended()), (pid, vec![]), "the same process all along");
    // what it keeps of a recording is let go of when it is told
    w.clear(0).unwrap();
    assert_eq!(heard(w.as_ref(), 4_000).unwrap(), ["heard 4000, cleared"]);
}

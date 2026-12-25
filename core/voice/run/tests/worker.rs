//! The engine in a process of its own: one that does not answer is ended by its process id and
//! started again with the same audio, and the recording is kept when it cannot be recognised.
//! The test starts itself as the stand-in worker (`COMMONTY_TEST_WORKER`), which hangs or exits
//! when the test says so, so a real process is really ended.
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use commonty_voice_run::worker::{serve, Init, Worker, NOT_ANSWERING};
use commonty_voice_run::{Capture, Context, Engines, Finished, Kind, Recorder, Sink, Source};
use std::path::Path;
use std::process::Command;
use std::sync::Arc;
use std::time::Duration;

/// The stand-in: answers "heard N" for N samples, except as the environment says.
struct Stand;

impl Backend for Stand {
    fn describe(&self) -> Described {
        Described { engine: "stand".into(), version: String::new(), model: None, slots: 1, context: 0 }
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), Error> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let Job::Transcribe { pcm, .. } = job else { return Err(Error::Unsupported("chat")) };
        if let Ok(file) = std::env::var("COMMONTY_TEST_COUNT") {
            // every run, in whatever process, adds a byte; the first `COMMONTY_TEST_BAD` runs go wrong
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&file).unwrap();
            f.write_all(b"x").unwrap();
            let runs = std::fs::metadata(&file).unwrap().len();
            let bad: u64 = std::env::var("COMMONTY_TEST_BAD").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
            if runs <= bad {
                match std::env::var("COMMONTY_TEST_HOW").as_deref() {
                    Ok("exit") => std::process::exit(9),
                    Ok("fail") => return Err(Error::Engine("the model refused".into())),
                    _ => loop {
                        std::thread::sleep(Duration::from_secs(3600));
                    },
                }
            }
        }
        // the first event goes out before the hang could come: nothing of it may reach the caller twice
        assert!(pcm.iter().all(|s| s.is_finite()));
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("heard {}", pcm.len()), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), Error> {
        Ok(())
    }
}

fn command(count: &Path, bad: u64, how: &str) -> Arc<dyn Fn() -> Command + Send + Sync> {
    let (count, how) = (count.to_path_buf(), how.to_string());
    Arc::new(move || {
        let mut c = Command::new(std::env::current_exe().unwrap());
        c.env("COMMONTY_TEST_WORKER", "1").env("COMMONTY_TEST_COUNT", &count).env("COMMONTY_TEST_BAD", bad.to_string()).env("COMMONTY_TEST_HOW", &how);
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

fn an_answering_worker_gives_what_the_model_said() {
    let w = worker(&fresh("ok"), 0, "hang");
    assert_eq!(heard(&w, 16_000).unwrap(), ["heard 16000"]);
    assert_eq!(heard(&w, 8_000).unwrap(), ["heard 8000"], "the same process takes the next");
    assert!(w.ended().is_empty());
    w.unload();
    assert!(w.pid().is_none());
}

fn a_worker_that_hangs_is_ended_by_its_pid_and_started_again_with_the_same_audio() {
    let count = fresh("hang");
    let w = worker(&count, 1, "hang");
    // the first process hangs on this request
    let t = std::time::Instant::now();
    let texts = heard(&w, 16_000).unwrap();
    assert_eq!(texts, ["heard 16000"], "the same audio, whole, once");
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

fn a_worker_that_dies_is_started_again() {
    let w = worker(&fresh("exit"), 1, "exit");
    assert_eq!(heard(&w, 4000).unwrap(), ["heard 4000"]);
    assert_eq!(w.ended().len(), 1);
}

fn a_model_that_says_no_is_not_asked_again_on_a_new_process() {
    let count = fresh("fail");
    let w = worker(&count, 1, "fail");
    let e = heard(&w, 4000).unwrap_err().to_string();
    assert!(e.contains("the model refused"), "{e}");
    assert!(w.ended().is_empty(), "nothing hung, nothing ended");
    assert_eq!(std::fs::metadata(&count).unwrap().len(), 1, "it was asked once");
}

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

fn the_recording_is_kept_when_the_engine_cannot_answer_and_tried_again_on_request() {
    let count = fresh("kept");
    // the first two processes hang (one request, two tries); the third answers
    let w = Arc::new(worker(&count, 2, "hang"));
    let engines = Engines { ears: w.clone(), brain: None, vad: None };
    let r = Recorder::with_engines(Arc::new(Script(vec![0.5; 16_000])), engines);
    let (a, d, v) = (Account { clean_up: false, ..Account::default() }, Device { languages: vec!["en".into()], ..Device::default() }, Vocabulary::default());
    let ctx = Context { account: &a, device: &d, vocab: &v, device_name: "t", app: Some("Firefox"), id: "r1", title: "t", now: 1, notes: &[] };
    r.start(Kind::Dictation, None).unwrap();
    let e = r.stop(Path::new("/nonexistent"), &ctx).err().expect("it could not be recognised");
    assert!(e.contains(NOT_ANSWERING), "{e}");
    assert!(r.has_kept(), "the recording is kept in memory");
    assert_eq!(w.ended().len(), 2);
    let Finished::Dictation(done) = r.retry(Path::new("/nonexistent"), &ctx).unwrap() else { panic!("not a dictation") };
    assert_eq!(done.outcome.text, "heard 16000", "the whole recording, as it was");
    assert!(!r.has_kept(), "and gone once it is recognised");
    // a recording kept is thrown away by a cancel and by the next one
    let w2 = Arc::new(worker(&fresh("kept2"), 99, "hang"));
    let r2 = Recorder::with_engines(Arc::new(Script(vec![0.5; 8000])), Engines { ears: w2, brain: None, vad: None });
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

fn main() {
    if std::env::var_os("COMMONTY_TEST_WORKER").is_some() {
        std::process::exit(serve(std::io::stdin().lock(), std::io::stdout().lock(), |_| Ok(Arc::new(Stand) as Arc<dyn Backend>)));
    }
    let tests: &[(&str, fn())] = &[
        ("an_answering_worker_gives_what_the_model_said", an_answering_worker_gives_what_the_model_said),
        ("a_worker_that_hangs_is_ended_by_its_pid_and_started_again_with_the_same_audio", a_worker_that_hangs_is_ended_by_its_pid_and_started_again_with_the_same_audio),
        ("a_worker_that_dies_is_started_again", a_worker_that_dies_is_started_again),
        ("a_model_that_says_no_is_not_asked_again_on_a_new_process", a_model_that_says_no_is_not_asked_again_on_a_new_process),
        ("a_worker_that_never_answers_is_given_up_after_two_tries", a_worker_that_never_answers_is_given_up_after_two_tries),
        ("the_recording_is_kept_when_the_engine_cannot_answer_and_tried_again_on_request", the_recording_is_kept_when_the_engine_cannot_answer_and_tried_again_on_request),
    ];
    let mut failed = 0;
    for (name, f) in tests {
        let r = std::panic::catch_unwind(f);
        println!("test {name} ... {}", if r.is_ok() { "ok" } else { "FAILED" });
        if r.is_err() {
            failed += 1;
        }
    }
    println!("\ntest result: {}. {} passed; {failed} failed", if failed == 0 { "ok" } else { "FAILED" }, tests.len() - failed);
    std::process::exit(i32::from(failed != 0));
}

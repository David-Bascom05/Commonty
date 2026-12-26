//! A stand-in for the engine's process, for the tests of `worker` (tests/worker.rs): it answers "heard N" for
//! N samples, and goes wrong as the environment says (it hangs, exits or refuses for the first runs), so a real
//! process is really ended and started again. It loads no model.
use commonty_ai_runtime::backend::{Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec};
use commonty_voice_run::worker::serve;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::time::Duration;

/// The stand-in: answers "heard N" for N samples, except as the environment says.
#[derive(Default)]
struct Stand {
    stop: AtomicBool,
    cleared: AtomicUsize,
}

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
        // a job as long as the test says, which can be ended in the middle
        let slow = std::env::var("COMMONTY_TEST_SLOW_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let begun = std::time::Instant::now();
        while pcm.len() > 16_000 && begun.elapsed() < Duration::from_millis(slow) {
            if self.stop.load(SeqCst) {
                return Ok(Done { usage: Default::default(), finish: Finish::Stopped });
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        // the first event goes out before the hang could come: nothing of it may reach the caller twice
        assert!(pcm.iter().all(|s| s.is_finite()));
        let cpu = if std::env::var_os("COMMONTY_ENGINE_CPU").is_some() { " on the processor" } else { "" };
        out(Event::Segment { start: 0.0, end: 1.0, text: format!("heard {}{cpu}{}", pcm.len(), if self.cleared.load(SeqCst) > 0 { ", cleared" } else { "" }), lang: Some("en".into()) });
        Ok(Done { usage: Default::default(), finish: Finish::Stop })
    }
    fn clear(&self, _: u32) -> Result<(), Error> {
        self.cleared.fetch_add(1, SeqCst);
        Ok(())
    }
    fn stopping(&self, on: bool) -> bool {
        self.stop.store(on, SeqCst);
        true
    }
}


fn main() {
    std::process::exit(serve(std::io::stdin(), std::io::stdout().lock(), |_| Ok(Arc::new(Stand::default()) as Arc<dyn Backend>)));
}

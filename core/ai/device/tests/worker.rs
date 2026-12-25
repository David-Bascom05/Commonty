//! The engine's process, for real: this test's own program started again as
//! the engine, with the small pinned model.
use commonty_ai_device::worker::{serve_to, Worker};
use commonty_ai_runtime::backend::{Event, Finish, Flow, Job, Limits, Message, Role};
use std::sync::Arc;
use std::time::{Duration, Instant};
#[path = "../../engine/tests/common/mod.rs"]
mod common;
use common::{alone, as_engine, chat_model, engine_out, CHAT_SHA};

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(serve_to(&mut out));
    }
}

fn count(most: u32) -> Job {
    Job::Generate { messages: vec![Message::text(Role::User, "Count from one to one hundred in words.")], tools: vec![], limits: Limits { max_output: most, ..Limits::default() }, slot: Some(0) }
}

fn worker() -> Worker {
    Worker::new(Arc::new(as_engine))
}

#[test]
fn words_come_as_they_are_written_and_stop_ends_them() {
    let _one = alone();
    let w = worker();
    assert!(!w.running());
    assert!(w.hardware().unwrap().ram > 1 << 30);
    w.load(CHAT_SHA, &chat_model(), false).unwrap();
    let (mut first, mut n) = (None, 0);
    let began = Instant::now();
    let d = w.run(&count(120), &mut |e| {
        if matches!(e, Event::Text { text } if !text.is_empty()) {
            first.get_or_insert_with(|| began.elapsed());
            n += 1;
        }
        Flow::Go
    }).unwrap();
    assert!(n > 20 && d.usage.output >= n);
    assert!(first.unwrap() * 3 < began.elapsed(), "the first word came long before the last: {first:?} of {:?}", began.elapsed());
    let mut seen = 0;
    let d = w.run(&count(4000), &mut |_| { seen += 1; if seen < 5 { Flow::Go } else { Flow::Stop } }).unwrap();
    assert_eq!((seen, d.finish), (5, Finish::Stopped));
    // Stop was that answer's alone
    assert_eq!(w.run(&count(8), &mut |_| Flow::Go).unwrap().finish, Finish::Length);
}

#[test]
fn ended_in_the_middle_it_fails_at_once_and_the_next_starts_another() {
    let _one = alone();
    let w = Arc::new(worker());
    w.load(CHAT_SHA, &chat_model(), false).unwrap();
    let w2 = w.clone();
    let mut ended = None;
    let r = w.run(&count(4000), &mut |_| {
        if ended.is_none() {
            w2.end();
            ended = Some(Instant::now());
        }
        Flow::Go
    });
    assert!(r.is_err());
    assert!(ended.unwrap().elapsed() < Duration::from_secs(5));
    assert!(!w.running());
    // no words go to an engine that was ended since its model was loaded
    let mut said = 0;
    assert!(w.run(&count(4), &mut |_| { said += 1; Flow::Go }).is_err());
    assert_eq!((said, w.running()), (0, false));
    w.load(CHAT_SHA, &chat_model(), false).unwrap();
    assert!(w.run(&count(4), &mut |_| Flow::Go).is_ok());
}

#[test]
fn a_model_that_cannot_be_opened_is_said_and_nothing_is_left_running() {
    let _one = alone();
    let w = worker();
    let bad = std::env::temp_dir().join(format!("not-a-model-{}", std::process::id()));
    std::fs::write(&bad, b"GGUF, it says").unwrap();
    assert!(w.load("x", &bad, false).is_err());
    std::fs::remove_file(&bad).unwrap();
    assert!(!w.running());
}

/// A crash while a chat is in its memory: no file of it, whatever the system asks for
#[cfg(target_os = "linux")]
#[test]
fn a_crash_of_the_engine_writes_no_file() {
    use std::io::{BufRead, BufReader};
    use std::os::unix::process::ExitStatusExt;
    let _one = alone();
    let mut c = as_engine();
    let mut p = c.stdin(std::process::Stdio::piped()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::null()).spawn().unwrap();
    // it answers: it is past its start
    use std::io::Write;
    writeln!(p.stdin.as_mut().unwrap(), "\"Hardware\"").unwrap();
    let mut line = String::new();
    BufReader::new(p.stdout.as_mut().unwrap()).read_line(&mut line).unwrap();
    assert!(!line.is_empty());
    let limits = std::fs::read_to_string(format!("/proc/{}/limits", p.id())).unwrap();
    let core: Vec<&str> = limits.lines().find(|l| l.starts_with("Max core file size")).unwrap().split_whitespace().skip(4).take(2).collect();
    assert_eq!(core, ["0", "0"]);
    assert!(std::process::Command::new("sh").args(["-c", &format!("kill -ABRT {}", p.id())]).status().unwrap().success());
    let ended = p.wait().unwrap();
    assert_eq!((ended.signal(), ended.core_dumped()), (Some(6), false));
}

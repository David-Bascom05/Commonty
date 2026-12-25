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
    Job::Generate { messages: vec![Message::text(Role::User, "Count from one to one hundred in words.")], tools: vec![], limits: Limits { max_output: most, ..Limits::default() }, slot: Some(0), shape: None, start: false }
}

fn worker() -> Worker {
    Worker::new(Arc::new(as_engine))
}

#[test]
fn words_come_as_they_are_written_and_stop_ends_them() {
    let _one = alone();
    let w = worker();
    assert!(!w.running());
    assert!(w.turn().hardware().unwrap().ram > 1 << 30);
    w.turn().load(CHAT_SHA, &chat_model(), false).unwrap();
    let (mut first, mut n) = (None, 0);
    let began = Instant::now();
    let d = w.turn().run(&count(120), &mut |e| {
        if matches!(e, Event::Text { text } if !text.is_empty()) {
            first.get_or_insert_with(|| began.elapsed());
            n += 1;
        }
        Flow::Go
    }).unwrap();
    assert!(n > 20 && d.usage.output >= n);
    assert!(first.unwrap() * 3 < began.elapsed(), "the first word came long before the last: {first:?} of {:?}", began.elapsed());
    let mut seen = 0;
    let d = w.turn().run(&count(4000), &mut |_| { seen += 1; if seen < 5 { Flow::Go } else { Flow::Stop } }).unwrap();
    assert_eq!((seen, d.finish), (5, Finish::Stopped));
    // Stop was that answer's alone
    assert_eq!(w.turn().run(&count(8), &mut |_| Flow::Go).unwrap().finish, Finish::Length);
}

#[test]
fn ended_in_the_middle_it_fails_at_once_and_the_next_starts_another() {
    let _one = alone();
    let w = Arc::new(worker());
    w.turn().load(CHAT_SHA, &chat_model(), false).unwrap();
    let w2 = w.clone();
    let mut ended = None;
    let r = w.turn().run(&count(4000), &mut |_| {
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
    assert!(w.turn().run(&count(4), &mut |_| { said += 1; Flow::Go }).is_err());
    assert_eq!((said, w.running()), (0, false));
    w.turn().load(CHAT_SHA, &chat_model(), false).unwrap();
    assert!(w.turn().run(&count(4), &mut |_| Flow::Go).is_ok());
}

#[test]
fn what_was_read_of_a_start_outlives_its_process_and_nothing_else_does() {
    let _one = alone();
    let w = worker();
    let ask = |start: bool, w: &Worker| {
        let system = format!("Answer with one word. {}", "A fact: grass is green and the sky is blue. ".repeat(40));
        let job = Job::Generate { messages: vec![Message::text(Role::System, &system), Message::text(Role::User, "What colour is grass?")], tools: vec![], limits: Limits { max_output: 6, temperature: Some(0.0), ..Limits::default() }, slot: None, shape: None, start };
        let (mut text, mut looked) = (String::new(), 0);
        w.turn().load(CHAT_SHA, &chat_model(), false).unwrap();
        w.turn().run(&job, &mut |e| {
            if let Event::Text { text: t } = e {
                looked += u32::from(t.is_empty() && text.is_empty());
                text += &t;
            }
            Flow::Go
        }).unwrap();
        (text, looked)
    };
    // each stretch of the question is asked about before it is read
    let (first, whole) = ask(true, &w);
    assert!(whole > 3, "{whole}");
    w.end();
    assert_eq!(ask(true, &w), (first.clone(), 1), "only the question was read");
    w.end();
    w.forget_start();
    // read whole again, and as no start was asked for none is kept
    for _ in 0..2 {
        let (text, looked) = ask(false, &w);
        assert_eq!(text, first);
        assert!(looked > 3, "{looked}");
        w.end();
    }
}

#[test]
fn a_model_that_cannot_be_opened_is_said_and_nothing_is_left_running() {
    let _one = alone();
    let w = worker();
    let bad = std::env::temp_dir().join(format!("not-a-model-{}", std::process::id()));
    std::fs::write(&bad, b"GGUF, it says").unwrap();
    assert!(w.turn().load("x", &bad, false).is_err());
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
    // `wait` closes its input, at which it ends by itself: held open, so only the crash ends it
    let open = p.stdin.take();
    let ended = p.wait().unwrap();
    drop(open);
    assert_eq!((ended.signal(), ended.core_dumped()), (Some(6), false));
}

/// A lock that came first, or came as it was starting, finds no process to
/// end: what was asked before it starts none after it, however late it comes
#[test]
fn what_was_asked_before_an_end_starts_no_engine_after_it() {
    let _one = alone();
    let w = Worker::new(std::sync::Arc::new(as_engine));
    let late = w.turn();
    w.end();
    assert!(late.hardware().is_err() && !w.running());
    // the next one does, and the late one neither uses nor ends it
    w.turn().hardware().unwrap();
    assert!(late.hardware().is_err() && w.running());
    w.turn().hardware().unwrap();
    // an end in the very moment it starts
    let starting = std::sync::Arc::new(std::sync::OnceLock::<std::sync::Arc<Worker>>::new());
    let of = starting.clone();
    let w = std::sync::Arc::new(Worker::new(std::sync::Arc::new(move || {
        of.get().unwrap().end();
        as_engine()
    })));
    let _ = starting.set(w.clone());
    assert!(w.turn().hardware().is_err() && !w.running());
}

//! The box's two services over their sockets, with the real engine and the
//! small pinned test model.
#![cfg(unix)]
#[path = "../../engine/tests/common/mod.rs"]
mod common;

use common::{as_engine, chat_model, engine_out, CHAT_SHA, CHAT_URL};
use commonty_ai_box::answer::Answers;
use commonty_ai_box::files::Files;
use commonty_ai_box::socket;
use commonty_ai_device::models::{Model, INSTEAD};
use commonty_ai_device::worker::{self, Worker};
use commonty_ai_runtime::fetch::{Fetch, FromFn};
use commonty_ai_runtime::list::ModelFile;
use commonty_ai_runtime::store::Store;
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

const COUNT: &str = "Count from one to one hundred in words.";
static ROOM: AtomicU64 = AtomicU64::new(0);

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

fn small() -> Model {
    INSTEAD
        .get_or_init(|| {
            vec![Model {
                id: "small", name: "Small", licence: "Apache-2.0", rank: 1, temperature: 0.0, top_p: 1.0, gpu_memory: 0, ram: 800,
                file: ModelFile { quant: "Q8_0".into(), url: CHAT_URL.into(), sha256: CHAT_SHA.into(), size: std::fs::metadata(chat_model()).unwrap().len(), projector: None },
            }]
        })[0]
        .clone()
}

/// The answering service, its model there
fn answering(dir: &Path, idle: Duration) -> Arc<Answers> {
    ROOM.store(1000, Ordering::SeqCst);
    let m = small();
    Store::new(&dir.join("models")).unwrap().receive(&m.file, &mut &std::fs::read(chat_model()).unwrap()[..], &mut |_| ()).unwrap();
    let a = Answers::new(Worker::new(Arc::new(as_engine)), &dir.join("models"), || ROOM.load(Ordering::SeqCst), idle).unwrap();
    let (l, b) = (UnixListener::bind(dir.join("answer")).unwrap(), a.clone());
    std::thread::spawn(move || socket::serve(l, move |ask, asker| b.answer(ask, asker)));
    a
}

fn asked(at: &Path, ask: &Value) -> BufReader<UnixStream> {
    let mut c = UnixStream::connect(at).unwrap();
    c.set_read_timeout(Some(Duration::from_secs(60))).unwrap();
    c.write_all(ask.to_string().as_bytes()).unwrap();
    c.shutdown(std::net::Shutdown::Write).unwrap();
    BufReader::new(c)
}

fn next(r: &mut impl BufRead) -> Option<Value> {
    let mut l = String::new();
    r.read_line(&mut l).unwrap();
    (!l.is_empty()).then(|| serde_json::from_str(&l).unwrap())
}

/// Every line but the signs of life
fn all(mut r: impl BufRead) -> Vec<Value> {
    std::iter::from_fn(|| next(&mut r)).filter(|l| l["type"] != "alive").collect()
}

fn words(lines: &[Value]) -> String {
    lines.iter().filter_map(|l| l["text"].as_str()).collect()
}

fn chat(turns: &[&str], most: u32) -> Value {
    let role = |i| if i % 2 == 0 { "user" } else { "assistant" };
    json!({ "do": "answer", "most": most, "messages": turns.iter().enumerate().map(|(i, t)| json!({ "role": role(i), "text": t })).collect::<Vec<_>>() })
}

fn until(what: &str, mut f: impl FnMut() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(60), "not in time: {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn listing(dir: &Path) -> Vec<String> {
    let mut l: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
    l.sort();
    l
}

#[test]
fn a_chat_is_answered_as_it_is_written_and_the_model_is_let_go_after_a_while() {
    let (_one, dir) = (common::alone(), tempfile::tempdir().unwrap());
    let a = answering(dir.path(), Duration::from_secs(2));
    assert!(!a.loaded(), "loaded before it is asked");
    let before = listing(&dir.path().join("models"));
    let first = all(asked(&dir.path().join("answer"), &chat(&[COUNT], 12)));
    assert!(first.iter().filter(|l| l["type"] == "text").count() > 3, "{first:?}");
    let done = first.last().unwrap();
    assert_eq!((done["type"].as_str(), done["model"]["sha256"].as_str(), done["output"].as_u64()), (Some("done"), Some(CHAT_SHA), Some(12)));
    // its next message is answered by the same process
    assert!(a.loaded());
    let second = all(asked(&dir.path().join("answer"), &chat(&[COUNT, &words(&first), "Go on."], 4)));
    assert_eq!(second.last().unwrap()["type"], "done", "{second:?}");
    until("let go", || !a.loaded());
    assert_eq!(listing(&dir.path().join("models")), before, "something was written");
    // and loaded again when it is asked again
    assert_eq!(all(asked(&dir.path().join("answer"), &chat(&[COUNT], 2))).last().unwrap()["type"], "done");
}

#[test]
fn what_else_the_box_does_comes_first() {
    let (_one, dir) = (common::alone(), tempfile::tempdir().unwrap());
    let a = answering(dir.path(), Duration::from_secs(60));
    let at = dir.path().join("answer");
    ROOM.store(799, Ordering::SeqCst);
    let l = all(asked(&at, &chat(&[COUNT], 4)));
    assert!(l[0]["error"].as_str().unwrap().contains("memory") && !a.loaded(), "{l:?}");
    ROOM.store(1000, Ordering::SeqCst);
    // in the middle of an answer too
    let mut r = asked(&at, &chat(&[COUNT], 4000));
    until("its first word", || next(&mut r).unwrap()["type"] == "text");
    ROOM.store(50, Ordering::SeqCst);
    let rest = all(r);
    assert!(rest.last().unwrap()["error"].as_str().unwrap().contains("memory"), "{rest:?}");
    assert!(!a.loaded());
}

#[test]
fn asks_wait_in_turn_and_one_whose_device_is_gone_is_stopped() {
    let (_one, dir) = (common::alone(), tempfile::tempdir().unwrap());
    let _a = answering(dir.path(), Duration::from_secs(60));
    let at = dir.path().join("answer");
    let mut r = asked(&at, &chat(&[COUNT], 16_000));
    until("its first word", || next(&mut r).unwrap()["type"] == "text");
    let mut waits = asked(&at, &chat(&["Hello"], 4));
    assert_eq!(next(&mut waits).unwrap(), json!({ "type": "wait", "before": 1 }));
    drop(r);
    assert_eq!(all(waits).last().unwrap()["type"], "done");
    let bad = all(asked(&at, &json!({ "do": "answer", "messages": [], "class": "owner" })));
    assert_eq!(bad[0]["type"], "error");
}

/// The file in parts: `cut` bytes, then the connection is lost
struct Cut(Vec<u8>, AtomicU64);
impl Fetch for Cut {
    fn open(&self, _: &str, from: u64) -> std::io::Result<Box<dyn Read + Send>> {
        let rest = &self.0[from as usize..];
        if self.1.fetch_add(1, Ordering::SeqCst) == 0 {
            struct Lost;
            impl Read for Lost {
                fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
                    Err(std::io::Error::other("lost"))
                }
            }
            return Ok(Box::new(std::io::Cursor::new(rest[..rest.len() / 2].to_vec()).chain(Lost)));
        }
        Ok(Box::new(std::io::Cursor::new(rest.to_vec())))
    }
}

fn fetching(dir: &Path, name: &str, source: Arc<dyn Fetch>, again: Duration) {
    leaving(dir, name, source, again, 0);
}

fn leaving(dir: &Path, name: &str, source: Arc<dyn Fetch>, again: Duration, left: u64) {
    let f = Files::new(&dir.join("models"), Some(small()), source, again, left).unwrap();
    let l = UnixListener::bind(dir.join(name)).unwrap();
    std::thread::spawn(move || socket::serve(l, move |ask, asker| f.answer(ask, asker)));
}

fn file(dir: &Path, name: &str, what: &str) -> Value {
    all(asked(&dir.join(name), &json!({ "do": what })))[0].clone()
}

#[test]
fn the_model_comes_whole_over_a_lost_connection_and_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let bytes = std::fs::read(chat_model()).unwrap();
    let source = Arc::new(Cut(bytes.clone(), AtomicU64::new(0)));
    // lost half way, and this service does not try again for an hour
    fetching(d, "one", source.clone(), Duration::from_secs(3600));
    let s = file(d, "one", "state");
    assert_eq!((s["model"]["id"].as_str(), s["model"]["got"].as_u64(), s["getting"].as_bool()), (Some("small"), Some(0), Some(false)));
    assert_eq!(file(d, "one", "get")["type"], "state");
    until("half of it", || file(d, "one", "state")["model"]["got"] == bytes.len() as u64 / 2);
    let s = file(d, "one", "state");
    assert_eq!((s["getting"].as_bool(), s["model"]["ready"].as_bool()), (Some(true), Some(false)));
    // the next service goes on with it by itself
    fetching(d, "two", source, Duration::from_millis(50));
    until("all of it", || file(d, "two", "state")["model"]["ready"] == true);
    until("no more is wanted", || !d.join("models/.wanted").exists());
    let s = file(d, "two", "remove");
    assert_eq!((s["model"]["ready"].as_bool(), s["model"]["got"].as_u64()), (Some(false), Some(0)));
}

#[test]
fn members_files_keep_their_space() {
    let dir = tempfile::tempdir().unwrap();
    leaving(dir.path(), "files", Arc::new(FromFn(|_: &str| panic!("asked for"))), Duration::from_millis(50), 1 << 60);
    assert!(file(dir.path(), "files", "get")["error"].as_str().unwrap().contains("space"));
    assert_eq!(listing(&dir.path().join("models")), Vec::<String>::new());
}

#[test]
fn a_file_that_is_not_the_pinned_one_is_refused_and_a_chat_is_not_read_here() {
    let dir = tempfile::tempdir().unwrap();
    let d = dir.path();
    let size = small().file.size as usize;
    fetching(d, "files", Arc::new(FromFn(move |_: &str| Ok(vec![0u8; size]))), Duration::from_millis(50));
    file(d, "files", "get");
    until("refused", || file(d, "files", "state")["error"].as_str().is_some_and(|e| e.contains("not the one")));
    assert_eq!(file(d, "files", "state")["model"]["ready"], false);
    assert!(all(asked(&d.join("files"), &chat(&["Hello"], 4)))[0]["error"].as_str().unwrap().contains("not something"));
}

//! A model's download, as the window asks for it: one whose every byte came
//! is finished with nothing asked of the network, a disk with no room for it
//! is said before it begins, and what came of one can be removed.
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/engine/tests/common/mod.rs"]
mod common;

use common::{as_engine, engine_out, sha_hex};
use commonty_ai_device::models::{Model, INSTEAD};
use commonty_ai_device::worker;
use commonty_ai_runtime::list::ModelFile;
use commonty_app_ai::handle;
use commonty_app_device::device::Device;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::PathBuf;
use std::sync::{MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Not a test by itself: the engine's process of the others
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

const BYTES: &[u8] = &[7; 100_000];

/// Where the models' addresses lead: it answers nobody
fn server() -> &'static TcpListener {
    static S: OnceLock<TcpListener> = OnceLock::new();
    S.get_or_init(|| TcpListener::bind("127.0.0.1:0").unwrap())
}

struct Here {
    d: Device,
    dir: tempfile::TempDir,
    _one: MutexGuard<'static, ()>,
}

fn here() -> Here {
    let one = common::alone();
    INSTEAD.get_or_init(|| {
        let _ = worker::INSTEAD.set(std::sync::Arc::new(as_engine));
        commonty_app_ai::register();
        let url = format!("https://{}/model", server().local_addr().unwrap());
        let model = |id, sha256: String, size| Model {
            id, name: id, licence: "Apache-2.0", rank: 1, temperature: 0.0, top_p: 1.0, gpu_memory: 0, ram: 0,
            file: ModelFile { quant: "t".into(), url: url.clone(), sha256, size, projector: None },
        };
        // larger than any disk
        vec![model("small", sha_hex(BYTES), BYTES.len() as u64), model("huge", "ab".repeat(32), 1 << 60)]
    });
    let dir = tempfile::tempdir().unwrap();
    let d = alone(dir.path());
    d.unlock(Some(PIN)).unwrap();
    std::fs::create_dir_all(dir.path().join("models")).unwrap();
    Here { d, dir, _one: one }
}

impl Here {
    fn ask(&self, a: Value) -> Result<Value, String> {
        handle(&self.d, &a)
    }
    fn local(&self) -> Value {
        self.ask(json!({ "do": "state" })).unwrap()["local"].clone()
    }
    fn model(&self, id: &str) -> Value {
        self.local()["models"].as_array().unwrap().iter().find(|m| m["id"] == id).unwrap().clone()
    }
    fn part(&self) -> PathBuf {
        self.dir.path().join(format!("models/.partial-{}", sha_hex(BYTES)))
    }
    fn until(&self, what: &str, f: impl Fn() -> bool) {
        let began = Instant::now();
        while !f() {
            assert!(began.elapsed() < Duration::from_secs(90), "not in time: {what}: {}", self.local());
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[test]
fn a_download_whose_every_byte_came_is_finished_without_the_network() {
    let h = here();
    // the app ended after the last byte, before the file had its name
    std::fs::write(h.part(), BYTES).unwrap();
    let m = h.model("small");
    assert_eq!((&m["got"], &m["ready"], &m["missing"]), (&json!(BYTES.len()), &json!(false), &json!(0)));
    h.ask(json!({ "do": "get", "model": "small" })).unwrap();
    h.until("the model at its name", || h.model("small")["ready"] == true);
    assert!(!h.part().exists());
}

#[test]
fn a_disk_with_no_room_is_said_with_how_much_before_anything_is_asked_for() {
    let h = here();
    assert_eq!(h.model("small")["missing"], 0);
    let missing = h.model("huge")["missing"].as_u64().unwrap();
    assert!(missing > 1 << 59, "{missing}");
    let e = h.ask(json!({ "do": "get", "model": "huge" })).unwrap_err();
    let gb = e.strip_suffix(" GB more free space is needed").unwrap_or_else(|| panic!("{e}"));
    assert!((gb.parse::<f64>().unwrap() * 1e9 / missing as f64 - 1.0).abs() < 0.01, "{e}, and {missing}");
    assert!(h.local()["getting"].is_null());
    assert_eq!(std::fs::read_dir(h.dir.path().join("models")).unwrap().count(), 0);
}

#[test]
fn a_paused_download_removed_gives_its_room_back() {
    let h = here();
    std::fs::write(h.part(), &BYTES[..60_000]).unwrap();
    assert_eq!(h.model("small")["got"], 60_000);
    h.ask(json!({ "do": "removeModel", "model": "small" })).unwrap();
    assert_eq!(h.model("small")["got"], 0);
    assert!(!h.part().exists());
}

#[test]
fn a_download_removed_while_it_runs_ends_and_leaves_nothing() {
    let h = here();
    std::fs::write(h.part(), &BYTES[..60_000]).unwrap();
    h.ask(json!({ "do": "get", "model": "small" })).unwrap();
    // asked for, and waiting for an answer
    let (asked, _) = server().accept().unwrap();
    h.ask(json!({ "do": "removeModel", "model": "small" })).unwrap();
    drop(asked);
    h.until("the download's end", || h.local()["getting"].is_null() && h.model("small")["got"] == 0);
    assert!(!h.part().exists());
}

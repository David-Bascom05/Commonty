//! The look at this computer's graphics card, which is made once a run (so a
//! file of its own): a lock ends the engine it started too, though nothing
//! was asked of a model.
#![cfg(target_os = "linux")]
#[path = "../../../core/ai/engine/tests/common/mod.rs"]
mod common;

use common::{as_engine, engine_out};
use commonty_ai_device::worker;
use commonty_app_ai::handle;
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

/// Not a test by itself: the engine's process of the other
#[test]
fn the_engine() {
    if let Some(mut out) = engine_out() {
        std::process::exit(worker::serve_to(&mut out));
    }
}

fn engines() -> usize {
    let me = std::process::id().to_string();
    let parent = |stat: String| stat.rsplit_once(") ").and_then(|x| x.1.split(' ').nth(1).map(String::from));
    std::fs::read_dir("/proc").unwrap().flatten().filter(|p| std::fs::read_to_string(p.path().join("stat")).ok().and_then(parent).as_deref() == Some(&me)).count()
}

#[test]
fn a_lock_after_only_the_page_was_opened_leaves_no_engine() {
    let _ = worker::INSTEAD.set(std::sync::Arc::new(as_engine));
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let began = Instant::now();
    while handle(&d, &json!({ "do": "state" })).unwrap()["local"]["looked"] != true {
        assert!(began.elapsed() < Duration::from_secs(90), "not looked in time");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(engines(), 1);
    d.lock(Why::Asked);
    let began = Instant::now();
    while engines() > 0 {
        assert!(began.elapsed() < Duration::from_secs(20), "an engine behind the lock");
        std::thread::sleep(Duration::from_millis(20));
    }
}

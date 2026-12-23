//! The walk's crash reports (crash.rs), made up: the setting, and a report
//! waiting when the walk says so
#[allow(unused_imports)]
use crate::services::prelude::*;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

static ON: AtomicBool = AtomicBool::new(false);
static ALWAYS: AtomicBool = AtomicBool::new(false);
static WAITING: AtomicUsize = AtomicUsize::new(0);

pub fn settings() -> (bool, bool) {
    (ON.load(Ordering::SeqCst), ALWAYS.load(Ordering::SeqCst))
}

pub fn waiting() -> usize {
    if ON.load(Ordering::SeqCst) && !ALWAYS.load(Ordering::SeqCst) { WAITING.load(Ordering::SeqCst) } else { 0 }
}

/// `walk-world`'s `crashWaiting`
pub fn world(v: &Value) {
    if let Some(n) = v["crashWaiting"].as_u64() {
        WAITING.store(n as usize, Ordering::SeqCst);
    }
}

/// `set_setting`'s crash switches; None for any other name
pub fn set(name: &str, value: &Value) -> Option<Result<Value, String>> {
    let on = value.as_bool();
    match name {
        "crashReports" => {
            ON.store(on?, Ordering::SeqCst);
            if on == Some(false) {
                ALWAYS.store(false, Ordering::SeqCst);
                WAITING.store(0, Ordering::SeqCst);
            }
        }
        "crashAlways" => ALWAYS.store(on? && ON.load(Ordering::SeqCst), Ordering::SeqCst),
        _ => return None,
    }
    Some(Ok(json!({ "crashReports": ON.load(Ordering::SeqCst), "crashAlways": ALWAYS.load(Ordering::SeqCst) })))
}

pub fn crash(action: &Value) -> Result<Value, String> {
    if !ON.load(Ordering::SeqCst) {
        return Ok(Value::Null);
    }
    let left = |n: usize| json!({ "left": n });
    match action["do"].as_str().unwrap_or_default() {
        "next" if waiting() > 0 => {
            let mut r = crate::crash::template();
            r.message = "index out of bounds: the len is 3 but the index is 5".into();
            r.at = "app/tauri/src/movies.rs:120:9".into();
            r.frames = vec!["+0x1a2b3c".into(), "+0x44f0".into()];
            Ok(json!({ "id": "w1", "report": commonty_app_core::crash::shown(&r), "left": waiting() }))
        }
        "next" => Ok(Value::Null),
        "send" | "discard" => {
            let n = WAITING.load(Ordering::SeqCst).saturating_sub(1);
            WAITING.store(n, Ordering::SeqCst);
            Ok(left(n))
        }
        "always" => {
            ALWAYS.store(true, Ordering::SeqCst);
            WAITING.store(0, Ordering::SeqCst);
            Ok(left(0))
        }
        other => Err(format!("no crash action {other:?}")),
    }
}

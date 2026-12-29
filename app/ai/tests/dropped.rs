//! Files dropped on the window (docs/design/ai.md, Files in a chat): the page takes them one by one, once, and
//! nothing of them is there after a lock.
#![cfg(unix)]
use commonty_app_ai::{files::dropped, handle};
use commonty_app_core::lock::Why;
use commonty_app_device::testing::{alone, PIN};
use serde_json::{json, Value};

#[test]
fn what_is_dropped_is_taken_once_and_is_gone_with_a_lock() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(&tmp.path().join("app"));
    d.unlock(Some(PIN)).unwrap();
    let file = tmp.path().join("wall.txt");
    std::fs::write(&file, "two metres").unwrap();
    let take = || handle(&d, &json!({ "do": "dropped" })).unwrap();
    assert_eq!(take(), Value::Null);
    dropped(&d, vec![file.clone(), tmp.path().to_path_buf(), file.clone()]);
    let wall = json!({ "name": "wall.txt", "data": "dHdvIG1ldHJlcw==" });
    assert_eq!(take(), wall);
    assert_eq!(take()["error"], "it is not a file");
    assert_eq!(take(), wall);
    assert_eq!(take(), Value::Null);
    dropped(&d, vec![file]);
    d.lock(Why::Asked);
    d.unlock(Some(PIN)).unwrap();
    assert_eq!(take(), Value::Null);
}

//! A chat goes to a space only once files can (docs/design/ai.md, Sharing a
//! chat). The sharing itself: app/tauri/src/e2e_every_device_lost/chats.rs
#![cfg(unix)]
use commonty_app_ai::handle;
use commonty_app_device::testing::{alone, space_writing, PIN};
use serde_json::json;

#[test]
fn a_chat_is_not_shared_before_files_can_go_into_a_space() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let ask = |what: &str| handle(&d, &json!({ "do": what, "chat": "c".repeat(32), "space": "a".repeat(64), "seen": "x" })).unwrap_err();
    for on in [false, true] {
        space_writing(&d, on);
        for what in ["shareSee", "share"] {
            // (with it on, the question goes on to the chat, which is not there)
            assert_eq!(ask(what).contains("cannot be shared with a space in this version"), !on, "{what}, {on}: {}", ask(what));
        }
    }
}

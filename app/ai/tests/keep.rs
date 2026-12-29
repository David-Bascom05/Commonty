//! An answer kept in Files (docs/design/ai.md, An answer beside the chat)
#![cfg(unix)]
use commonty_app_ai::handle;
use commonty_app_device::files::shown;
use commonty_app_device::testing::{alone, PIN};
use serde_json::json;
use std::time::{Duration, Instant};

#[test]
fn an_answer_is_kept_as_a_file_and_a_second_of_its_name_beside_it() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let names = || { let mut n: Vec<String> = shown(&d.read_copy().unwrap()).into_iter().map(|f| f.name).collect(); n.sort(); n };
    for (text, name) in [("# Trip\n\nPack", "Trip plan.md"), ("other", "Trip plan 2.md")] {
        assert_eq!(handle(&d, &json!({ "do": "keep", "name": "Trip: plan.md", "text": text })).unwrap()["name"], name);
        let end = Instant::now() + Duration::from_secs(20);
        while !names().iter().any(|n| n == name) {
            assert!(Instant::now() < end, "it never came into Files");
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    assert_eq!(names(), ["Trip plan 2.md", "Trip plan.md"]);
    assert!(handle(&d, &json!({ "do": "keep", "name": "a.md" })).is_err());
}

//! An answer kept in Files (docs/design/ai.md, An answer beside the chat)
#![cfg(unix)]
use commonty_app_ai::handle;
use commonty_app_device::files::shown;
use commonty_app_device::testing::{alone, PIN};
use serde_json::json;

#[test]
fn an_answer_is_kept_as_a_file_and_a_second_of_its_name_beside_it() {
    commonty_app_ai::register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    let names = || { let mut n: Vec<String> = shown(&d.read_copy().unwrap()).into_iter().map(|f| f.name).collect(); n.sort(); n };
    let read = |name: &str| String::from_utf8(d.file_whole(name, 1 << 20).unwrap()).unwrap();
    for (text, name) in [("# Trip\n\nPack", "Trip plan.md"), ("other", "Trip plan 2.md")] {
        assert_eq!(handle(&d, &json!({ "do": "keep", "name": "Trip: plan.md", "text": text })).unwrap()["name"], name);
        assert!(names().iter().any(|n| n == name), "it is said to be kept, and is not in Files");
        assert_eq!(read(name), text);
    }
    assert_eq!(names(), ["Trip plan 2.md", "Trip plan.md"]);
    assert!(handle(&d, &json!({ "do": "keep", "name": "a.md" })).is_err());
    // the name a renamed file had is free again, and that file stays as it is
    let rename = serde_json::from_value(json!({ "do": "rename", "name": "Trip plan.md", "to": "Summer.md" })).unwrap();
    d.files(&rename).unwrap();
    assert_eq!(handle(&d, &json!({ "do": "keep", "name": "Trip plan.md", "text": "third" })).unwrap()["name"], "Trip plan.md");
    assert_eq!((read("Trip plan.md"), read("Summer.md")), ("third".into(), "# Trip\n\nPack".into()));
}

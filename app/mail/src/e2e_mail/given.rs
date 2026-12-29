// What another app on the phone gave to be sent (shared_in.rs): its files
// become the draft's, once, and too much of them is said.
use super::*;
use commonty_app_device::shared_in;
use commonty_shared_take::picked::Picked;

#[test]
fn shared_files_become_a_drafts() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let file = |name: &str, len: u64| {
        let at = tmp.path().join(name);
        std::fs::File::create(&at).unwrap().set_len(len).unwrap();
        Picked::at(at)
    };
    let take = || ann.mail(&Mail::AttachShared { files: vec![] });
    shared_in::came(&json!({ "subject": "The roof" }), vec![file("a.jpg", 900), file("b.jpg", 10)]).unwrap();
    let kept = take().unwrap();
    assert_eq!(kept.as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap(), f["size"].as_u64().unwrap())).collect::<Vec<_>>(), [("a.jpg", 900), ("b.jpg", 10)]);
    assert_eq!(take().unwrap(), json!([]));
    shared_in::came(&json!({}), vec![file("film.mp4", 30 << 20)]).unwrap();
    assert_eq!(take().unwrap_err(), commonty_app_core::message::TOO_LARGE);
    // while locked nothing is taken, and it waits
    shared_in::came(&json!({}), vec![file("c.jpg", 5)]).unwrap();
    ann.lock(Why::Asked);
    assert!(take().is_err());
    ann.unlock(pin().map(|p| p.to_string()).as_deref()).unwrap();
    assert_eq!(take().unwrap().as_array().unwrap().len(), 1);
}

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
    let take = || ann.mail(&Mail::AttachShared { files: vec![], size: Default::default() });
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

#[test]
fn large_photos_go_in_the_size_chosen() {
    use commonty_app_core::commands::PhotoSize;
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let raw = crate::photos::tests::photo(3200, 2400, 1);
    assert!(raw.len() > 1_000_000 && raw.len() < 12 << 20, "{}", raw.len());
    let files = |v: Value| serde_json::from_value::<Vec<DraftFile>>(v).unwrap();
    let bytes = |f: &DraftFile| crate::drafts::attached(ann, std::slice::from_ref(f)).unwrap().remove(0).bytes;
    let sizes = |f: &[DraftFile]| ann.mail(&Mail::PhotoSizes { files: f.to_vec() }).unwrap();
    let to = |f: &[DraftFile], size| ann.mail(&Mail::PhotoSize { files: f.to_vec(), size });
    let note = files(ann.attach_files(&[], vec![("list.txt".into(), b"paint".to_vec())]).unwrap());
    assert_eq!(sizes(&note), Value::Null);

    // as it is, then medium, then back: byte for byte, though the camera's own
    // file is long gone; what is no photo is not touched
    let full = files(ann.attach_taken(&note, vec![("Photo.jpg".into(), raw.clone())], PhotoSize::Full).unwrap());
    let s = sizes(&full);
    assert_eq!((s["full"].as_u64().unwrap(), s["now"].as_str().unwrap(), s["fullFits"].as_bool().unwrap()), (raw.len() as u64, "full", true));
    assert!(s["small"].as_u64() < s["medium"].as_u64() && s["medium"].as_u64() < s["full"].as_u64());
    let id = "0123456789abcdef0123456789abcdef".to_string();
    let save = |files: &[DraftFile], on: Option<String>| {
        let text = DraftText { to: "bob".into(), files: files.to_vec(), ..DraftText::default() };
        ann.mail(&Mail::DraftSave { id: id.clone(), text, on }).unwrap()["stamp"].as_str().unwrap().to_string()
    };
    let stamp = save(&full, None);
    let medium = files(to(&full, PhotoSize::Medium).unwrap());
    assert_eq!((medium[0].clone(), medium[1].size), (note[0].clone(), s["medium"].as_u64().unwrap()));
    assert_eq!(sizes(&medium)["now"], "medium");
    // the draft on the disk names the whole one until it is saved again
    assert_eq!(bytes(&full[1]), raw);
    save(&medium, Some(stamp));
    ann.with_client_mut(|c| Ok(commonty_app_device::saves::folder(&ann.storage_dir()).give(c, true))).unwrap();
    assert!(!ann.file_exists(&format!("mail/drafts-files/{}", full[1].id)).unwrap(), "the size not chosen stays behind");
    assert_eq!(bytes(&files(to(&medium, PhotoSize::Full).unwrap())[1]), raw);

    // more than a mail holds as they are: made smaller at once, and said
    let many = tmp.path().join("many");
    std::fs::create_dir_all(&many).unwrap();
    let n = (25 << 20) / raw.len() + 1;
    let picked: Vec<_> = (0..n).map(|i| { let at = many.join(format!("{i}.jpg")); std::fs::write(&at, &raw).unwrap(); Picked::at(at) }).collect();
    let all = files(ann.attach_picked(&[], &picked, PhotoSize::Full).unwrap());
    let s = sizes(&all);
    assert_eq!((all.len(), s["now"].as_str().unwrap(), s["fullFits"].as_bool().unwrap()), (n, "medium", false));
    assert_eq!(to(&all, PhotoSize::Full).unwrap_err(), commonty_app_core::message::TOO_LARGE);
    // what the photos were is not known after a lock
    ann.lock(Why::Asked);
    ann.unlock(pin().map(|p| p.to_string()).as_deref()).unwrap();
    assert_eq!(sizes(&all), Value::Null);
}

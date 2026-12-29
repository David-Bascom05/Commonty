//! What Mail keeps on this device and cannot read now, or cannot open: said
//! to the person, never taken for "nothing there", never written over, and
//! when damaged set aside, never deleted. A folder where the file was stands
//! for a file that cannot be read now.
use super::*;
use std::path::PathBuf;

const ID: &str = "11111111111111111111111111111111";
const OTHER: &str = "22222222222222222222222222222222";

fn away(path: &Path) -> PathBuf {
    path.with_extension("away")
}

fn unreadable(path: &Path) {
    let had = path.exists();
    if had {
        std::fs::rename(path, away(path)).unwrap();
    }
    std::fs::create_dir_all(path).unwrap();
}

fn readable(path: &Path) {
    std::fs::remove_dir(path).unwrap();
    if away(path).exists() {
        std::fs::rename(away(path), path).unwrap();
    }
}

// the copy set aside beside `path`
fn aside(path: &Path) -> Option<Vec<u8>> {
    match std::fs::read(format!("{}.unreadable-1", path.display())) {
        Ok(b) => Some(b),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => panic!("{e}"),
    }
}

fn save(d: &Device, id: &str, body: &str, on: Option<&str>, files: Vec<DraftFile>) -> Result<Value, String> {
    let text = DraftText { to: "bob".into(), subject: body.into(), body: body.into(), files, ..DraftText::default() };
    d.mail(&Mail::DraftSave { id: id.into(), text, on: on.map(str::to_string) })
}

fn drafts(d: &Device) -> Vec<Value> {
    d.mail(&Mail::Drafts).unwrap().as_array().unwrap().clone()
}

// what the list says is wrong
fn problems(rows: &[Value]) -> String {
    rows.iter().filter_map(|r| r["problem"].as_str()).collect::<Vec<_>>().join("; ")
}

// the file core keeps of this draft, which waits
fn saved_file(d: &Device, id: &str) -> PathBuf {
    let name = blake3::hash(format!("mail/drafts/{id}").as_bytes()).to_hex();
    let at = d.storage_dir().join("saves").join(&name[..32]);
    assert!(at.is_file(), "{at:?}");
    at
}

#[test]
fn which_draft_was_open_is_not_forgotten_or_written_over() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let keep = |id: &str| ann.mail(&Mail::DraftKeepOpen { open: Some(json!({ "id": id })) });
    let at = ann.dir.join("mail-open.json");
    keep(ID).unwrap();

    unreadable(&at);
    assert!(ann.mail(&Mail::DraftLastOpen).unwrap_err().contains("cannot be read now"));
    assert!(keep(OTHER).unwrap_err().contains("cannot be read now"));
    assert!(ann.mail(&Mail::DraftKeepOpen { open: None }).is_err(), "nothing removed");
    readable(&at);
    assert_eq!(ann.mail(&Mail::DraftLastOpen).unwrap()["id"], ID);

    std::fs::write(&at, b"damaged").unwrap();
    assert!(ann.mail(&Mail::DraftLastOpen).unwrap_err().contains("set aside"));
    assert_eq!(aside(&at).unwrap(), b"damaged");
    assert_eq!(ann.mail(&Mail::DraftLastOpen).unwrap(), Value::Null);
}

#[test]
fn a_send_note_that_cannot_be_read_is_said_and_the_draft_kept() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let stamp = save(ann, ID, "maybe", None, vec![]).unwrap()["stamp"].as_str().unwrap().to_string();
    let at = ann.dir.join("mail-sending").join(ID);
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(&at, json!({ "stamp": stamp, "delivered": true }).to_string()).unwrap();

    unreadable(&at);
    let rows = drafts(ann);
    assert!(problems(&rows).contains("cannot be read now"), "{rows:?}");
    assert_eq!(rows.iter().find(|r| r["id"] == ID).unwrap()["maybeSent"], true);
    readable(&at);
    assert_eq!(drafts(ann), Vec::<Value>::new(), "sent, and finished once it reads");

    let stamp = save(ann, OTHER, "perhaps", None, vec![]).unwrap()["stamp"].as_str().unwrap().to_string();
    let at = ann.dir.join("mail-sending").join(OTHER);
    std::fs::write(&at, b"damaged").unwrap();
    let rows = drafts(ann);
    assert!(problems(&rows).contains("set aside"), "{rows:?}");
    assert_eq!(aside(&at).unwrap(), b"damaged");
    // still perhaps sent, at every later look
    let row = drafts(ann).into_iter().find(|r| r["id"] == OTHER).unwrap();
    assert_eq!(row["maybeSent"], true);
    assert_eq!(ann.mail(&Mail::DraftOpen { id: OTHER.into() }).unwrap()["stamp"], stamp.as_str());
}

#[test]
fn a_draft_that_cannot_be_read_now_is_said_and_not_written_over() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let stamp = save(ann, ID, "the only copy", None, vec![]).unwrap()["stamp"].as_str().unwrap().to_string();
    let at = saved_file(ann, ID);

    unreadable(&at);
    let rows = drafts(ann);
    assert!(problems(&rows).contains("cannot be read now"), "{rows:?}");
    assert!(save(ann, ID, "typed over it", Some(&stamp), vec![]).is_err());
    assert!(save(ann, ID, "typed over it", None, vec![]).is_err());
    assert!(ann.mail(&Mail::DraftOpen { id: ID.into() }).is_err());
    readable(&at);
    assert_eq!(ann.mail(&Mail::DraftOpen { id: ID.into() }).unwrap()["body"], "the only copy");
}

#[test]
fn a_damaged_draft_is_set_aside_and_said() {
    // damaged in its head, and in the sealed text
    for last_byte in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path());
        let (ann, _) = &w.member("ann");
        let stamp = save(ann, ID, "half written", None, vec![]).unwrap()["stamp"].as_str().unwrap().to_string();
        let at = saved_file(ann, ID);
        let mut damaged = std::fs::read(&at).unwrap();
        if last_byte {
            *damaged.last_mut().unwrap() ^= 1;
        } else {
            damaged = b"damaged".to_vec();
        }
        std::fs::write(&at, &damaged).unwrap();
        // found by a save: the words typed now are kept, and it is said
        let said = save(ann, ID, "typed since", Some(&stamp), vec![]).unwrap();
        let said = if said["warning"].is_string() { said["warning"].to_string() } else { problems(&drafts(ann)) };
        assert!(said.contains("set aside"), "{said}");
        assert_eq!(aside(&at).unwrap(), damaged, "kept as it was");
        assert_eq!(ann.mail(&Mail::DraftOpen { id: ID.into() }).unwrap()["body"], "typed since");
    }
}

#[test]
fn a_damaged_draft_nobody_has_open_is_said_by_the_list() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    save(ann, ID, "never sent to a box", None, vec![]).unwrap();
    let at = saved_file(ann, ID);
    std::fs::write(&at, b"damaged").unwrap();
    let rows = drafts(ann);
    assert!(problems(&rows).contains("set aside"), "{rows:?}");
    assert_eq!(aside(&at).unwrap(), b"damaged");
    assert!(!at.exists());
}

#[test]
fn what_is_pasted_is_attached_beside_what_there_was() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let paste = |files: &Value, name: &str, base64: &str| {
        let ask = json!({ "do": "attachPasted", "files": files, "pasted": [{ "name": name, "base64": base64 }] });
        ann.mail(&serde_json::from_value(ask).unwrap())
    };
    let one = paste(&json!([]), "../image.png", "c2hvdA==").unwrap();
    let two = paste(&one, "image.png", "c2hvdHM=").unwrap();
    let said: Vec<_> = two.as_array().unwrap().iter().map(|f| (f["mime"].as_str().unwrap(), f["size"].as_u64().unwrap())).collect();
    assert_eq!(said, [("image/png", 4), ("image/png", 5)]);
    assert!(!one[0]["name"].as_str().unwrap().contains('/'));
    assert!(paste(&one, "image.png", "no base64!").is_err());
}

#[test]
fn no_attached_file_goes_while_a_draft_cannot_be_read() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let file: DraftFile = serde_json::from_value(ann.attach_files(&[], vec![("a.txt".into(), b"kept".to_vec())]).unwrap()[0].clone()).unwrap();
    let stored = format!("mail/drafts-files/{}", file.id);
    save(ann, ID, "names it", None, vec![file.clone()]).unwrap();
    let at = saved_file(ann, ID);
    let stamp = save(ann, OTHER, "names it too", None, vec![file]).unwrap()["stamp"].as_str().unwrap().to_string();

    unreadable(&at);
    ann.mail(&Mail::DraftRemove { draft: DraftRef { id: OTHER.into(), stamp } }).unwrap();
    // (there, or still on its way into storage)
    assert!(crate::drafts::saves(ann).stamp(&stored).unwrap().is_some(), "the draft that cannot be read may name it");
}

#[test]
fn a_save_of_a_newer_format_is_left_where_it_is_and_said() {
    // a format, then a kind, this version does not know
    for (at_byte, byte) in [(7, b'2'), (8, 9)] {
        let tmp = tempfile::tempdir().unwrap();
        let w = world(tmp.path());
        let (ann, _) = &w.member("ann");
        let stamp = save(ann, ID, "written by a newer one", None, vec![]).unwrap()["stamp"].as_str().unwrap().to_string();
        let at = saved_file(ann, ID);
        let mut newer = std::fs::read(&at).unwrap();
        newer[at_byte] = byte;
        std::fs::write(&at, &newer).unwrap();
        let rows = drafts(ann);
        assert!(problems(&rows).contains("newer version"), "{rows:?}");
        assert!(save(ann, ID, "typed over it", Some(&stamp), vec![]).is_err());
        assert_eq!(std::fs::read(&at).unwrap(), newer, "where and as it was");
        assert!(aside(&at).is_none());
    }
}

// the list on this device, not one this version reads, and the device's own
// copy of it not to be written: a folder stands where it is written first
fn no_list(d: &Device) -> PathBuf {
    d.with_client_mut(|c| c.put(crate::mail::INDEX, b"not here yet").map(|_| ()).map_err(|e| e.to_string())).unwrap();
    let part = d.dir.join(format!("mail-list-{}.part", hex::encode(d.account_key().unwrap())));
    std::fs::create_dir(&part).unwrap();
    part
}

#[test]
fn a_sent_copy_that_cannot_be_listed_is_said() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (_bob, _) = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    let send = |subject: &str| ann.mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: subject.into(), body: "hello".into(), confirm: Default::default(), files: vec![], draft: None }).unwrap();
    let part = no_list(ann);
    let said = send("not listed");
    assert!(said["ok"] == true && said["notKept"].is_string(), "sent, and said to be missing from Sent: {said}");
    // held on this device once that can be written: nothing to say
    std::fs::remove_dir(&part).unwrap();
    assert_eq!(send("listed later"), json!({ "ok": true }));
}

#[test]
fn mail_taken_in_and_not_listed_is_taken_in_again() {
    let tmp = tempfile::tempdir().unwrap();
    let w = world(tmp.path());
    let (ann, _) = &w.member("ann");
    let (bob, bob_box) = &w.member("bob");
    pump(&w.svc, &w.mail, now());
    ann.mail(&Mail::Send { to: "bob".into(), cc: String::new(), bcc: String::new(), subject: "once".into(), body: "hello".into(), confirm: Default::default(), files: vec![], draft: None }).unwrap();
    bob.test_box_fetch(bob_box);
    let part = no_list(bob);
    assert_eq!(bob.take_in_mail().unwrap(), 0, "nothing new to show");
    std::fs::remove_dir(&part).unwrap();
    assert_eq!(bob.take_in_mail().unwrap(), 1);
    let l = list(bob, MailFilter::default());
    assert_eq!(l["entries"].as_array().unwrap().iter().filter(|e| e["subject"] == "once").count(), 1);
}

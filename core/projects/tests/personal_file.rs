//! The person's own file (notify.rs's PersonalFile), judged through its
//! interface alone, so whatever keeps it (a file on the disk now, Records
//! later) holds two rules: a file that could not be read is never taken as
//! empty and written over, and nothing is shown as saved before it is kept
use commonty_projects::local::LocalAccess;
use commonty_projects::model::*;
use commonty_projects::notify::PersonalFile;
use commonty_projects::store::Person;
use commonty_projects::Workspace;
use serde_json::json;
use std::sync::{Arc, Mutex};

const NOW: i64 = 1_766_200_000;

#[derive(Default)]
struct Disk {
    bytes: Option<Vec<u8>>,
    unreadable: bool,
    full: bool,
    writes: usize,
}

struct File(Arc<Mutex<Disk>>);

impl PersonalFile for File {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        let d = self.0.lock().unwrap();
        if d.unreadable {
            return Err("the file could not be read".into());
        }
        Ok(d.bytes.clone())
    }
    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        let mut d = self.0.lock().unwrap();
        if d.full {
            return Err("the disk is full".into());
        }
        d.bytes = Some(bytes);
        d.writes += 1;
        Ok(())
    }
}

fn ws(disk: &Arc<Mutex<Disk>>) -> Workspace {
    let acc = LocalAccess::with(vec![(Person { account: "ann".into(), name: "ann".into(), kind: Kind::Person }, Rung::Owner)]);
    let mut n = 0u64;
    let mut w = commonty_projects::in_memory_with("ann", "ann-d", acc, Box::new(move || {
        n += 1;
        format!("{n:032x}")
    }));
    w.personal_file = Box::new(File(disk.clone()));
    w
}

fn set_reach(w: &mut Workspace) -> Result<serde_json::Value, String> {
    w.handle(&json!({ "do": "setReach", "kind": "assigned", "reach": "off" }), NOW)
}

#[test]
fn a_file_that_could_not_be_read_is_not_written_over() {
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(b"their notes".to_vec()), unreadable: true, ..Default::default() }));
    let mut w = ws(&disk);
    assert!(w.load_personal().is_err());
    // a change now is refused, and the file is as it was
    assert!(set_reach(&mut w).is_err());
    let d = disk.lock().unwrap();
    assert_eq!(d.bytes.as_deref(), Some(&b"their notes"[..]));
    assert_eq!(d.writes, 0);
}

#[test]
fn a_file_of_a_newer_version_is_not_written_over_either() {
    let disk = Arc::new(Mutex::new(Disk { bytes: Some(br#"{"v":999}"#.to_vec()), ..Default::default() }));
    let mut w = ws(&disk);
    assert!(w.load_personal().is_err());
    assert!(set_reach(&mut w).is_err());
    assert_eq!(disk.lock().unwrap().bytes.as_deref(), Some(&br#"{"v":999}"#[..]));
}

#[test]
fn no_file_yet_is_empty_and_the_first_change_makes_it() {
    let disk = Arc::new(Mutex::new(Disk::default()));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    set_reach(&mut w).unwrap();
    assert_eq!(disk.lock().unwrap().writes, 1);
    // read back by a fresh workspace
    let mut again = ws(&disk);
    again.load_personal().unwrap();
    assert_eq!(again.handle(&json!({ "do": "notifySettings" }), NOW).unwrap(), w.handle(&json!({ "do": "notifySettings" }), NOW).unwrap());
}

#[test]
fn nothing_is_shown_as_saved_before_it_is_on_the_disk() {
    let disk = Arc::new(Mutex::new(Disk { full: true, ..Default::default() }));
    let mut w = ws(&disk);
    w.load_personal().unwrap();
    assert!(set_reach(&mut w).is_err(), "the answer says it was saved though the disk refused it");
    assert_eq!(disk.lock().unwrap().writes, 0);
    // once the disk takes it, the change is kept without asking again
    disk.lock().unwrap().full = false;
    w.handle(&json!({ "do": "inbox" }), NOW).unwrap();
    w.notice();
    assert_eq!(disk.lock().unwrap().writes, 1);
}

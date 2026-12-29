// The drive's plans on the real storage client (files-drive.md, What
// storage needs for it): the editors' saves, renames as one change, a save
// on an old version as a conflict beside, empty folders, deletions
// restorable, mass deletions put back
use commonty_drive::client::{file, Own};
use commonty_drive::names::System;
use commonty_drive::stage::{Event, Stage, Target, SETTLE, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, Root, Spot, StageId};
use commonty_drive::tree::{build, Sources, Tree};
use commonty_storage::boxes::MemStore;
use commonty_storage::client::Client;
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::{Arc, Mutex};
use tempfile::TempDir;

const T0: u64 = 10_000;

fn client() -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    for i in 0..3u64 {
        c.attach(100 + i, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), Arc::new(MemStore::new(1 << 40)));
    }
    (dir, c)
}

fn tree(c: &Client) -> Tree {
    let files = c.list().into_iter().map(file).collect();
    let folders = c.folders().into_iter().map(String::into_bytes).collect();
    build(&Sources { files, folders, ..Default::default() }, System::Linux)
}

fn own(p: &str) -> Target {
    Target::Store(Spot::own(p))
}

// staged bytes as the platform layer keeps them
#[derive(Default, Clone)]
struct Staged(Arc<Mutex<BTreeMap<StageId, Vec<u8>>>>);
impl Staged {
    fn put(&self, n: u64, b: &[u8]) -> StageId {
        self.0.lock().unwrap().insert(StageId(n), b.to_vec());
        StageId(n)
    }
    fn reader(&self) -> impl Fn(StageId) -> std::io::Result<Box<dyn Read>> + '_ {
        move |id| {
            let b = self.0.lock().unwrap().get(&id).cloned().ok_or_else(|| std::io::Error::other("gone"))?;
            Ok(Box::new(std::io::Cursor::new(b)) as Box<dyn Read>)
        }
    }
}

fn commit(s: &mut Stage, t: &Tree, c: &mut Client, staged: &Staged, now: u64) -> commonty_drive::stage::Report {
    let read = staged.reader();
    let mut store = Own { client: c, staged: &read };
    s.commit(t, &mut store, now)
}

#[test]
fn word_save_by_rename_is_one_history() {
    let (_d, mut c) = client();
    c.put("doc.docx", b"one").unwrap();
    let t = tree(&c);
    let staged = Staged::default();
    let mut s = Stage::new();
    let w = |at, n, b: &[u8]| Event::Wrote { at, stage: staged.put(n, b) };
    s.record(&t, w(own("~WRL0001.tmp"), 1, b"two"), "winword", T0).unwrap();
    s.record(&t, Event::Renamed { from: own("doc.docx"), to: own("~WRL0002.tmp") }, "winword", T0).unwrap();
    s.record(&t, Event::Renamed { from: own("~WRL0001.tmp"), to: own("doc.docx") }, "winword", T0).unwrap();
    s.record(&t, Event::Deleted { at: own("~WRL0002.tmp") }, "winword", T0).unwrap();
    let r = commit(&mut s, &t, &mut c, &staged, T0 + SETTLE);
    assert_eq!(r.committed.len(), 1);
    assert_eq!(c.get("doc.docx").unwrap(), b"two");
    assert_eq!(c.history("doc.docx").unwrap().len(), 2);
    assert_eq!(c.list().len(), 1, "no temporary file ever reached storage");
}

#[test]
fn renames_folders_and_conflicts_on_the_client() {
    let (_d, mut c) = client();
    c.put("a.txt", b"a").unwrap();
    c.put("Docs/x.txt", b"x").unwrap();
    c.put("r.txt", b"one").unwrap();
    let t = tree(&c);
    // another device's version arrives after the file was opened here
    c.put("r.txt", b"theirs").unwrap();
    let staged = Staged::default();
    let mut s = Stage::new();
    s.record(&t, Event::Renamed { from: own("a.txt"), to: own("b.txt") }, "explorer", T0).unwrap();
    s.record(&t, Event::Renamed { from: own("Docs"), to: own("Papers") }, "explorer", T0).unwrap();
    s.record(&t, Event::Made { at: own("Empty") }, "explorer", T0).unwrap();
    s.record(&t, Event::Wrote { at: own("r.txt"), stage: staged.put(1, b"mine") }, "editor", T0).unwrap();
    commit(&mut s, &t, &mut c, &staged, T0 + SETTLE);
    let names: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
    assert!(names.contains(&"b.txt".to_string()) && names.contains(&"Papers/x.txt".to_string()), "{names:?}");
    assert!(!names.iter().any(|n| n == "a.txt" || n.starts_with("Docs/")));
    assert_eq!(c.folders(), ["Empty"]);
    assert_eq!(c.history("b.txt").unwrap().len(), 2, "history follows the rename");
    // nothing overwritten unseen: both versions shown, one a conflict
    let r: Vec<_> = c.list().into_iter().filter(|l| l.path == "r.txt").collect();
    assert_eq!(r.len(), 2);
    assert!(r.iter().any(|l| l.conflict));
    let mut bodies: Vec<Vec<u8>> = r.iter().map(|l| c.get(&l.name).unwrap()).collect();
    bodies.sort();
    assert_eq!(bodies, [b"mine".to_vec(), b"theirs".to_vec()]);
    assert!(s.is_empty());
}

// threat: ransomware deletes through the folder. Held, asked, put back,
// on the real client too; one let through is restorable from history
#[test]
fn threat_ransomware_put_back_on_the_client() {
    let (_d, mut c) = client();
    for i in 0..210 {
        c.put(&format!("f/{i:03}.doc"), b"x").unwrap();
    }
    let t = tree(&c);
    let staged = Staged::default();
    let mut s = Stage::new();
    for i in 0..210u64 {
        s.record(&t, Event::Deleted { at: own(&format!("f/{i:03}.doc")) }, "evil.exe", T0 + i / 5).unwrap();
    }
    let r = commit(&mut s, &t, &mut c, &staged, T0 + 120);
    assert_eq!(r.questions.len(), 1);
    assert_eq!(c.list().len(), 210);
    assert_eq!(s.answer(&t, "evil.exe", false, T0 + 130).len(), 210);
    commit(&mut s, &t, &mut c, &staged, T0 + 500);
    assert_eq!(c.list().len(), 210);
    // a deletion that goes is restorable
    s.record(&t, Event::Deleted { at: own("f/000.doc") }, "explorer", T0 + 600).unwrap();
    commit(&mut s, &t, &mut c, &staged, T0 + 600 + SETTLE_DELETE);
    assert_eq!(c.list().len(), 209);
    let v = c.history("f/000.doc").unwrap().into_iter().find(|h| !h.deleted).unwrap().version;
    let read = staged.reader();
    Own { client: &mut c, staged: &read }.restore(&Spot::own("f/000.doc"), v).unwrap();
    assert_eq!(c.get("f/000.doc").unwrap(), b"x");
}

#[test]
fn listing_and_spaces() {
    let (_d, mut c) = client();
    c.put("a/b.txt", b"b").unwrap();
    c.make_folder("e").unwrap();
    let read = |_: StageId| -> std::io::Result<Box<dyn Read>> { Err(std::io::Error::other("none")) };
    let store = Own { client: &mut c, staged: &read };
    let l = store.list(&Root::Own).unwrap();
    assert_eq!((l.files.len(), l.folders), (1, vec![b"e".to_vec()]));
    assert!(matches!(store.list(&Root::Space("ab".repeat(32))), Err(commonty_drive::store::StoreError::Later(_))));
}

fn bodies(c: &Client) -> Vec<String> {
    let mut b: Vec<String> = c.list().iter().map(|l| String::from_utf8(c.get(&l.name).unwrap()).unwrap()).collect();
    b.sort();
    b
}

// A folder deleted here into which another device put a file since: only
// what it held when it was deleted goes
#[test]
fn threat_a_folder_deletion_takes_only_what_it_held() {
    let (_d, mut c) = client();
    c.make_folder("f").unwrap();
    c.put("f/a.txt", b"a").unwrap();
    let mut t = tree(&c);
    let staged = Staged::default();
    let mut s = Stage::new();
    s.record(&t, Event::Deleted { at: own("f") }, "files", T0).unwrap();
    c.put("f/new.txt", b"theirs").unwrap();
    for i in 1..4 {
        commit(&mut s, &t, &mut c, &staged, T0 + SETTLE_DELETE * i);
        t = tree(&c);
    }
    assert_eq!(bodies(&c), ["theirs"]);
    assert!(s.is_empty());
}

// A folder renamed onto a name another device made since: its files are
// kept, each of one name beside the other
#[test]
fn threat_a_folder_rename_never_replaces_what_arrived() {
    let (_d, mut c) = client();
    c.put("Docs/x.txt", b"mine").unwrap();
    let mut t = tree(&c);
    let staged = Staged::default();
    let mut s = Stage::new();
    s.record(&t, Event::Renamed { from: own("Docs"), to: own("Papers") }, "files", T0).unwrap();
    c.put("Papers/x.txt", b"theirs").unwrap();
    for i in 1..4 {
        commit(&mut s, &t, &mut c, &staged, T0 + SETTLE_DELETE * i);
        t = tree(&c);
    }
    assert_eq!(bodies(&c), ["mine", "theirs"]);
    assert!(c.list().iter().all(|l| l.path.starts_with("Papers/")));
}

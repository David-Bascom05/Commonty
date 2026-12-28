// What a phone put on a box for the owner's other devices to take in
// (docs/design/add-key.md): no catalog names it, so each pass over a box is
// asked here whether it leaves it, and whether it calls that box empty.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use std::collections::BTreeMap;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

struct World { dir: TempDir, c: Client, boxes: Vec<Arc<MemStore>> }

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

// five boxes with files on them, and one upload waiting on the last three
fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..5).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    for n in 0..4u32 {
        let bytes: Vec<u8> = (0..700_000u32).flat_map(|i| (i.wrapping_mul(2_654_435_761) ^ n).to_le_bytes()).collect();
        c.put(&format!("f{n}"), &bytes).unwrap();
    }
    c.flush().unwrap();
    for b in &boxes[2..] {
        for name in waiting() { b.put(&name, name.as_bytes()).unwrap(); }
    }
    World { dir, c, boxes }
}
fn waiting() -> Vec<String> {
    let (key, item) = ("ab".repeat(32), "cd".repeat(16));
    let mut names: Vec<String> = (0..3).map(|p| format!("drops/{key}/{item}/{p}")).collect();
    names.push(format!("adders/{key}"));
    names
}
fn all_there(w: &World, after: &str) {
    for (i, b) in w.boxes[2..].iter().enumerate() {
        for name in waiting() { assert_eq!(b.get(&name).ok(), Some(name.clone().into_bytes()), "{name} on box {} after {after}", i + 2); }
    }
}

#[test]
fn no_pass_over_the_boxes_takes_an_upload_nobody_took_in() {
    let mut w = world();
    w.c.sync().unwrap();
    all_there(&w, "a sync");
    w.c.delete("f0").unwrap();
    for _ in 0..3 { w.c.gc().unwrap(); }
    all_there(&w, "a cleanup");
    w.c.clean_strays();
    all_there(&w, "the strays' cleanup");
    w.boxes[0].offline.store(true, Ordering::SeqCst);
    w.c.repair(true).unwrap();
    w.boxes[0].offline.store(false, Ordering::SeqCst);
    w.c.repair(false).unwrap();
    all_there(&w, "a repair");
    w.c.set_drained(BTreeMap::from([(104, 0)])).unwrap();
    w.c.drain(104).unwrap();
    all_there(&w, "a removed box's emptying");
}

#[test]
fn a_box_with_an_upload_nobody_took_in_is_not_called_empty() {
    let mut w = world();
    w.c.set_drained(BTreeMap::from([(104, 0)])).unwrap();
    let d = w.c.drain(104).unwrap();
    assert!(w.boxes[4].list("pieces/").unwrap().is_empty(), "the files' pieces move all the same");
    assert_eq!((d.waiting, w.c.held_at(104)), (3, 3), "called empty with an upload on it");
    // away, and after a restart, it holds what it last said
    w.boxes[4].offline.store(true, Ordering::SeqCst);
    assert_eq!(w.c.drain(104).unwrap().waiting, 3);
    let World { dir, c, boxes } = w;
    drop(c);
    let mut c = Client::open(&dir.path().join("dev")).unwrap();
    attach(&mut c, &boxes);
    assert_eq!(c.held_at(104), 3);
    // taken in, and so deleted there: it is empty
    boxes[4].offline.store(false, Ordering::SeqCst);
    for name in waiting() { boxes[4].delete(&name).unwrap(); }
    assert_eq!((c.drain(104).unwrap().waiting, c.held_at(104)), (0, 0));
}

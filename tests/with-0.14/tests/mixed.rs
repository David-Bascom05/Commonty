// The app of 0.14 (its own storage code, commit 302794400) and the
// new one on one account and one box.
use new_device::{device::{persons_file, persons_place, Device}, testing};
use new_storage::client::Client as New;
use old_storage::client::Client as Old;

use serde_json::{json, Value};
use std::collections::BTreeMap;

struct Two { d: Device, o: Old, _tmp: tempfile::TempDir }

fn two() -> Two {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, box_dir) = (tmp.path().join("new"), tmp.path().join("box"));
    let storage = dir.join("storage");
    let keys = new_storage::keys::Keys::generate().unwrap();
    let mut c = New::create(&storage, "phone", keys.clone()).unwrap();
    c.add_box(&box_dir, "r", "h", "box").unwrap();
    c.save().unwrap();
    drop(c);
    for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] { let _ = std::fs::remove_file(storage.join(f)); }
    std::fs::write(storage.join("key"), keys.master()).unwrap();
    let d = testing::again(&dir);
    d.unlock(Some(testing::PIN)).unwrap();
    let mut o = Old::create(&tmp.path().join("old"), "laptop", old_storage::keys::Keys::from_master(*keys.master())).unwrap();
    o.add_box(&box_dir, "r", "h", "box").unwrap();
    let mut t = Two { d, o, _tmp: tmp };
    t.sync();
    t
}

impl Two {
    fn send(&self) { self.d.with_client_mut(|c| c.sync().map(|_| ()).map_err(|e| e.to_string())).unwrap(); }
    fn sync(&mut self) { for _ in 0..3 { self.send(); self.o.sync().unwrap(); } }
    fn ask(&self, a: Value) -> Value { self.d.files(&serde_json::from_value(a).unwrap()).unwrap() }
    fn save(&self, name: &str, body: &[u8]) {
        self.d.with_client_mut(|c| { let at = persons_place(c, name); c.put(&at, body).map(|_| ()).map_err(|e| e.to_string()) }).unwrap()
    }
    // the person's files as the new app shows them, with their bytes
    fn new_has(&self) -> BTreeMap<String, Vec<u8>> {
        let c = self.d.read_copy().unwrap();
        self.ask(json!({"do":"list"}))["things"].as_array().unwrap().iter().map(|t| { let n = t["name"].as_str().unwrap().to_string(); let b = c.get(&persons_file(&c, &n).unwrap()).unwrap(); (n, b) }).collect()
    }
    fn folders(&self) -> Value { self.ask(json!({"do":"list"}))["folders"].clone() }
    // all 0.14 lists, but folders' own entries
    fn old_has(&self) -> BTreeMap<String, Vec<u8>> {
        self.o.list().into_iter().filter(|l| !l.name.ends_with('/')).map(|l| { let b = self.o.get(&l.name).unwrap(); (l.name, b) }).collect()
    }
}
fn map(of: &[(&str, &[u8])]) -> BTreeMap<String, Vec<u8>> { of.iter().map(|(n, b)| (n.to_string(), b.to_vec())).collect() }

// #765, #770: what one does, the other has, byte for byte, both ways
#[test]
fn changes_cross_both_ways() {
    let mut t = two();
    let big = vec![7u8; 3_000_000];
    for (n, b) in [("a/one.txt", &b"1"[..]), ("a/deep/two.bin", &big), ("b.txt", b"b"), ("gone.txt", b"g")] { t.o.put(n, b).unwrap(); }
    t.sync();
    t.ask(json!({"do":"rename","name":"a/","to":"z"}));
    t.ask(json!({"do":"newFolder","name":"empty"}));
    t.ask(json!({"do":"move","names":["b.txt"],"to":"empty"}));
    let undo = t.ask(json!({"do":"delete","names":["gone.txt","z/deep/"]}))["undo"].clone();
    t.sync();
    assert_eq!(t.old_has(), map(&[("empty/b.txt", b"b"), ("z/one.txt", b"1")]));
    assert_eq!(t.new_has(), t.old_has());
    t.ask(undo);
    t.sync();
    let all = map(&[("empty/b.txt", b"b"), ("gone.txt", b"g"), ("z/deep/two.bin", &big), ("z/one.txt", b"1")]);
    assert_eq!(t.old_has(), all);
    // 0.14 edits and deletes what was moved; the new one follows, and has it in Trash
    t.o.put("z/one.txt", b"1 again").unwrap();
    t.o.delete("empty/b.txt").unwrap();
    t.sync();
    let left = map(&[("gone.txt", b"g"), ("z/deep/two.bin", &big), ("z/one.txt", b"1 again")]);
    assert_eq!(t.new_has(), left);
    assert_eq!(t.old_has(), left);
    let trash = t.ask(json!({"do":"trash"}));
    assert_eq!(trash.as_array().unwrap().len(), 1, "{trash}");
    t.ask(json!({"do":"putBack","items":[{"name":trash[0]["name"],"version":trash[0]["version"]}]}));
    t.sync();
    assert_eq!(t.o.get("empty/b.txt").unwrap(), b"b");
    assert_eq!(t.new_has(), t.old_has());
}

// neither knew of the other's change
#[test]
fn changes_at_the_same_time_lose_and_bring_back_nothing() {
    let mut t = two();
    for n in ["d/edit.txt", "d/del.txt", "d/same.txt", "keep.txt", "trash.txt"] { t.o.put(n, n.as_bytes()).unwrap(); }
    t.sync();
    // offline 0.14: an edit, a deletion, a new file in the folder being renamed, an edit of what is deleted
    t.o.put("d/edit.txt", b"edited by 0.14").unwrap();
    t.o.delete("d/del.txt").unwrap();
    t.o.put("d/new.txt", b"new by 0.14").unwrap();
    t.o.put("trash.txt", b"trash edited by 0.14").unwrap();
    t.ask(json!({"do":"rename","name":"d/","to":"r"}));
    t.ask(json!({"do":"delete","names":["trash.txt"]}));
    t.sync();
    let has = t.old_has();
    assert_eq!(has, t.new_has());
    // every byte somebody wrote is there: the edit and the new file at the old name
    assert_eq!(has, map(&[("d/edit.txt", b"edited by 0.14"), ("d/new.txt", b"new by 0.14"), ("keep.txt", b"keep.txt"), ("r/del.txt", b"d/del.txt"), ("r/edit.txt", b"d/edit.txt"), ("r/same.txt", b"d/same.txt"), ("trash.txt", b"trash edited by 0.14")]));
    // settled: more syncs, 0.14 cleaning up and both opened again change nothing
    for _ in 0..3 { t.o.gc().unwrap(); t.d.with_client_mut(|c| c.gc().map(|_| ()).map_err(|e| e.to_string())).unwrap(); t.sync(); }
    assert_eq!(t.old_has(), has);
    assert_eq!(t.new_has(), has);
}


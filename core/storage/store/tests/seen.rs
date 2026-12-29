// Changes made on a file as it was seen (src/seen.rs): what the folder a
// person writes in asks of storage
use commonty_storage::boxes::MemStore;
use commonty_storage::client::{Client, FolderMove};
use commonty_storage::keys::Keys;
use commonty_storage_core::index::VersionId;
use std::collections::BTreeSet;
use std::sync::Arc;
use tempfile::TempDir;

const NEVER: VersionId = VersionId { device: 9, seq: 9 };

struct World {
    dir: TempDir,
    c: Client,
    keys: Keys,
    boxes: Vec<Arc<MemStore>>,
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, recovery) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { dir, c, keys: Keys::from_recovery(&recovery).unwrap(), boxes }
}

impl World {
    // another device of the account, up to date
    fn phone(&mut self) -> Client {
        self.c.sync().unwrap();
        let mut p = Client::create(&self.dir.path().join("phone"), "phone", Keys::from_master(*self.keys.master())).unwrap();
        p.clock = self.c.clock;
        attach(&mut p, &self.boxes);
        p.sync().unwrap();
        p
    }
    // two files of one name: "two" has it, "three" is the conflict copy or
    // the other way round
    fn two_of_a_name(&mut self) -> (VersionId, VersionId) {
        let v1 = self.c.put("a.txt", b"one").unwrap();
        self.c.put("a.txt", b"two").unwrap();
        self.c.put_on("a.txt", b"three", Some(v1)).unwrap();
        let l = self.c.list();
        let of = |conflict| l.iter().find(|l| l.conflict == conflict).unwrap().version;
        (of(false), of(true))
    }
}

// each file's path and bytes
fn stored(c: &Client) -> Vec<(String, Vec<u8>)> {
    let mut all: Vec<_> = c.list().into_iter().map(|l| (l.path, c.get(&l.name).unwrap())).collect();
    all.sort();
    all
}

fn files(all: &[(&str, &[u8])]) -> Vec<(String, Vec<u8>)> {
    all.iter().map(|(p, b)| (p.to_string(), b.to_vec())).collect()
}

#[test]
fn threat_a_change_on_an_old_version_changes_nothing() {
    let mut w = world();
    let v1 = w.c.put("a.txt", b"one").unwrap();
    let v2 = w.c.put("a.txt", b"two").unwrap();
    let before = w.c.list();
    assert_eq!((w.c.version_at("a.txt"), w.c.version_at("none")), (Some(v2), None));
    for old in [v1, NEVER] {
        assert!(!w.c.delete_seen(old).unwrap());
        assert_eq!(w.c.rename_seen(old, "b.txt", None).unwrap(), None);
        assert_eq!(w.c.get_seen(old).unwrap(), None);
    }
    assert_eq!(w.c.list(), before);
    assert_eq!(w.c.get_seen(v2).unwrap().unwrap(), b"two");
    // a name taken meanwhile: both stay, and one deleted takes that one only
    w.c.put("b.txt", b"theirs").unwrap();
    let mine = w.c.rename_seen(v2, "b.txt", None).unwrap().unwrap();
    assert_eq!(stored(&w.c), files(&[("b.txt", b"theirs"), ("b.txt", b"two")]));
    assert!(w.c.delete_seen(mine).unwrap());
    assert_eq!(stored(&w.c), files(&[("b.txt", b"theirs")]));
}

#[test]
fn threat_another_devices_save_is_never_deleted_or_moved_unseen() {
    let mut w = world();
    let seen = w.c.put("a.txt", b"one").unwrap();
    let mut phone = w.phone();
    phone.put_on("a.txt", b"theirs", Some(seen)).unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert!(!w.c.delete_seen(seen).unwrap());
    assert_eq!(w.c.rename_seen(seen, "b.txt", None).unwrap(), None);
    w.c.put_seen("a.txt", &b"mine"[..], Some(seen)).unwrap();
    assert_eq!(stored(&w.c), files(&[("a.txt", b"mine"), ("a.txt", b"theirs")]));
}

// A conflict copy takes the plain name once the file beside it goes: a change
// on the copy still means the copy
#[test]
fn threat_a_change_on_a_conflict_copy_follows_it_to_another_name() {
    for act in ["delete", "rename", "save"] {
        let mut w = world();
        let (holds, copy) = w.two_of_a_name();
        let named = w.c.list().into_iter().find(|l| l.version == copy).unwrap().name;
        let (kept, other) = (w.c.get_seen(holds).unwrap().unwrap(), w.c.get_seen(copy).unwrap().unwrap());
        w.c.rename_seen(holds, "b.txt", None).unwrap().unwrap();
        assert_eq!(w.c.version_at("a.txt"), Some(copy), "it has the plain name now");
        let left = match act {
            "delete" => {
                assert!(w.c.delete_seen(copy).unwrap());
                files(&[("b.txt", &kept)])
            }
            "rename" => {
                w.c.rename_seen(copy, "c.txt", None).unwrap().unwrap();
                files(&[("b.txt", &kept), ("c.txt", &other)])
            }
            _ => {
                w.c.put_seen(&named, &b"edited"[..], Some(copy)).unwrap();
                files(&[(&named, b"edited"), ("b.txt", &kept)])
            }
        };
        assert_eq!(stored(&w.c), left, "{act}");
    }
}

// A copy saved, or replaced by an editor's rename, under the name it is
// listed by: that name has the new bytes and no copy is left beside it
#[test]
fn a_conflict_copy_changed_under_its_name_keeps_the_name() {
    for editor in [false, true] {
        let mut w = world();
        let (holds, copy) = w.two_of_a_name();
        let named = w.c.list().into_iter().find(|l| l.version == copy).unwrap().name;
        let kept = w.c.get_seen(holds).unwrap().unwrap();
        if editor {
            let tmp = w.c.put("tmp", b"edited").unwrap();
            w.c.rename_seen(tmp, &named, Some(copy)).unwrap().unwrap();
        } else {
            w.c.put_seen(&named, &b"edited"[..], Some(copy)).unwrap();
        }
        assert_eq!(w.c.get(&named).unwrap(), b"edited");
        assert_eq!(stored(&w.c), files(&[(&named, b"edited"), ("a.txt", &kept)]), "editor {editor}");
    }
}

#[test]
fn threat_a_folder_moves_only_as_it_was_seen_and_over_no_file() {
    let mut w = world();
    let x = w.c.put("a/x", b"x").unwrap();
    let y = w.c.put("a/s/y", b"y").unwrap();
    w.c.make_folder("a/empty").unwrap();
    let new = w.c.put("a/new", b"new").unwrap();
    w.c.put("b/x", b"b's x").unwrap();
    let before = w.c.list();
    assert_eq!(w.c.rename_folder_seen("a", "b", &[x, y]).unwrap(), None, "one came");
    assert_eq!(w.c.rename_folder_seen("a", "b", &[x, y, new, NEVER]).unwrap(), None, "one went");
    assert_eq!(w.c.list(), before);
    assert!(w.c.rename_folder_seen("a", "a/b", &[x, y, new]).is_err() && w.c.rename_folder_seen("none", "b", &[]).is_err());
    let moved = w.c.rename_folder_seen("a", "b", &[new, y, x]).unwrap().unwrap();
    let was: BTreeSet<_> = moved.iter().map(|m| (m.from.as_str(), m.was)).collect();
    assert_eq!(was, BTreeSet::from([("a/new", new), ("a/s/y", y), ("a/x", x)]));
    // each under the name and version the listing gives it
    for FolderMove { from, to, now, .. } in &moved {
        assert_eq!(w.c.version_at(to), Some(*now), "{to}");
        assert_eq!(w.c.get(to).unwrap(), from.rsplit('/').next().unwrap().as_bytes());
    }
    assert_eq!(stored(&w.c), files(&[("b/new", b"new"), ("b/s/y", b"y"), ("b/x", b"b's x"), ("b/x", b"x")]));
    assert_eq!(w.c.folders(), ["b/empty"]);
}

#[test]
fn threat_a_folders_entry_takes_nothing_along() {
    let mut w = world();
    w.c.make_folder("f").unwrap();
    w.c.put("f/a", b"one").unwrap();
    assert!(w.c.delete_folder_entry("f").unwrap());
    assert!(!w.c.delete_folder_entry("f").unwrap(), "none left");
    assert_eq!(stored(&w.c), files(&[("f/a", b"one")]));
    assert!(w.c.folders().is_empty());
}

#[test]
fn what_became_of_a_version_follows_saves_and_renames() {
    let mut w = world();
    let v1 = w.c.put("a.txt", b"one").unwrap();
    assert_eq!(w.c.became(v1), Some(v1), "still there");
    let v2 = w.c.put("a.txt", b"two").unwrap();
    assert_eq!(w.c.became(v1), Some(v2), "saved over");
    let v3 = w.c.rename("a.txt", "b.txt").unwrap();
    assert_eq!(w.c.became(v1), Some(v3), "saved over, then renamed");
    // the same bytes under another name are another file
    let other = w.c.put("c.txt", b"two").unwrap();
    assert_eq!((w.c.became(v3), w.c.became(other)), (Some(v3), Some(other)));
    // a rename over a file is that file's next version, and where the other went
    let over = w.c.rename_seen(v3, "c.txt", Some(other)).unwrap().unwrap();
    assert_eq!((w.c.became(v1), w.c.became(other)), (Some(over), Some(over)));
}

#[test]
fn threat_a_deleted_file_is_not_taken_for_another() {
    let mut w = world();
    let v1 = w.c.put("a.txt", b"one").unwrap();
    assert!(w.c.delete_seen(v1).unwrap());
    w.c.put("b.txt", b"two").unwrap();
    assert_eq!((w.c.became(v1), w.c.became(NEVER)), (None, None));
}

#[test]
fn threat_a_file_two_devices_saved_over_is_not_followed() {
    let mut w = world();
    let v1 = w.c.put("a.txt", b"one").unwrap();
    let mut phone = w.phone();
    w.c.put_on("a.txt", b"mine", Some(v1)).unwrap();
    w.c.sync().unwrap();
    phone.put_on("a.txt", b"theirs", Some(v1)).unwrap();
    phone.sync().unwrap();
    assert_eq!(phone.became(v1), None, "which one it went on as cannot be told");
}

// Another device's save told of before its bytes are there: the file is still
// the one this device can read, and can be changed; then it is the newer one
#[test]
fn a_save_still_on_its_way_is_not_what_a_file_became() {
    for deleted in [false, true] {
        let mut w = world();
        let v1 = w.c.put("a.txt", b"one").unwrap();
        let mut phone = w.phone();
        let v2 = phone.put_on("a.txt", b"theirs", Some(v1)).unwrap();
        phone.send_catalog(phone.writes().now().count).unwrap();
        w.c.sync().unwrap();
        assert!(w.c.on_its_way("a.txt"));
        assert_eq!((w.c.became(v1), w.c.get_seen(v1).unwrap()), (Some(v1), Some(b"one".to_vec())));
        if deleted {
            assert!(w.c.delete_seen(v1).unwrap());
        } else {
            // saved over here meanwhile: that is what this device can read
            let mine = w.c.put_seen("a.txt", &b"mine"[..], Some(v1)).unwrap();
            assert_eq!(w.c.became(v1), Some(mine));
        }
        phone.sync().unwrap();
        w.c.sync().unwrap();
        let all: &[(&str, &[u8])] = if deleted { &[("a.txt", b"theirs")] } else { &[("a.txt", b"mine"), ("a.txt", b"theirs")] };
        assert_eq!(stored(&w.c), files(all), "never deleted unseen");
        assert_eq!((w.c.became(v1), w.c.became(v2)), (None, Some(v2)));
    }
}

// The very bytes of an earlier save, changed since or still there: this one is
// a file of its own, not taken for that one, and stays when that one goes
#[test]
fn threat_equal_bytes_never_make_two_files_one() {
    let mut w = world();
    let v1 = w.c.put("a.txt", b"one").unwrap();
    let v2 = w.c.put_seen("a.txt", &b"two"[..], Some(v1)).unwrap();
    w.c.put_seen("a.txt", &b"three"[..], Some(v2)).unwrap();
    w.c.put_seen("a.txt", &b"two"[..], Some(v1)).unwrap();
    assert_eq!(stored(&w.c), files(&[("a.txt", b"three"), ("a.txt", b"two")]));
    let there = w.c.put_seen("b.txt", &b"same"[..], None).unwrap();
    let own = w.c.put_seen("b.txt", &b"same"[..], None).unwrap();
    assert_ne!(own, there);
    assert!(w.c.delete_seen(there).unwrap());
    assert_eq!(w.c.version_at("b.txt"), Some(own));
}

// This device's clock far behind the other's: what a person saves, renames or
// moves here has the name they gave it, not a conflict copy's
#[test]
fn a_change_made_last_has_the_name_whatever_the_clock_says() {
    let mut w = world();
    let (holds, _) = w.two_of_a_name();
    let other = w.c.put("other.txt", b"renamed").unwrap();
    w.c.put("new/x", b"theirs").unwrap();
    let x = w.c.put("old/x", b"moved").unwrap();
    w.c.clock = Some(5);
    let saved = w.c.put_seen("a.txt", &b"saved"[..], Some(holds)).unwrap();
    assert_eq!(w.c.version_at("a.txt"), Some(saved));
    let renamed = w.c.rename_seen(other, "a.txt", None).unwrap();
    assert_eq!(w.c.version_at("a.txt"), renamed);
    w.c.rename_folder_seen("old", "new", &[x]).unwrap().unwrap();
    assert_eq!(w.c.get("new/x").unwrap(), b"moved");
    assert_eq!(w.c.list().len(), 5, "each other file is beside it");
}

#[test]
fn threat_a_save_given_again_after_a_quit_is_one_file_and_never_anothers() {
    let mut w = world();
    let v1 = w.c.put_seen("a.txt", &b"one"[..], None).unwrap();
    let from = w.c.next_version();
    let v2 = w.c.put_seen("a.txt", &b"two"[..], Some(v1)).unwrap();
    assert_eq!(v2, from);
    assert_eq!(w.c.made_since(from, None).iter().map(|v| v.id).collect::<Vec<_>>(), [v2]);
    assert!(w.c.made_since(from, Some(from)).is_empty());
    // that very save, also once it was renamed
    assert_eq!(w.c.put_seen_again("a.txt", &b"two"[..], Some(v1), v2).unwrap(), v2);
    let v3 = w.c.rename_seen(v2, "b.txt", None).unwrap().unwrap();
    assert_eq!(w.c.put_seen_again("b.txt", &b"two"[..], Some(v1), v2).unwrap(), v2);
    assert_eq!(stored(&w.c), [("b.txt".to_string(), b"two".to_vec())]);
    // other bytes than that version's: a save as any, beside it
    w.c.put_seen_again("b.txt", &b"three"[..], None, v3).unwrap();
    assert_eq!(stored(&w.c).len(), 2);
}

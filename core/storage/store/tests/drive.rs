// Renames as one change, saves on a known version, folders and Trash.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::catalog::read_log;
use commonty_storage::client::{safe_name, Client};
use commonty_storage::keys::Keys;
use std::sync::Arc;
use tempfile::TempDir;

static ROOTS: std::sync::Mutex<Vec<([u8; 32], Keys)>> = std::sync::Mutex::new(Vec::new());

fn init_client(dir: &std::path::Path, name: &str) -> Client {
    let (c, rk) = Client::init(dir, name).unwrap();
    ROOTS.lock().unwrap().push((c.owner(), Keys::from_recovery(&rk).unwrap()));
    c
}

fn root(c: &Client) -> Keys {
    ROOTS.lock().unwrap().iter().find(|(o, _)| *o == c.owner()).unwrap().1.clone()
}

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let mut c = init_client(&dir.path().join("dev"), "laptop");
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { _dir: dir, c, boxes }
}

fn other_device(w: &World, name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let mut c = Client::create(&dir.path().join("dev"), name, Keys::from_master(*root(&w.c).master())).unwrap();
    c.clock = w.c.clock;
    attach(&mut c, &w.boxes);
    (dir, c)
}

fn names(c: &Client) -> Vec<String> {
    c.list().into_iter().map(|l| l.name).collect()
}

fn records(c: &Client) -> usize {
    read_log(&std::fs::read(c.dir().join("log")).unwrap(), c.cat.snapshot).0.len()
}

fn bundle_bytes(c: &Client) -> u64 {
    c.cat.bundles.values().map(|b| b.len).sum()
}

#[test]
fn a_file_is_found_by_any_version_of_it_wherever_it_went() {
    let mut w = world();
    let first = w.c.put("docs/plan.txt", b"one").unwrap();
    let other = w.c.put("docs/other.txt", b"one").unwrap();
    let second = w.c.put("docs/plan.txt", b"two").unwrap();
    let ids = [first, second, other].into_iter().collect();
    let at = |c: &Client| -> Vec<Option<String>> {
        let now = c.now_of(&ids);
        [first, second, other].iter().map(|v| now.get(v).map(|n| c.list().into_iter().find(|l| l.version == *n).unwrap().name)).collect()
    };
    let named = |s: &str| Some(s.to_string());
    assert_eq!(at(&w.c), [named("docs/plan.txt"), named("docs/plan.txt"), named("docs/other.txt")]);
    w.c.rename("docs/plan.txt", "old/plan 2.txt").unwrap();
    // another file under the name it had is another file
    w.c.put("docs/plan.txt", b"three").unwrap();
    w.c.delete("docs/other.txt").unwrap();
    assert_eq!(at(&w.c), [named("old/plan 2.txt"), named("old/plan 2.txt"), None]);
    w.c.restore("docs/other.txt", other).unwrap();
    assert_eq!(at(&w.c)[2], named("docs/other.txt"), "put back from Trash");
}

#[test]
fn a_rename_keeps_its_chunks_and_its_history() {
    let mut w = world();
    let one = data(600_000, 1);
    let two = data(700_000, 2);
    let v1 = w.c.put("docs/report.pdf", &one).unwrap();
    w.c.clock = Some(1_000_010);
    w.c.put("docs/report.pdf", &two).unwrap();
    let (bytes, chunks) = (bundle_bytes(&w.c), w.c.cat.chunks.len());
    w.c.clock = Some(1_000_020);
    let moved = w.c.rename("docs/report.pdf", "papers/final.pdf").unwrap();
    assert_eq!(bundle_bytes(&w.c), bytes, "no bytes stored again");
    assert_eq!(w.c.cat.chunks.len(), chunks);
    assert_eq!(names(&w.c), vec!["papers/final.pdf"]);
    assert_eq!(w.c.get("papers/final.pdf").unwrap(), two);
    assert!(w.c.get("docs/report.pdf").is_err());
    // the new name's history reaches back through the old one
    let h = w.c.history("papers/final.pdf").unwrap();
    assert_eq!(h.len(), 3);
    assert_eq!(h[0].version, moved);
    assert_eq!(h[0].path, "papers/final.pdf");
    assert_eq!((h[2].version, h[2].path.as_str()), (v1, "docs/report.pdf"));
    // and the old name keeps its own, deletion last, restorable
    let old = w.c.history("docs/report.pdf").unwrap();
    assert!(old[0].deleted);
    w.c.restore("papers/final.pdf", v1).unwrap();
    assert_eq!(w.c.get("papers/final.pdf").unwrap(), one);
    // another device sees the same after a sync
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.list(), w.c.list());
    assert_eq!(phone.get("papers/final.pdf").unwrap(), one);
}

#[test]
fn a_folder_renames_in_one_commit() {
    let mut w = world();
    for (p, s) in [("a/x.txt", 1), ("a/y.txt", 2), ("a/sub/z.txt", 3), ("ab/other.txt", 4)] {
        w.c.put(p, &data(1000, s)).unwrap();
    }
    w.c.make_folder("a/empty").unwrap();
    let before = records(&w.c);
    assert_eq!(w.c.rename_folder("a", "b/moved").unwrap(), 4);
    assert_eq!(records(&w.c), before + 1, "one log record for the whole folder");
    assert_eq!(names(&w.c), vec!["ab/other.txt", "b/moved/sub/z.txt", "b/moved/x.txt", "b/moved/y.txt"]);
    assert_eq!(w.c.folders(), vec!["b/moved/empty"]);
    assert_eq!(w.c.get("b/moved/sub/z.txt").unwrap(), data(1000, 3));
    // the files' history follows them
    assert_eq!(w.c.history("b/moved/x.txt").unwrap().len(), 2);
    // never into itself; an unknown folder is not found
    assert!(w.c.rename_folder("b", "b/inside").is_err());
    assert!(w.c.rename_folder("nothing", "else").is_err());
    let c = Client::open(w.c.dir()).unwrap();
    assert_eq!(names(&c), names(&w.c));
}

// one crash run of `act` after `steps` write steps: the catalog reopened is
// all before or all after, never both names or neither
fn rename_crash_run(steps: u64, folder: bool) -> bool {
    let tmp = TempDir::new().unwrap();
    let dev = tmp.path().join("dev");
    let mut c = init_client(&dev, "laptop");
    let faults = Arc::new(Faults::default());
    c.faults = Some(faults.clone());
    c.put("dir/one", b"first").unwrap();
    c.put("dir/two", b"second").unwrap();
    let before = names(&c);
    faults.crash_after(steps);
    let r = if folder { c.rename_folder("dir", "moved").map(|_| ()) } else { c.rename("dir/one", "dir/uno").map(|_| ()) };
    let crashed = faults.crashed();
    assert!(r.is_ok() || crashed, "an error without a crash: {r:?}");
    drop(c);
    faults.disarm();
    let c = Client::open(&dev).unwrap();
    let after = if folder { vec!["moved/one", "moved/two"] } else { vec!["dir/two", "dir/uno"] };
    let now = names(&c);
    if r.is_ok() {
        assert_eq!(now, after, "a rename reported done is missing (crash after {steps})");
    } else {
        assert!(now == before || now == after, "half a rename after {steps} steps: {now:?}");
    }
    for l in c.list() {
        assert!(!c.get(&l.name).unwrap().is_empty());
    }
    crashed
}

#[test]
fn a_crash_at_any_step_of_a_rename_leaves_one_name() {
    for folder in [false, true] {
        let mut steps = 0;
        while rename_crash_run(steps, folder) {
            steps += 1;
            assert!(steps < 100, "the rename never finished");
        }
        assert!(steps >= 3, "only {steps} write steps: the faults are not wired in");
    }
}

#[test]
fn a_save_on_an_old_version_is_a_conflict_never_an_overwrite() {
    let mut w = world();
    let v1 = w.c.put("notes.txt", b"v1").unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    // on the head: a plain new version
    phone.clock = Some(1_000_010);
    let v2 = phone.put_on("notes.txt", b"phone edit", Some(v1)).unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert_eq!(names(&w.c), vec!["notes.txt"]);
    // the laptop's editor opened v1 and saves now: v2 arrived meanwhile
    w.c.clock = Some(1_000_020);
    w.c.put_on("notes.txt", b"laptop edit", Some(v1)).unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    assert_eq!(w.c.list(), phone.list());
    let listed = w.c.list();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1);
    let mut all: Vec<Vec<u8>> = listed.iter().map(|l| phone.get(&l.name).unwrap()).collect();
    all.sort();
    assert_eq!(all, vec![b"laptop edit".to_vec(), b"phone edit".to_vec()]);
    assert!(listed.iter().any(|l| l.version == v2), "the other device's version is kept");
    // a new file on a name someone took meanwhile: beside it too
    w.c.put_on("fresh.txt", b"mine", None).unwrap();
    phone.put_on("fresh.txt", b"theirs", None).unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert_eq!(w.c.list().iter().filter(|l| l.path == "fresh.txt").count(), 2);
}

#[test]
fn a_rename_over_a_file_continues_its_history() {
    let mut w = world();
    w.c.put("doc.odt", b"one").unwrap();
    w.c.clock = Some(1_000_010);
    let v2 = w.c.put("doc.odt", b"two").unwrap();
    // an editor's save: a temporary file renamed over the original
    w.c.put(".~doc.odt.tmp", b"three").unwrap();
    w.c.clock = Some(1_000_020);
    let v3 = w.c.rename_on(".~doc.odt.tmp", "doc.odt", Some(v2)).unwrap();
    assert_eq!(names(&w.c), vec!["doc.odt"]);
    assert_eq!(w.c.get("doc.odt").unwrap(), b"three");
    let h = w.c.history("doc.odt").unwrap();
    assert_eq!(h.len(), 3, "one, two, three under one name");
    assert_eq!(h[0].version, v3);
    // on a base another device replaced meanwhile: a conflict beside it
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    phone.clock = Some(1_000_030);
    phone.put("doc.odt", b"phone's four").unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    w.c.put(".~doc.odt.tmp", b"laptop's four").unwrap();
    w.c.clock = Some(1_000_040);
    w.c.rename_on(".~doc.odt.tmp", "doc.odt", Some(v3)).unwrap();
    let listed = w.c.list();
    assert_eq!(listed.len(), 2);
    assert!(listed.iter().all(|l| l.path == "doc.odt"));
    assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1);
    // a conflict resolved by renaming the copy onto the name
    let copy = listed.iter().find(|l| l.conflict).unwrap().name.clone();
    let kept = w.c.get(&copy).unwrap();
    w.c.rename(&copy, "doc.odt").unwrap();
    assert_eq!(names(&w.c), vec!["doc.odt"]);
    assert_eq!(w.c.get("doc.odt").unwrap(), kept);
}

#[test]
fn an_empty_folder_is_no_file_in_any_listing() {
    let dir = TempDir::new().unwrap();
    let mut c = init_client(&dir.path().join("dev"), "laptop");
    c.put("photos/a.jpg", b"a").unwrap();
    c.make_folder("photos/empty").unwrap();
    c.make_folder("photos").unwrap();
    let names = |l: Vec<commonty_storage::client::Listed>| l.into_iter().map(|l| l.name).collect::<Vec<_>>();
    assert_eq!(names(c.list()), ["photos/a.jpg"]);
    for under in ["", "p", "photos", "photos/", "photos/a"] {
        assert_eq!(names(c.list_under(under)), ["photos/a.jpg"], "{under:?}");
    }
    for under in ["photos/empty", "photos/empty/"] {
        assert_eq!(names(c.list_under(under)), [""; 0], "{under:?}");
    }
    assert_eq!(c.folders(), ["photos", "photos/empty"]);
}

#[test]
fn an_empty_folder_syncs_and_deletes_on_every_device() {
    let mut w = world();
    w.c.make_folder("Projects/New").unwrap();
    assert_eq!(w.c.make_folder("Projects/New").unwrap(), w.c.make_folder("Projects/New").unwrap(), "made once");
    assert!(names(&w.c).is_empty(), "a folder is not a file");
    assert!(w.c.make_folder("Projects/New/..").is_err());
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.folders(), vec!["Projects/New"]);
    // a folder that gets files keeps working
    phone.put("Projects/New/plan.txt", b"plan").unwrap();
    assert_eq!(phone.folders(), vec!["Projects/New"]);
    assert_eq!(names(&phone), vec!["Projects/New/plan.txt"]);
    assert!(phone.make_folder("Projects/New/plan.txt").is_err(), "a file has that name");
    // deleted with its files on one device, gone on the other, restorable
    phone.sync().unwrap();
    w.c.sync().unwrap();
    phone.clock = Some(1_000_010);
    assert_eq!(phone.delete_folder("Projects/New").unwrap(), 2);
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert!(w.c.folders().is_empty());
    assert!(names(&w.c).is_empty());
    let h = w.c.history("Projects/New/plan.txt").unwrap();
    assert!(h[0].deleted);
    w.c.clock = Some(1_000_020);
    w.c.make_folder("Projects/New").unwrap();
    w.c.restore("Projects/New/plan.txt", h[1].version).unwrap();
    assert_eq!(w.c.get("Projects/New/plan.txt").unwrap(), b"plan");
    assert_eq!(w.c.folders(), vec!["Projects/New"]);
    // two devices making one folder apart still show one folder
    w.c.make_folder("Both").unwrap();
    phone.make_folder("Both").unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert_eq!(w.c.folders(), vec!["Both", "Projects/New"]);
    assert_eq!(w.c.status().files, 1, "folders are not counted as files");
    let c = Client::open(w.c.dir()).unwrap();
    assert_eq!(c.folders(), w.c.folders());
}

// made apart on two devices a folder is two versions under one name: named by
// itself it goes, or moves, with both, here and on the other device
#[test]
fn a_folder_made_on_two_devices_goes_and_moves_whole() {
    for moved in [false, true] {
        let mut w = world();
        w.c.sync().unwrap();
        let (_d, mut phone) = other_device(&w, "phone");
        phone.sync().unwrap();
        w.c.make_folder("Both").unwrap();
        phone.make_folder("Both").unwrap();
        let round = |a: &mut Client, b: &mut Client| {
            for _ in 0..2 {
                a.sync().unwrap();
                b.sync().unwrap();
            }
        };
        round(&mut w.c, &mut phone);
        assert_eq!(w.c.heads_of("Both/").len(), 2, "the case this is about");
        w.c.clock = Some(1_000_010);
        let left: Vec<String> = if moved {
            w.c.rename_all(&[("Both/".into(), "New/".into())]).unwrap();
            vec!["New".into()]
        } else {
            w.c.delete_all(&["Both/".into()]).unwrap();
            vec![]
        };
        assert_eq!(w.c.folders(), left);
        round(&mut w.c, &mut phone);
        assert_eq!((w.c.folders(), phone.folders()), (left.clone(), left), "moved: {moved}");
    }
}

// a file saved apart on two devices moves with its conflict copy: the name
// keeps the bytes it had, whichever of the two is named first
#[test]
fn a_moved_file_keeps_its_name_from_its_conflict_copy() {
    for file in ["report.txt", "report"] {
        for how in ["folder", "file first", "copy first"] {
            let mut w = world();
            w.c.sync().unwrap();
            let (_d, mut phone) = other_device(&w, "phone");
            phone.sync().unwrap();
            let old = format!("old/{file}");
            w.c.put(&old, b"laptop's").unwrap();
            phone.clock = Some(1_000_005);
            phone.put(&old, b"phone's").unwrap();
            phone.sync().unwrap();
            w.c.sync().unwrap();
            let listed = w.c.list();
            assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1);
            let copy = listed.iter().find(|l| l.conflict).unwrap().name.clone();
            let (had, beside) = (w.c.get(&old).unwrap(), w.c.get(&copy).unwrap());
            w.c.clock = Some(1_000_010);
            let new = format!("new/{file}");
            if how == "folder" {
                w.c.rename_folder("old", "new").unwrap();
            } else {
                let mut moves = vec![(old.clone(), new.clone()), (copy, new.clone())];
                if how == "copy first" {
                    moves.reverse();
                }
                w.c.rename_all(&moves).unwrap();
            }
            w.c.sync().unwrap();
            phone.sync().unwrap();
            for c in [&w.c, &phone] {
                assert_eq!(c.get(&new).unwrap(), had, "{file}, {how}");
                let listed = c.list();
                assert_eq!(listed.len(), 2, "{file}, {how}");
                let copy = listed.iter().find(|l| l.conflict).unwrap();
                assert_eq!((copy.path.as_str(), c.get(&copy.name).unwrap()), (new.as_str(), beside.clone()), "{file}, {how}");
            }
        }
    }
}

// files and folder entries moved or deleted by name leave their neighbours,
// in one record; one name that is not there and nothing is done
#[test]
fn exactly_the_files_named_move_and_go() {
    let mut w = world();
    for n in ["mix/app", "mix/one", "mix/two"] {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.c.make_folder("mix/empty").unwrap();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let before = records(&w.c);
    assert!(w.c.rename_all(&[pair("mix/one", "new/one"), pair("mix/none", "new/none")]).is_err());
    assert!(w.c.rename_all(&[pair("mix/one", "new/one"), pair("mix/two", "../out")]).is_err());
    assert!(w.c.delete_all(&["mix/one".into(), "mix/none".into()]).is_err());
    assert_eq!(records(&w.c), before, "nothing was done by half");
    assert_eq!(w.c.rename_all(&[pair("mix/one", "new/one"), pair("mix/two", "new/two"), pair("mix/empty/", "new/empty/")]).unwrap(), 3);
    assert_eq!(records(&w.c), before + 1);
    assert_eq!((names(&w.c), w.c.folders()), (vec!["mix/app".to_string(), "new/one".into(), "new/two".into()], vec!["new/empty".to_string()]));
    assert_eq!(w.c.delete_all(&["new/one".into(), "new/empty/".into()]).unwrap(), 2);
    assert_eq!(records(&w.c), before + 2);
    assert_eq!((names(&w.c), w.c.folders().len()), (vec!["mix/app".to_string(), "new/two".into()], 0));
    // moved where it is: nothing to do
    assert_eq!(w.c.rename_all(&[pair("new/two", "new/two")]).unwrap(), 0);
    assert_eq!(records(&w.c), before + 2);
}

// a copy points at the same chunks, is a file of its own from then on, and is
// never made over another
#[test]
fn a_copy_shares_its_chunks_and_goes_its_own_way() {
    let mut w = world();
    let body = data(3 << 20, 7);
    w.c.put("a", &body).unwrap();
    w.c.put("b", b"b").unwrap();
    w.c.sync().unwrap();
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    let (before, stored) = (records(&w.c), bundle_bytes(&w.c));
    for bad in [pair("a", "b"), pair("none", "d"), pair("a", "../d"), pair("b", "c")] {
        assert!(w.c.copy_all(&[pair("a", "c"), bad.clone()]).is_err(), "{bad:?}");
    }
    assert_eq!((records(&w.c), names(&w.c)), (before, vec!["a".to_string(), "b".into()]), "nothing was done by half");
    assert_eq!(w.c.copy_all(&[pair("a", "c"), pair("a", "d/c")]).unwrap(), 2);
    assert_eq!(records(&w.c), before + 1);
    w.c.put("a", b"changed").unwrap();
    w.c.delete("d/c").unwrap();
    w.c.sync().unwrap();
    assert!(bundle_bytes(&w.c) < stored + (1 << 20), "the bytes went up once");
    let (_dir, mut other) = other_device(&w, "phone");
    other.sync().unwrap();
    for c in [&w.c, &other] {
        assert_eq!(names(c), ["a", "b", "c"]);
        assert_eq!((c.get("a").unwrap(), c.get("c").unwrap()), (b"changed".to_vec(), body.clone()));
        assert_eq!(c.history("c").unwrap().len(), 1);
    }
}

// one device renames and moves while another, not having heard, edits the same
// files: both the new names and the edits are there, on both devices
#[test]
fn an_edit_made_elsewhere_during_a_rename_is_kept() {
    let mut w = world();
    w.c.put("a/x.txt", b"x").unwrap();
    w.c.put("y.txt", b"y").unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    w.c.clock = Some(1_000_010);
    w.c.rename_folder("a", "b").unwrap();
    w.c.rename("y.txt", "z.txt").unwrap();
    phone.clock = Some(1_000_005);
    phone.put("a/x.txt", b"x edited").unwrap();
    phone.put("y.txt", b"y edited").unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    assert_eq!(w.c.list(), phone.list());
    assert_eq!(names(&phone), vec!["a/x.txt", "b/x.txt", "y.txt", "z.txt"]);
    for (name, body) in [("a/x.txt", "x edited"), ("b/x.txt", "x"), ("y.txt", "y edited"), ("z.txt", "y")] {
        assert_eq!(w.c.get(name).unwrap(), body.as_bytes(), "{name}");
    }
    assert!(w.c.deleted().is_empty(), "nothing was deleted by a person");
}

// Files' Trash: what was deleted, newest first, put back from its last
// version; a rename's old name is not in it
#[test]
fn trash_lists_deletions_not_renames_and_puts_back() {
    let mut w = world();
    w.c.put("a.txt", b"one").unwrap();
    w.c.put("b.txt", b"two").unwrap();
    w.c.put("c.txt", b"three").unwrap();
    w.c.make_folder("Empty").unwrap();
    w.c.clock = Some(1_000_010);
    w.c.delete("a.txt").unwrap();
    w.c.clock = Some(1_000_020);
    w.c.delete("b.txt").unwrap();
    w.c.rename("c.txt", "d.txt").unwrap();
    w.c.delete_folder("Empty").unwrap();
    let t = w.c.deleted();
    assert_eq!(t.iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), vec!["b.txt", "a.txt"]);
    assert_eq!((t[0].size, t[0].time), (3, 1_000_020));
    w.c.restore("a.txt", t[1].version).unwrap();
    assert_eq!(w.c.get("a.txt").unwrap(), b"one");
    assert_eq!(w.c.deleted().iter().map(|l| l.name.as_str()).collect::<Vec<_>>(), vec!["b.txt"]);
    // many at once, in one record, all or none; one of them to another name
    w.c.delete("a.txt").unwrap();
    let (a, b) = (w.c.deleted().iter().find(|l| l.name == "a.txt").unwrap().version, t[0].version);
    let before = records(&w.c);
    assert!(w.c.restore_all(&[("a.txt".into(), a), ("..".into(), b)]).is_err());
    assert_eq!((records(&w.c), w.c.deleted().len()), (before, 2));
    assert_eq!(w.c.restore_all(&[("a.txt".into(), a), ("b (2).txt".into(), b)]).unwrap(), 2);
    assert_eq!((records(&w.c), w.c.deleted().len()), (before + 1, 0));
    assert_eq!(w.c.get("b (2).txt").unwrap(), b"two");
    w.c.delete("b (2).txt").unwrap();
    assert_eq!(w.c.deleted().len(), 1);
    w.c.put("b (2).txt", b"new").unwrap();
    assert!(w.c.deleted().is_empty(), "a name written again is no longer in Trash");
}

// Threat: a hostile name in a shared space (`..`, empty parts, backslashes)
#[test]
fn a_hostile_name_in_a_shared_space_is_refused() {
    let mut w = world();
    w.c.put("safe.txt", b"x").unwrap();
    let hostile = ["..", "../out", "a/../../out", "a//b", "/abs", "trail/", "", ".", "a/./b", "a\\..\\b", "nul\0byte"];
    for bad in hostile {
        assert!(!safe_name(bad.as_bytes()), "{bad:?} passed");
        assert!(w.c.put_on(bad, b"x", None).is_err(), "put_on {bad:?}");
        assert!(w.c.rename("safe.txt", bad).is_err(), "rename to {bad:?}");
        assert!(w.c.rename_on("safe.txt", bad, None).is_err(), "rename_on to {bad:?}");
        assert!(w.c.make_folder(bad).is_err(), "make_folder {bad:?}");
    }
    assert!(w.c.rename_folder("safe.txt", "../x").is_err());
    for good in ["a", "a/b c.txt", "Ünïcode/名前.jpg", "..hidden", "a/.config"] {
        assert!(safe_name(good.as_bytes()), "{good:?} refused");
    }
    assert_eq!(names(&w.c), vec!["safe.txt"], "nothing hostile was written");
    assert!(w.c.folders().is_empty());
}

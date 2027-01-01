// Saves on a known version (src/based.rs)
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::client::{safe_name, Client, Saved};
use commonty_storage::keys::Keys;
use commonty_storage::VersionId;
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

struct World {
    dir: TempDir,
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
    World { dir, c, boxes }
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
fn the_same_save_given_twice_is_one_version() {
    let mut w = world();
    let v1 = w.c.put("notes.txt", b"v1").unwrap();
    let v2 = w.c.put_on("notes.txt", b"v2", Some(v1)).unwrap();
    assert_eq!(w.c.put_on("notes.txt", b"v2", Some(v1)).unwrap(), v2);
    assert_eq!(w.c.put_reader_on("notes.txt", &b"v2"[..], Some(v1)).unwrap(), v2);
    assert_eq!(w.c.list().len(), 1);
    // a base of another file is none of this one's
    let other = w.c.put("other.txt", b"o").unwrap();
    w.c.put_on("notes.txt", b"v3", Some(other)).unwrap();
    assert_eq!(w.c.get("other.txt").unwrap(), b"o");
    assert_eq!(w.c.list().iter().filter(|l| l.path == "notes.txt").count(), 2);
}

// A save kept elsewhere (the device's saves) is given again after a crash: its
// own version answers for it, and no other with the same bytes does
#[test]
fn a_kept_save_is_one_version_and_never_another_s() {
    let mut w = world();
    let (_d, mut phone) = other_device(&w, "phone");
    let put = |c: &mut Client, now: u64, at: u64, after: Option<VersionId>, on: VersionId| {
        c.clock = Some(now);
        c.put_saved("notes.txt", b"same", Some(on), Saved { at, after }).unwrap()
    };
    w.c.clock = Some(1_000_000);
    let v1 = w.c.put("notes.txt", b"v1").unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    let theirs = put(&mut phone, 1_000_010, 1_000_010, None, v1);
    phone.sync().unwrap();
    w.c.sync().unwrap();
    let mine = put(&mut w.c, 1_000_020, 1_000_005, None, v1);
    assert_ne!(mine, theirs, "the other device's is its own");
    assert_eq!(put(&mut w.c, 1_000_030, 1_000_005, None, v1), mine, "given twice");
    // one made later, and one made in the same second
    let later = put(&mut w.c, 1_000_040, 1_000_035, None, v1);
    assert!(![mine, theirs].contains(&later));
    let same_second = put(&mut w.c, 1_000_040, 1_000_040, Some(later), v1);
    assert!(![mine, theirs, later].contains(&same_second));
    assert_eq!(put(&mut w.c, 1_000_050, 1_000_040, Some(later), v1), same_second, "given twice");
    assert_eq!(w.c.list().len(), 4);
}

// A save that waited for days, on a device that was away, does not stand
// before what another device changed since: it is beside that
#[test]
fn a_save_that_waited_is_as_old_as_it_is() {
    let (mut w, day) = (world(), 86_400);
    let v1 = w.c.put("bank.json", b"v1").unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    phone.clock = Some(1_000_000 + 200 * day);
    phone.put_saved("bank.json", b"later", Some(v1), Saved { at: 1_000_000 + 200 * day, after: None }).unwrap();
    phone.sync().unwrap();
    // typed on the laptop after a day, and taken in when it is back
    w.c.clock = Some(1_000_000 + 201 * day);
    let old = Saved { at: 1_000_000 + day, after: None };
    let mine = w.c.put_saved("bank.json", b"older", Some(v1), old).unwrap();
    assert_eq!(w.c.put_saved("bank.json", b"older", Some(v1), old).unwrap(), mine, "given twice");
    assert_eq!(w.c.get("bank.json").unwrap(), b"older");
    w.c.sync().unwrap();
    phone.sync().unwrap();
    for c in [&w.c, &phone] {
        assert_eq!((c.get("bank.json").unwrap(), c.list().len()), (b"later".to_vec(), 2));
    }
    // a clock that ran wrong: after what it was made from, and not ahead of now
    let early = w.c.put_saved("bank.json", b"on it", Some(mine), Saved { at: 5, after: None }).unwrap();
    let ahead = w.c.put_saved("fresh.json", b"x", None, Saved { at: u64::MAX, after: None }).unwrap();
    let time = |id| w.c.every_version().into_iter().find(|v| v.id == id).unwrap().time;
    assert_eq!((time(early), time(ahead)), (1_000_000 + day, 1_000_000 + 201 * day));
}

#[test]
fn a_file_made_again_after_it_was_deleted_is_there() {
    let mut w = world();
    let v1 = w.c.put_on("list.txt", b"same", None).unwrap();
    w.c.delete("list.txt").unwrap();
    assert_eq!(names(&w.c), Vec::<String>::new());
    let v2 = w.c.put_on("list.txt", b"same", None).unwrap();
    assert_ne!(v1, v2, "the deleted version is no answer to a new save");
    assert_eq!(names(&w.c), vec!["list.txt"]);
    assert_eq!(w.c.get("list.txt").unwrap(), b"same");
    // given again, it is still one version
    assert_eq!(w.c.put_on("list.txt", b"same", None).unwrap(), v2);
    // the same for an edit of what was deleted meanwhile
    let v3 = w.c.put_on("list.txt", b"edit", Some(v2)).unwrap();
    w.c.delete("list.txt").unwrap();
    let v4 = w.c.put_reader_on("list.txt", &b"edit"[..], Some(v2)).unwrap();
    assert_ne!(v3, v4);
    assert_eq!(w.c.get("list.txt").unwrap(), b"edit");
}

#[test]
fn a_version_the_history_let_go_is_no_answer_to_a_save() {
    let mut w = world();
    let day = 86_400;
    // a large file saved often, whose old versions are thinned to one a day
    let text = |b: u8| vec![b; 9_000_000];
    let mut last = None;
    let mut saved = Vec::new();
    for (i, b) in (b'A'..=b'Z').enumerate() {
        w.c.clock = Some(10_000 * day + i as u64 * 60);
        last = Some(w.c.put_on("big.bin", &text(b), last).unwrap());
        saved.extend(last);
    }
    let on = saved[saved.len() - 3];
    let y = saved[saved.len() - 2];
    w.c.clock = Some(10_060 * day);
    w.c.thin_history(true).unwrap();
    assert!(w.c.is_forgotten(y), "nothing tested: Y was not let go");
    let again = w.c.put_on("big.bin", &text(b'Y'), Some(on)).unwrap();
    assert_ne!(again, y);
    let held: Vec<Vec<u8>> = names(&w.c).iter().map(|n| w.c.get(n).unwrap()).collect();
    assert!(held.contains(&text(b'Y')) && held.contains(&text(b'Z')), "{:?}", names(&w.c));
}

// By name the second delete could hit a copy the person kept: names pass on
// once a copy is gone
#[test]
fn one_version_is_let_go_and_no_other_copy() {
    let mut w = world();
    let base = w.c.put("t", b"base").unwrap();
    let put = |w: &mut World, at: u64, b: &[u8]| {
        w.c.clock = Some(2_000_000 + at);
        w.c.put_on("t", b, Some(base)).unwrap()
    };
    let (one, two, three, top) = (put(&mut w, 1, b"one"), put(&mut w, 2, b"two"), put(&mut w, 3, b"three"), put(&mut w, 4, b"top"));
    for gone in [one, two] {
        assert!(w.c.delete_version("t", gone).unwrap());
        assert!(!w.c.delete_version("t", gone).unwrap(), "once");
    }
    assert!(!w.c.delete_version("t", base).unwrap(), "replaced: nothing to delete");
    assert!(!w.c.delete_version("other", three).unwrap(), "another file's");
    let left: Vec<_> = w.c.list().into_iter().filter(|l| l.path == "t").map(|l| (l.version, w.c.get(&l.name).unwrap())).collect();
    assert_eq!(left, [(top, b"top".to_vec()), (three, b"three".to_vec())]);
}

// Cut short at any step of its writing: the old text, or both, never neither
#[test]
fn a_crash_at_any_step_keeps_what_it_was_typed_on() {
    for steps in 0.. {
        let w = world();
        let dir = w.dir.path().join("dev");
        let mut c = w.c;
        let v1 = c.put("notes.txt", b"v1").unwrap();
        let faults = Arc::new(Faults::default());
        c.faults = Some(faults.clone());
        faults.crash_after(steps);
        let done = c.put_on("notes.txt", b"v2", Some(v1)).is_ok();
        assert!(done || faults.crashed());
        drop(c);
        let c = Client::open(&dir).unwrap();
        let held = c.get("notes.txt").unwrap();
        assert!(held == b"v2" || (!done && held == b"v1"), "after {steps} steps: {held:?}");
        if done {
            assert!(steps > 0, "the faults are not wired in");
            break;
        }
    }
}

#[test]
fn a_name_that_climbs_out_is_refused() {
    let mut w = world();
    for bad in ["..", "../out", "a/../../out", "a//b", "/abs", "trail/", "", ".", "a/./b", "a\\..\\b", "nul\0byte"] {
        assert!(!safe_name(bad.as_bytes()), "{bad:?} passed");
        assert!(w.c.put_on(bad, b"x", None).is_err(), "put_on {bad:?}");
    }
    for good in ["a", "a/b c.txt", "Ünïcode/名前.jpg", "..hidden", "a/.config"] {
        assert!(safe_name(good.as_bytes()), "{good:?} refused");
        w.c.put_on(good, b"x", None).unwrap();
    }
}

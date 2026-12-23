// What the drive needs of storage (docs/design/files-drive.md, What storage
// needs for it, and Threats): renames as one change, saves on a known
// version, empty folders, staged big saves.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::catalog::read_log;
use commonty_storage::client::{safe_name, Client};
use commonty_storage::keys::Keys;
use commonty_storage::staging;
use std::io::Write;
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

fn records(c: &Client) -> usize {
    read_log(&std::fs::read(c.dir().join("log")).unwrap(), c.cat.snapshot).0.len()
}

fn bundle_bytes(c: &Client) -> u64 {
    c.cat.bundles.values().map(|b| b.len).sum()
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
    w.c.put("b.txt", b"new").unwrap();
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

// A big save staged while the client was out: bigger than one segment,
// still there after a quit, taken in as a version on its base, or a
// conflict when the name moved on
#[test]
fn a_staged_big_save_survives_a_quit_and_lands_on_its_base() {
    let w = world();
    let dev = w.c.dir().to_path_buf();
    let mut c = w.c;
    let base = c.put("video/clip.mov", b"old cut").unwrap();
    let moved = c.put("video/other.mov", b"other v1").unwrap();
    drop(c);
    // the client is out: staged with no secret, in odd-sized writes
    let big = data(staging::SEGMENT * 2 + 12_345, 9);
    let mut s = staging::stage(&dev, "video/clip.mov", Some(base), 1_000_001).unwrap();
    for part in big.chunks(333_333) {
        s.write_all(part).unwrap();
    }
    s.finish().unwrap();
    let mut s = staging::stage(&dev, "video/other.mov", Some(moved), 1_000_002).unwrap();
    s.write_all(b"other v2 from the drive").unwrap();
    s.finish().unwrap();
    // never plaintext on the disk
    for name in staging::items(&dev).unwrap() {
        let f = std::fs::read(dev.join(staging::STAGING).join(name)).unwrap();
        assert!(!f.windows(16).any(|x| x == &big[1000..1016]));
        assert!(!f.windows(9).any(|x| x == b"video/cli"));
    }
    // a writer cut off before it finished leaves nothing that is taken in
    let mut cut = staging::stage(&dev, "video/half.mov", None, 1_000_003).unwrap();
    cut.write_all(&big[..staging::SEGMENT + 10]).unwrap();
    std::mem::forget(cut);
    assert_eq!(staging::items(&dev).unwrap().len(), 2);
    // back: other.mov moved on meanwhile
    let mut c = Client::open(&dev).unwrap();
    c.clock = Some(1_000_010);
    c.put("video/other.mov", b"other v1b").unwrap();
    let keep = std::fs::read(dev.join(staging::STAGING).join(&staging::items(&dev).unwrap()[0])).unwrap();
    assert_eq!(c.take_inbox().unwrap(), 2);
    assert!(staging::items(&dev).unwrap().is_empty());
    assert_eq!(c.get("video/clip.mov").unwrap(), big);
    let h = c.history("video/clip.mov").unwrap();
    assert_eq!(h[1].version, base, "the staged save is the next version on its base");
    let others: Vec<_> = c.list().into_iter().filter(|l| l.path == "video/other.mov").collect();
    assert_eq!(others.len(), 2, "a conflict, not an overwrite");
    assert!(c.list().iter().all(|l| l.path != "video/half.mov"));
    // taken in again after a crash before it went: the same version, no copy
    std::fs::write(dev.join(staging::STAGING).join("0000000000f4240-again"), &keep).unwrap();
    let listed = c.list();
    assert_eq!(c.take_staged().unwrap(), 1);
    assert_eq!(c.list(), listed);
    // a staged file cut or changed on the disk is set aside, never taken in
    // short, and the saves after it still are
    let f = {
        let mut s = staging::stage(&dev, "video/t.mov", None, 1_000_020).unwrap();
        s.write_all(&big[..staging::SEGMENT + 5]).unwrap();
        let at = dev.join(staging::STAGING).join(s.finish().unwrap());
        let b = std::fs::read(&at).unwrap();
        std::fs::rename(&at, dev.join(staging::STAGING).join(".whole")).unwrap();
        b
    };
    let n = f.len();
    let mut flipped = f.clone();
    flipped[n / 2] ^= 1;
    for bad in [&f[..n - 100], &f[..n / 2], &flipped[..]] {
        std::fs::write(dev.join(staging::STAGING).join("0000000000f4240-bad"), bad).unwrap();
        let mut s = staging::stage(&dev, "after.txt", None, 1_000_030).unwrap();
        s.write_all(b"after").unwrap();
        s.finish().unwrap();
        assert_eq!(c.take_staged().unwrap(), 1, "only the good one");
        assert!(staging::items(&dev).unwrap().is_empty());
    }
    assert!(c.list().iter().all(|l| l.path != "video/t.mov"));
    assert_eq!(c.get("after.txt").unwrap(), b"after");
    drop(w.dir);
}

// The drive reads a file chunk by chunk with no client held: each chunk's
// name and length, its sealed bytes from the boxes, opened and held to its
// name; a sealed chunk changed anywhere (a box, the drive's own copy on
// the disk) never opens
#[test]
fn threat_altered_chunk_never_opens_through_a_plan() {
    let mut w = world();
    let body = data(3_000_000, 21);
    w.c.put("v.bin", &body).unwrap();
    w.c.sync().unwrap();
    w.c.reclaim_cache();
    let plans = w.c.plans_of(["v.bin", "missing"]);
    assert_eq!(plans.len(), 1);
    let p = plans.get("v.bin").unwrap();
    let chunks = p.chunks();
    assert_eq!(chunks.iter().map(|c| c.1).sum::<u64>(), body.len() as u64);
    let mut at = 0usize;
    for (i, (_, len)) in chunks.iter().enumerate() {
        assert!(!p.chunk_here(i), "on the boxes only");
        let sealed = p.sealed_chunk(i).unwrap();
        assert_eq!(p.open_chunk(i, &sealed).unwrap(), body[at..at + *len as usize]);
        let mut bad = sealed.clone();
        let last = bad.len() - 1;
        bad[last] ^= 1;
        assert!(p.open_chunk(i, &bad).is_err());
        if i > 0 {
            assert!(p.open_chunk(i - 1, &sealed).is_err(), "another chunk's bytes under its name");
        }
        at += *len as usize;
    }
}

// Only the saves named are taken in: the drive's own, which its worker
// commits itself, wait
#[test]
fn only_the_staged_saves_named_are_taken() {
    let w = world();
    let dev = w.c.dir().to_path_buf();
    let mut c = w.c;
    let mut s = staging::stage(&dev, "a.txt", None, 1_000_001).unwrap();
    s.write_all(b"left from before").unwrap();
    let before = s.finish().unwrap();
    let mut s = staging::stage(&dev, "b.txt", None, 1_000_002).unwrap();
    s.write_all(b"the drive's own").unwrap();
    s.finish().unwrap();
    assert_eq!(c.take_staged_named(&[before, "gone".into()]).unwrap(), 1);
    assert_eq!(names(&c), ["a.txt"]);
    assert_eq!(staging::items(&dev).unwrap().len(), 1);
    drop(w.dir);
}

// A file put in a space while the boxes were away, staged by the drive: the
// client never takes it into one's own files (the whole staging or by name);
// the drive finds it again after a restart, by its space, path and base,
// and reads its bytes back, each segment checked
#[test]
fn a_spaces_staged_save_is_the_drives_after_a_restart() {
    let w = world();
    let dev = w.c.dir().to_path_buf();
    let mut c = w.c;
    let record = "ac".repeat(32);
    let mut s = staging::stage(&dev, &staging::space_path(&record, "Family/photo.jpg"), None, 1_000_001).unwrap();
    s.write_all(b"not sent yet").unwrap();
    let staged = s.finish().unwrap();
    let mut s = staging::stage(&dev, "mine.txt", None, 1_000_002).unwrap();
    s.write_all(b"mine").unwrap();
    let mine = s.finish().unwrap();
    assert_eq!(staging::space_of(&staging::space_path(&record, "a/b.txt")), Some((record.as_str(), "a/b.txt")));
    assert_eq!(staging::space_of("a/b.txt"), None);
    assert_eq!(c.take_staged_named(&[staged.clone(), mine]).unwrap(), 1, "only one's own");
    assert_eq!(c.take_staged().unwrap(), 0);
    assert_eq!(names(&c), ["mine.txt"]);
    let found = c.staged_spaces().unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].name.as_str(), found[0].record.as_str(), found[0].path.as_str(), found[0].base), (staged.as_str(), record.as_str(), "Family/photo.jpg", None));
    let mut bytes = Vec::new();
    std::io::Read::read_to_end(&mut c.read_staged(&staged).unwrap(), &mut bytes).unwrap();
    assert_eq!(bytes, b"not sent yet");
    assert_eq!(staging::items(&dev).unwrap(), [staged]);
    drop(w.dir);
}

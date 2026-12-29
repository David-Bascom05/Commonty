use super::*;
use crate::testing::{again, alone, PIN};
use commonty_app_core::lock::Why;
use serde_json::json;

fn device(dir: &Path) -> Device {
    let d = alone(dir);
    d.unlock(Some(PIN)).unwrap();
    d.arranges.store(true, std::sync::atomic::Ordering::Relaxed);
    d
}
fn write(at: &Path, text: &str) {
    std::fs::create_dir_all(at.parent().unwrap()).unwrap();
    std::fs::write(at, text).unwrap();
}
// what is written now counts as whole an hour from now
fn look(d: &Device) {
    pass(&d.this_sitting().unwrap(), &[], now() as i64 + 3600).unwrap();
}
fn watch(d: &Device, folder: &Path) {
    change(&d.this_sitting().unwrap(), |k| { k.watched.add(vec![folder.into()]); Ok(()) }).unwrap();
}
fn all(d: &Device) -> Vec<(String, String)> {
    let c = d.read_copy().unwrap();
    crate::device::persons_files(&c).into_iter().map(|l| (l.name.clone(), String::from_utf8(c.get(&l.name).unwrap_or_default()).unwrap())).collect()
}
fn names(d: &Device) -> Vec<String> {
    all(d).into_iter().map(|f| f.0).collect()
}
fn arrange(d: &Device, action: Value) {
    d.files(&serde_json::from_value(action).unwrap()).unwrap();
}

#[test]
fn what_is_new_or_changed_comes_in_once_and_the_folder_is_only_read() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    for (n, t) in [("bill.txt", "bill"), ("2026/may/rent.txt", "rent"), (".hidden", "x"), ("half.txt.part", "x"), ("Thumbs.db", "x"), ("~$bill.docx", "x")] { write(&f.join(n), t); }
    let outside = src.path().join("secret.txt");
    write(&outside, "secret");
    std::os::unix::fs::symlink(&outside, f.join("link.txt")).unwrap();
    let d = device(tmp.path());
    watch(&d, &f);
    // one still being written waits
    pass(&d.this_sitting().unwrap(), &[], now() as i64).unwrap();
    assert!(names(&d).is_empty());
    for _ in 0..2 { look(&d); }
    assert_eq!(all(&d), [("Scans/2026/may/rent.txt".into(), "rent".into()), ("Scans/bill.txt".into(), "bill".into())]);
    assert_eq!(d.folders().unwrap()["folders"], json!([{ "at": 0, "name": "Scans" }]));

    // changed there: the next version, the one before kept
    write(&f.join("bill.txt"), "bill, paid");
    look(&d);
    assert_eq!(all(&d)[1].1, "bill, paid");
    d.with_client(|c| { assert_eq!((c.heads_of("Scans/bill.txt").len(), c.versions_of("Scans/bill.txt").len()), (1, 2)); Ok(()) }).unwrap();
    // changed there and in Files: both are kept
    d.save_file("Scans/bill.txt", b"mine").unwrap();
    write(&f.join("bill.txt"), "bill, paid twice");
    look(&d);
    let two: BTreeSet<String> = all(&d).into_iter().map(|f| f.1).collect();
    assert_eq!(two, ["bill, paid twice", "mine", "rent"].map(String::from).into());

    // deleted there it stays; deleted in Files it stays away until it is changed there
    std::fs::remove_dir_all(f.join("2026")).unwrap();
    look(&d);
    assert!(names(&d).contains(&"Scans/2026/may/rent.txt".into()));
    write(&f.join("note.txt"), "note");
    look(&d);
    arrange(&d, json!({ "do": "delete", "names": ["Scans/note.txt"] }));
    look(&d);
    assert!(!names(&d).contains(&"Scans/note.txt".into()));
    write(&f.join("note.txt"), "note, longer");
    look(&d);
    assert!(all(&d).contains(&("Scans/note.txt".into(), "note, longer".into())));

    // no longer looked through: nothing more comes, what is there stays
    let before = names(&d);
    d.folders_stop(0).unwrap();
    write(&f.join("late.txt"), "late");
    look(&d);
    assert_eq!((names(&d), d.folders().unwrap()["folders"].clone()), (before, json!([])));
    assert_eq!(std::fs::read(f.join("bill.txt")).unwrap(), b"bill, paid twice");
}

#[test]
fn what_was_renamed_in_files_is_followed_there() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    for (n, t) in [("bill.txt", "bill"), ("2026/rent.txt", "rent")] { write(&f.join(n), t); }
    let d = device(tmp.path());
    watch(&d, &f);
    look(&d);
    arrange(&d, json!({ "do": "rename", "name": "Scans/bill.txt", "to": "Scans/bill of May.txt" }));
    write(&f.join("bill.txt"), "bill, paid");
    look(&d);
    assert_eq!(all(&d), [("Scans/2026/rent.txt".into(), "rent".into()), ("Scans/bill of May.txt".into(), "bill, paid".into())]);
    // the folder, and one in it: what is new goes into them
    arrange(&d, json!({ "do": "rename", "name": "Scans/", "to": "Papers/" }));
    arrange(&d, json!({ "do": "rename", "name": "Papers/2026/", "to": "Papers/This year/" }));
    for (n, t) in [("new.txt", "new"), ("2026/tax.txt", "tax"), ("2026/more/deep.txt", "deep")] { write(&f.join(n), t); }
    look(&d);
    assert_eq!(names(&d), ["Papers/This year/more/deep.txt", "Papers/This year/rent.txt", "Papers/This year/tax.txt", "Papers/bill of May.txt", "Papers/new.txt"]);
    // thrown away there: only what is new makes it again
    arrange(&d, json!({ "do": "delete", "names": ["Papers/"] }));
    write(&f.join("after.txt"), "after");
    look(&d);
    assert_eq!(names(&d), ["Scans/after.txt"]);
}

// a scanner calls each one scan.pdf: the next is no version of the last, by
// whatever name the person has that in Files
#[test]
fn another_document_under_an_old_name_is_a_file_of_its_own() {
    for (renamed, in_place) in [(false, false), (true, false), (false, true), (true, true)] {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let f = src.path().join("Scans/scan.txt");
        write(&f, "the lease of the house");
        let d = device(tmp.path());
        watch(&d, &src.path().join("Scans"));
        look(&d);
        let first = if renamed { "Scans/Lease.txt" } else { "Scans/scan.txt" };
        if renamed { arrange(&d, json!({ "do": "rename", "name": "Scans/scan.txt", "to": first })); }
        let next = |what: &str| {
            if !in_place { std::fs::remove_file(&f).unwrap(); }
            write(&f, what);
            look(&d);
        };
        next("a bill for the water");
        let second = if renamed { "Scans/scan.txt" } else { "Scans/scan (2).txt" };
        let two = [(first.to_string(), "the lease of the house".to_string()), (second.into(), "a bill for the water".into())];
        assert_eq!(all(&d).into_iter().collect::<BTreeSet<_>>(), two.clone().into(), "renamed {renamed}, in place {in_place}");
        // and a third; then what is added to that one is its next version
        next("minutes of the meeting");
        next("minutes of the meeting, signed");
        let had = all(&d);
        assert!(had.len() == 3 && two.iter().all(|t| had.contains(t)) && had.iter().any(|h| h.1 == "minutes of the meeting, signed"), "{had:?}");
        // the app was killed before any of it was noted: nothing is in twice
        change(&d.this_sitting().unwrap(), |k| { *k = Kept::default(); k.watched.add(vec![f.parent().unwrap().into()]); Ok(()) }).unwrap();
        look(&d);
        assert_eq!(all(&d), had);
    }
}

// the bytes it would be compared with are on a box that is away, or damaged for
// good: the next scan is saved over it on the disk, so it comes in at once
#[test]
fn one_whose_old_bytes_cannot_be_read_comes_in_as_a_file_of_its_own() {
    use crate::testing::{let_go, until_whole, with_slow_box};
    for damaged in [false, true] {
        let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        let f = src.path().join("Scans/scan.txt");
        // large enough not to be kept in the list itself
        let scan = |what: &str| format!("{what}\n").repeat(20_000);
        write(&f, &scan("the lease"));
        let (d, slow) = with_slow_box(tmp.path());
        watch(&d, &src.path().join("Scans"));
        look(&d);
        until_whole(&d);
        assert!(let_go(tmp.path()) > 0);
        if damaged { slow.names("").iter().for_each(|n| slow.take(n)) } else { slow.off(true) }
        for (n, what) in ["a bill", "the minutes"].into_iter().enumerate() {
            write(&f, &scan(what));
            look(&d);
            let had = all(&d);
            assert!(had.len() == n + 2 && had.iter().any(|h| h.1 == scan(what)), "damaged {damaged}: {what}: {:?}, {}", names(&d), d.folders().unwrap()["failed"]);
        }
        slow.off(false);
        if !damaged {
            // asked as after a restart: one that failed is else left alone for 30 seconds
            d.with_client_mut(|c| { c.attach(crate::testing::PLACE, "r", "h", "box", slow.clone()); Ok(()) }).unwrap();
            assert!(all(&d).contains(&("Scans/scan.txt".into(), scan("the lease"))), "the lease is gone");
        }
    }
}

#[test]
fn nothing_in_files_is_written_over_and_nothing_comes_twice() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    for (n, t) in [("same.txt", "same"), ("other.txt", "theirs")] { write(&f.join(n), t); }
    let d = device(tmp.path());
    d.save_file("Scans/same.txt", b"same").unwrap();
    d.save_file("Scans/other.txt", b"mine").unwrap();
    watch(&d, &f);
    look(&d);
    let had = [("Scans/other (2).txt", "theirs"), ("Scans/other.txt", "mine"), ("Scans/same.txt", "same")].map(|(n, t)| (n.to_string(), t.to_string()));
    assert_eq!(all(&d), had);
    // the one with the same bytes is the one there: its next version goes on it
    write(&f.join("same.txt"), "same, longer");
    look(&d);
    assert_eq!(all(&d)[2], ("Scans/same.txt".into(), "same, longer".into()));
    // the app was killed before it was noted: nothing is in twice
    change(&d.this_sitting().unwrap(), |k| { *k = Kept::default(); k.watched.add(vec![f.clone()]); Ok(()) }).unwrap();
    std::fs::remove_file(f.join("other.txt")).unwrap();
    look(&d);
    assert_eq!(names(&d), ["Scans/other (2).txt", "Scans/other.txt", "Scans/same.txt"]);
}

#[test]
fn what_is_known_is_sealed_and_goes_on_after_a_restart() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    write(&f.join("bill.txt"), "bill");
    let d = device(tmp.path());
    watch(&d, &f);
    look(&d);
    let kept = std::fs::read(tmp.path().join(KEPT)).unwrap();
    assert!(!["Scans", "bill"].iter().any(|w| kept.windows(w.len()).any(|k| k == w.as_bytes())));
    d.lock(Why::Asked);
    assert_eq!(d.folders(), Err("locked".into()));
    assert!(d.folders_add(vec![f.clone()], &[]).is_err() && d.folders_stop(0).is_err());
    drop(d);
    let d = again(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    look(&d);
    assert_eq!(names(&d), ["Scans/bill.txt"]);
    write(&f.join("bill.txt"), "bill, paid");
    look(&d);
    assert_eq!(all(&d), [("Scans/bill.txt".into(), "bill, paid".into())]);
}

#[test]
fn files_never_comes_into_itself_and_no_file_is_in_two_folders() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let d = device(&tmp.path().join("app"));
    let (home, mount) = (src.path().join("home"), src.path().join("home/Commonty"));
    for (n, t) in [("notes.txt", "notes"), ("Commonty/Files/loop.txt", "loop"), ("Work/plan.txt", "plan")] { write(&home.join(n), t); }
    let never = [mount.clone()];
    assert!(d.folders_add(vec!["/".into()], &never).unwrap_err().contains("whole disk"));
    let refused = |p: &Path| d.folders_add(vec![p.into()], &never).unwrap_err();
    assert!(refused(&mount.join("Files")).contains("own folder") && refused(&tmp.path().join("app")).contains("own folder"));
    std::os::unix::fs::symlink(&mount, src.path().join("other way")).unwrap();
    assert!(refused(&src.path().join("other way")).contains("own folder"));
    change(&d.this_sitting().unwrap(), |k| { k.watched.add(vec![home.clone()]); Ok(()) }).unwrap();
    assert!(refused(&home.join("Work")).contains("looked through already"));
    assert!(refused(src.path()).contains("Stop it first"));
    assert_eq!(d.folders().unwrap()["folders"].as_array().unwrap().len(), 1);
    pass(&d.this_sitting().unwrap(), &never, now() as i64 + 3600).unwrap();
    assert_eq!(names(&d), ["home/Work/plan.txt", "home/notes.txt"]);
}

#[test]
fn one_that_cannot_be_read_is_said_and_the_rest_come() {
    use std::os::unix::ffi::OsStrExt;
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    write(&f.join("bill.txt"), "bill");
    std::fs::write(f.join(std::ffi::OsStr::from_bytes(b"bad\xff.txt")), "x").unwrap();
    let d = device(tmp.path());
    watch(&d, &f);
    look(&d);
    assert_eq!(names(&d), ["Scans/bill.txt"]);
    let failed = d.folders().unwrap()["failed"].to_string();
    assert!(failed.contains("a name this app cannot read"), "{failed}");
}

#[test]
fn one_that_changes_while_it_is_read_does_not_go_in() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("log.txt");
    write(&f, "half");
    let d = device(tmp.path());
    let s = d.this_sitting().unwrap();
    let m = std::fs::metadata(&f).unwrap();
    let modified = m.modified().unwrap().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() as i64;
    let new = New { path: f.clone(), name: "log.txt".into(), size: 4, modified, sha256: String::new() };
    let mut whole = Whole { from: File::open(&f).unwrap(), new: &new, sitting: &s, read: 0 };
    write(&f, "half and the rest");
    assert!(whole.read_to_end(&mut Vec::new()).is_err());
    let taken = Taking { sitting: &s, folders: vec![src.path().into()], never: vec![], got: RefCell::default(), dirs: RefCell::default(),
        taken: RefCell::default(), unread: RefCell::default(), full: Cell::new(false), new: Cell::new(false), noted: Cell::new((Instant::now(), Duration::ZERO)) };
    assert!(taken.take(new).unwrap_err().contains("changed while it was read"));
    assert!(names(&d).is_empty());
}

// how long a large folder takes, and a look that finds nothing new:
// cargo test --release -p commonty-app-device many_files_come_in -- --ignored --nocapture
#[test]
#[ignore]
fn many_files_come_in() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    for i in 0..5000 { write(&f.join(format!("{}/{i}.txt", i % 100)), &format!("file {i}")); }
    let d = device(tmp.path());
    watch(&d, &f);
    for what in ["all new", "nothing new"] {
        let began = Instant::now();
        look(&d);
        println!("{what}: {:?}", began.elapsed());
    }
    assert_eq!(names(&d).len(), 5000);
}

#[test]
fn with_no_room_the_pass_ends_and_the_rest_come_later() {
    let (tmp, src) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let f = src.path().join("Scans");
    for n in ["a.txt", "b.txt", "c.txt"] { write(&f.join(n), &n.repeat(1000)); }
    let d = device(tmp.path());
    let limit = |l: Option<u64>| d.with_client_mut(|c| { c.limit = l; Ok(()) }).unwrap();
    watch(&d, &f);
    limit(Some(1));
    look(&d);
    assert_eq!((names(&d).len(), d.folders().unwrap()["failed"].as_array().unwrap().len()), (0, 1));
    limit(None);
    look(&d);
    assert_eq!(names(&d), ["Scans/a.txt", "Scans/b.txt", "Scans/c.txt"]);
}

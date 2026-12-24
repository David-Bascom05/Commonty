//! One program at a time works on a device's folder. The other program here is
//! this test binary again, holding the folder until its input closes.

use commonty_storage::Client;
use std::io::{BufRead, BufReader, Read};
use std::process::{Child, Command, Stdio};

const HOLD: &str = "COMMONTY_TEST_HOLD";

// run by `another_program_on_the_folder_is_refused` in a process of its own
#[test]
fn the_other_program() {
    let Some(dir) = std::env::var_os(HOLD) else { return };
    let held = Client::open(dir.as_ref()).unwrap();
    println!("\nholding");
    let _ = std::io::stdin().read_to_end(&mut Vec::new());
    drop(held);
}

fn other_program(dir: &std::path::Path) -> Child {
    let mut child = Command::new(std::env::current_exe().unwrap())
        .args(["the_other_program", "--exact", "--nocapture"])
        .env(HOLD, dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    // left with the child: it writes its result there when it ends
    let out = BufReader::new(child.stdout.as_mut().unwrap());
    assert!(out.lines().any(|l| l.unwrap().ends_with("holding")), "it never opened the folder");
    child
}

#[test]
fn another_program_on_the_folder_is_refused() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    drop(Client::init(&dir, "laptop").unwrap());

    let mut child = other_program(&dir);
    let refused = Client::open(&dir).err().expect("opened beside another program").to_string();
    assert!(refused.contains("in use by") && refused.contains(&format!("process {}", child.id())), "{refused}");

    // killed, with nothing of its own run on the way out
    child.kill().unwrap();
    child.wait().unwrap();
    Client::open(&dir).unwrap();
}

#[test]
fn one_program_may_open_its_folder_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let first = Client::init(&dir, "laptop").unwrap();
    let second = Client::open(&dir).unwrap();
    drop(first);
    drop(second);
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

// Another program is being started, slowly, when this one closes its folder
// and opens it again (a lock and an unlock of the app): it is not in its own way
#[cfg(unix)]
#[test]
fn a_program_being_started_is_in_nobodys_way() {
    use std::os::unix::process::CommandExt;
    let tmp = tempfile::tempdir().unwrap();
    let held = commonty_storage::folder::hold(tmp.path()).unwrap();
    let mut c = std::process::Command::new("true");
    // SAFETY: only waits, between fork and exec
    unsafe {
        c.pre_exec(|| {
            std::thread::sleep(std::time::Duration::from_millis(400));
            Ok(())
        });
    }
    let starting = std::thread::spawn(move || c.status().unwrap());
    std::thread::sleep(std::time::Duration::from_millis(150));
    drop(held);
    let again = commonty_storage::folder::hold(tmp.path());
    assert!(!starting.is_finished(), "the program had started already: nothing tested");
    assert!(again.is_ok(), "{:?}", again.err());
    starting.join().unwrap();
}

// A client that goes by a panic, or that was never whole, lets go as well
#[test]
fn a_panic_or_a_failed_opening_lets_the_folder_go() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    drop(Client::init(&dir, "laptop").unwrap());
    let opened = dir.clone();
    let panicked = std::panic::catch_unwind(move || {
        let _c = Client::open(&opened).unwrap();
        panic!("in the middle of its work");
    });
    assert!(panicked.is_err());
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());

    let catalog = std::fs::read(dir.join("catalog")).unwrap();
    std::fs::write(dir.join("catalog"), b"not a catalog").unwrap();
    assert!(Client::open(&dir).is_err());
    std::fs::write(dir.join("catalog"), catalog).unwrap();
    let mut child = other_program(&dir);
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
}

// An app's lock does not wait for a sync under way, so an unlock can open the
// folder while the client before is still at work
#[test]
fn only_the_newest_client_writes_in_a_folder() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let mut first = Client::init(&dir, "laptop").unwrap().0;
    first.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
    first.put("first", b"first").unwrap();
    let taken = first.sync_take().unwrap();
    assert!(!first.replaced());

    let mut second = Client::open(&dir).unwrap();
    second.put("second", b"second").unwrap();
    assert!(first.replaced() && first.read_copy().replaced() && !second.replaced());

    let files = || -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut all = std::collections::BTreeMap::new();
        let mut dirs = vec![tmp.path().to_path_buf()];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() { dirs.push(p) } else { let b = std::fs::read(&p).unwrap(); all.insert(p, b); }
            }
        }
        all
    };
    let before = files();
    assert!(first.put("late", b"late").is_err());
    assert!(first.save().is_err());
    assert!(first.send_catalog(first.writes().now().count).is_err());
    assert!(first.sync().is_err());
    assert_eq!(first.reclaim_cache(), 0);
    let same = before == files();
    assert!(same, "the client before changed a file here or on the box");

    // what the first took from the boxes the second does not have
    assert!(second.sync_finish(taken).is_err());
    second.put("third", b"third").unwrap();
    second.sync().unwrap();
    drop((first, second));
    let again = Client::open(&dir).unwrap();
    for n in ["first", "second", "third"] {
        assert_eq!(again.get(n).unwrap(), n.as_bytes());
    }
}

// The pieces are on the box when the client that sent them is no longer the
// folder's: the new one finishes the upload, or sends it again, and nothing
// the first does afterwards takes the pieces away
#[test]
fn an_upload_under_way_is_the_new_clients_to_finish() {
    for direct in [false, true] {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("device");
        let (mut first, recovery) = Client::init(&dir, "laptop").unwrap();
        first.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
        first.sync().unwrap();
        let mut d = first.direct_begin().unwrap();
        let up = if direct {
            first.direct_file(&mut d, "sent", 4).unwrap();
            assert!(first.direct_add(&mut d, b"sent").unwrap().is_none());
            first.direct_last(&mut d).unwrap()
        } else {
            first.put("sent", b"sent").unwrap();
            first.seal_open().unwrap();
            first.take_upload().unwrap()
        };
        let p = up.prepare().unwrap();
        assert!(first.start_upload(&p).unwrap());
        p.send().unwrap();

        let mut second = Client::open(&dir).unwrap();
        second.finish_upload(p).unwrap();
        if direct { second.direct_commit(d).unwrap(); }
        assert_eq!(second.waiting_uploads(), 0);
        // its own look for pieces nobody lists, and a whole sync
        first.clean_strays();
        assert!(first.sync().is_err());
        assert!(second.send_catalog(second.writes().now().count).unwrap());

        let mut other = Client::recover(&tmp.path().join("other"), "phone", &recovery).unwrap();
        other.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
        other.sync().unwrap();
        assert_eq!(other.get("sent").unwrap(), b"sent", "direct: {direct}");
    }
}

// The first took the upload's end for itself, on the box and nowhere else: the
// new client has it still to send, and sends it
#[test]
fn an_upload_the_client_before_could_not_note_goes_again() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let (mut first, recovery) = Client::init(&dir, "laptop").unwrap();
    first.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
    first.put("sent", b"sent").unwrap();
    first.seal_open().unwrap();
    let p = first.take_upload().unwrap().prepare().unwrap();
    assert!(first.start_upload(&p).unwrap());
    p.send().unwrap();
    let mut second = Client::open(&dir).unwrap();
    assert!(first.finish_upload(p).is_err());
    assert_eq!(second.waiting_uploads(), 1);
    second.flush().unwrap();
    first.clean_strays();
    second.sync().unwrap();
    let mut other = Client::recover(&tmp.path().join("other"), "phone", &recovery).unwrap();
    other.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
    other.sync().unwrap();
    assert_eq!(other.get("sent").unwrap(), b"sent");
}

// A box that holds other content under a piece's name has the bundle go under
// a new one: the new client's to do, and the one before changes nothing
#[test]
fn a_new_name_for_a_bundle_is_the_new_clients_to_give() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let mut first = Client::init(&dir, "laptop").unwrap().0;
    first.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
    first.put("sent", b"sent").unwrap();
    first.seal_open().unwrap();
    first.save().unwrap();
    let p = first.take_upload().unwrap().prepare().unwrap();
    let mut second = Client::open(&dir).unwrap();
    let cached = || -> std::collections::BTreeSet<_> { std::fs::read_dir(dir.join("cache")).unwrap().map(|e| e.unwrap().file_name()).collect() };
    let before = cached();
    let taken = commonty_storage::Error::Io(std::io::Error::other(commonty_storage::stripe::OTHER_PIECE));
    assert!(first.upload_failed(&p, &taken).is_err());
    assert_eq!(cached(), before);
    second.upload_failed(&p, &taken).unwrap();
    assert!(cached().is_disjoint(&before), "the bundle has a new name");
    second.sync().unwrap();
    assert_eq!(second.waiting_uploads(), 0);
    drop((first, second));
    assert_eq!(Client::open(&dir).unwrap().get("sent").unwrap(), b"sent");
}

// A box in a folder that does not open while the device's files are opened is
// tried again at the next sync, not at the next opening
#[test]
fn a_box_folder_that_did_not_open_is_tried_again_at_a_sync() {
    let tmp = tempfile::tempdir().unwrap();
    let (dir, is, away) = (tmp.path().join("device"), tmp.path().join("box/commonty-box"), tmp.path().join("away"));
    let mut c = Client::init(&dir, "laptop").unwrap().0;
    c.add_box(&tmp.path().join("box"), "r", "h", "box").unwrap();
    c.put("sent", b"sent").unwrap();
    c.save().unwrap();
    drop(c);
    std::fs::rename(&is, &away).unwrap();
    let mut c = Client::open(&dir).unwrap();
    assert!(!c.sync().is_ok_and(|r| r.published > 0));
    std::fs::rename(&away, &is).unwrap();
    c.sync().unwrap();
    assert_eq!(c.waiting_uploads(), 0);
}

// Only an opening takes the turn: a copy to read from, and a save beside a
// locked client, leave it with the client
#[test]
fn reading_beside_a_client_leaves_it_its_turn() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("device");
    let mut c = Client::init(&dir, "laptop").unwrap().0;
    c.put("a", b"a").unwrap();
    let copy = c.read_copy();
    assert_eq!(copy.get("a").unwrap(), b"a");
    drop(copy.plans(&[""]));
    commonty_storage::inbox::save_locked(&dir, "b", b"b", 1).unwrap();
    commonty_storage::inbox::unread_read(&dir).unwrap();
    assert!(!c.replaced() && !copy.replaced());
    assert_eq!(c.take_inbox().unwrap(), 1);
    c.save().unwrap();
    drop(c);
    assert_eq!(Client::open(&dir).unwrap().get("b").unwrap(), b"b");
}

// A device set up again: new storage takes the old one's place under its name
// while a client of the old one is still at work (the app's sign_in_again)
#[test]
fn a_client_of_storage_since_replaced_writes_nothing_into_the_new() {
    for late in ["before the new one opens", "after it saved"] {
        let tmp = tempfile::tempdir().unwrap();
        let [live, staged, old] = ["storage", "staged", "old"].map(|n| tmp.path().join(n));
        let mut first = Client::init(&live, "laptop").unwrap().0;
        first.put("theirs", b"theirs").unwrap();
        let mut new = Client::init(&staged, "laptop").unwrap().0;
        new.put("mine", b"mine").unwrap();
        drop(new);
        drop(commonty_storage::folder::hold(&live).unwrap());
        std::fs::rename(&live, &old).unwrap();
        std::fs::rename(&staged, &live).unwrap();
        let mut write = || assert!(first.save().is_err() && first.put("late", b"late").is_err(), "{late}");
        if late.starts_with("before") { write() }
        let mut new = Client::open(&live).unwrap();
        new.put("saved", b"saved").unwrap();
        write();
        drop(new);
        let again = Client::open(&live).unwrap();
        assert_eq!((again.get("mine").unwrap(), again.get("saved").unwrap()), (b"mine".to_vec(), b"saved".to_vec()), "{late}");
        assert!(again.get("theirs").is_err() && again.get("late").is_err(), "{late}");
    }
}

//! Folder backups through the real storage client, with boxes in memory: what
//! commonty-app-backup promises the window.
use commonty_app_backup::folders::{back_up, find, path_bytes, scan, Outcome, Plan};
use commonty_app_backup::place::origin;
use commonty_app_backup::progress::Progress;
use commonty_app_backup::store::{ClientStore, Lend, Sink};
use commonty_backup::check::{plan_for, read_back, record_check, chunks_to_read, ReadBackPlan};
use commonty_backup::files::{restore_backup, restore_entry, Put};
use commonty_backup::snapshot::{load, CheckKind, Snapshot};
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use std::path::Path;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Arc, Mutex};
use std::time::Duration;

type Shared = Arc<Mutex<Client>>;

struct World {
    dir: tempfile::TempDir,
    c: Shared,
    boxes: Vec<Arc<MemStore>>,
    master: [u8; 32],
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = tempfile::tempdir().unwrap();
    let (mut c, rk) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let master = *Keys::from_recovery(&rk).unwrap().master();
    let boxes: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { dir, c: Arc::new(Mutex::new(c)), boxes, master }
}

fn store(c: &Shared) -> ClientStore {
    let c = c.clone();
    let lend: Lend = Arc::new(move |f| {
        f(&mut c.lock().unwrap());
        Ok(())
    });
    let mut s = ClientStore::new(lend);
    s.retry = Duration::from_millis(20);
    s
}

fn write(p: &Path, data: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, data).unwrap();
}

fn noise(n: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn plan(w: &World) -> Plan {
    Plan { folders: vec![w.dir.path().join("home")], exclude: vec![w.dir.path().join("dev")], ..Plan::default() }
}

fn home(w: &World) {
    let h = w.dir.path().join("home");
    write(&h.join("docs/a.txt"), b"hello");
    write(&h.join("docs/empty"), b"");
    write(&h.join("pics/big.jpg"), &noise(3_000_000, 1));
}

fn backup(w: &World, s: &mut ClientStore, time: u64, parent: Option<&Snapshot>) -> Outcome {
    let p = Progress::default();
    back_up(s, "laptop", time, &scan(&plan(w), &p), parent, true, &p).unwrap()
}

fn same(a: &Path, b: &Path) {
    for f in ["docs/a.txt", "docs/empty", "pics/big.jpg"] {
        assert_eq!(std::fs::read(a.join(f)).unwrap(), std::fs::read(b.join(f)).unwrap(), "{f}");
    }
}

#[test]
fn a_backup_of_folders_comes_back_whole_on_another_device() {
    let w = world();
    home(&w);
    let mut s = store(&w.c);
    let one = backup(&w, &mut s, 100, None);
    // a second one, over the first
    write(&w.dir.path().join("home/docs/a.txt"), b"hello again");
    backup(&w, &mut s, 200, Some(&one.snapshot));
    w.c.lock().unwrap().sync().unwrap();

    let d = tempfile::tempdir().unwrap();
    let mut phone = Client::create(&d.path().join("dev"), "phone", Keys::from_master(w.master)).unwrap();
    attach(&mut phone, &w.boxes);
    phone.sync().unwrap();
    let phone = store(&Arc::new(Mutex::new(phone)));
    let to = d.path().join("to");
    std::fs::create_dir(&to).unwrap();
    let r = restore_backup(&phone, "laptop", "200", &to).unwrap();
    assert!(r.whole(), "{:?}", r.left_out);
    assert_eq!(r.files, 3);
    same(&w.dir.path().join("home"), &to.join("home"));

    // the older version of one file, back where it was
    let old = load(&s, "laptop", "100").unwrap();
    let names = [b"docs".to_vec(), b"a.txt".to_vec()];
    let e = find(&s, &old.roots[0], &names).unwrap().unwrap();
    let dir = origin(&old.roots[0].path, &names).unwrap();
    assert_eq!(path_bytes(&dir), path_bytes(&w.dir.path().join("home").join("docs")));
    assert!(restore_entry(&s, &e, &dir, Put::Back).unwrap().whole());
    assert_eq!(std::fs::read(w.dir.path().join("home/docs/a.txt")).unwrap(), b"hello");
}

// With the app's uploader the commit waits until the bundles are up, and the
// client is free meanwhile
#[test]
fn a_backup_is_listed_only_once_it_is_on_the_boxes() {
    let w = world();
    home(&w);
    w.c.lock().unwrap().upload_elsewhere = true;
    let mut s = store(&w.c);
    let stop = s.stop.clone();
    std::thread::scope(|t| {
        let run = t.spawn(|| backup(&w, &mut s, 100, None));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!run.is_finished());
        assert!(w.c.lock().unwrap().backup_list().is_empty());
        // the uploader comes by again and again, as in the app
        for _ in 0..500 {
            {
                let mut c = w.c.lock().unwrap();
                c.upload_elsewhere = false;
                c.flush().unwrap();
                c.upload_elsewhere = true;
            }
            if run.is_finished() {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        // one that still waits ends with an error, and the test with it
        stop.store(true, SeqCst);
        run.join().unwrap();
    });
    assert_eq!(w.c.lock().unwrap().backup_list().len(), 1);
}

#[test]
fn a_stop_while_the_last_bundles_wait_commits_nothing_and_the_next_backup_does() {
    let w = world();
    home(&w);
    w.c.lock().unwrap().upload_elsewhere = true;
    let mut s = store(&w.c);
    s.stop.store(true, SeqCst);
    let p = Progress::default();
    assert!(back_up(&mut s, "laptop", 100, &scan(&plan(&w), &p), None, true, &p).is_err());
    assert!(w.c.lock().unwrap().backup_list().is_empty());
    s.stop.store(false, SeqCst);
    w.c.lock().unwrap().upload_elsewhere = false;
    backup(&w, &mut s, 200, None);
    let c = w.c.lock().unwrap();
    assert_eq!(c.backup_list().len(), 1);
    // the upload given up holds nothing any more
    assert!(c.backup_sessions().unwrap().is_empty());
}

#[test]
fn a_check_tells_damage_from_a_box_that_is_away_and_every_device_sees_it() {
    let w = world();
    home(&w);
    let mut s = store(&w.c);
    let mut snap = backup(&w, &mut s, 100, None).snapshot;
    assert_eq!(plan_for(&snap, false), ReadBackPlan::Added);
    // a store that has only listed the backup, as after a restart
    let mut s = store(&w.c);
    load(&s, "laptop", "100").unwrap();
    let ids = chunks_to_read(&s, &snap, ReadBackPlan::Full, None).unwrap();
    assert!(ids.len() > 2);

    for b in &w.boxes {
        b.offline.store(true, SeqCst);
    }
    let rb = read_back(&s, &ids).unwrap();
    assert!(rb.bad.is_empty() && rb.unknown.len() == ids.len());
    for b in &w.boxes {
        b.offline.store(false, SeqCst);
    }

    let rb = read_back(&s, &ids).unwrap();
    assert!(rb.bad.is_empty() && rb.unknown.is_empty());
    assert!(record_check(&mut s, &mut snap, CheckKind::Full, &rb, 500).unwrap());
    assert!(load(&s, "laptop", "100").unwrap().fully_checked());

    for b in &w.boxes {
        for n in b.list("pieces/").unwrap() {
            b.delete(&n).unwrap();
        }
    }
    let rb = read_back(&s, &ids).unwrap();
    assert!(!rb.bad.is_empty());
    assert!(record_check(&mut s, &mut snap, CheckKind::Full, &rb, 600).unwrap());
    let again = load(&store(&w.c), "laptop", "100").unwrap();
    assert!(again.is_damaged());
    // the commit's own, and both of these
    assert_eq!(again.checks.len(), 3);

    // this device still had a copy of what was lost: it goes up again, and
    // the next check finds the backup whole
    w.c.lock().unwrap().flush().unwrap();
    let rb = read_back(&s, &ids).unwrap();
    assert!(rb.bad.is_empty() && rb.unknown.is_empty());
    assert!(record_check(&mut s, &mut snap, CheckKind::Full, &rb, 700).unwrap());
    assert!(!load(&s, "laptop", "100").unwrap().is_damaged());
}

// All of a backup is gone from the boxes and from here. The next one is made
// all the same, reads every file though none changed, and is whole
#[test]
fn the_next_backup_sends_again_what_the_boxes_lost() {
    let w = world();
    home(&w);
    let mut s = store(&w.c);
    let mut one = backup(&w, &mut s, 100, None).snapshot;
    let ids = chunks_to_read(&s, &one, ReadBackPlan::Full, None).unwrap();
    for b in &w.boxes {
        for n in b.list("pieces/").unwrap() {
            b.delete(&n).unwrap();
        }
    }
    for f in std::fs::read_dir(w.dir.path().join("dev/cache")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
    let rb = read_back(&s, &ids).unwrap();
    assert_eq!(rb.bad.len(), ids.len());
    // its record is gone with the rest: the check is told to storage all the same
    let _ = record_check(&mut s, &mut one, CheckKind::Full, &rb, 600);
    let next = backup(&w, &mut s, 700, Some(&one)).snapshot;
    assert!(next.left_out.is_empty());
    let to = w.dir.path().join("to");
    std::fs::create_dir(&to).unwrap();
    let r = restore_backup(&store(&w.c), "laptop", "700", &to).unwrap();
    assert!(r.whole(), "{r:?}");
    same(&w.dir.path().join("home"), &to.join("home"));
}

#[test]
fn a_record_names_only_what_its_upload_holds() {
    let w = world();
    home(&w);
    let mut s = store(&w.c);
    let one = backup(&w, &mut s, 100, None).snapshot;
    // chunks of the older backup, which this upload never pinned
    let up = s.begin().unwrap();
    let mut other = one.clone();
    other.time = "200".into();
    use commonty_backup::store::BackupStore;
    assert!(s.put_record("laptop", "200", &other.encode()).is_err());
    s.abort(&up).unwrap();
    assert_eq!(w.c.lock().unwrap().backup_list().len(), 1);
}

// Set up again, a computer writes its line before its first sync: the file it
// makes meets the account's, and neither takes the other's place
#[test]
fn what_was_chosen_before_a_forgotten_pin_goes_along() {
    use commonty_app_backup::again;
    use commonty_app_backup::settings::{load, DeviceInfo, SettingsFile};
    let w = world();
    let line = |c: &mut Client, id: &str, ids: &[&str], folders: &[&str]| {
        let (mut s, base) = load(c).unwrap();
        let d = s.devices.entry(id.into()).or_insert_with(|| DeviceInfo { name: "laptop".into(), ..DeviceInfo::default() });
        if !folders.is_empty() {
            d.folders = folders.iter().map(|f| f.to_string()).collect();
            (d.schedule.on, d.last_scheduled) = (true, 700);
        }
        let ids: Vec<String> = ids.iter().map(|i| i.to_string()).collect();
        let went = again::goes_along(&mut s, &ids, id);
        c.write_over(&s.bytes(), base).unwrap();
        went
    };
    let mut old = w.c.lock().unwrap();
    line(&mut old, "a1", &["a1"], &["/home/d/Docs"]);
    old.sync().unwrap();

    let d = tempfile::tempdir().unwrap();
    let mut new = Client::create(&d.path().join("dev"), "laptop", Keys::from_master(w.master)).unwrap();
    attach(&mut new, &w.boxes);
    assert!(!line(&mut new, "a2", &["a1", "a2"], &[]), "nothing is here before the first sync");
    new.sync().unwrap();
    assert_eq!(new.heads_of(commonty_app_backup::settings::PATH).len(), 2, "written apart");
    assert!(line(&mut new, "a2", &["a1", "a2"], &[]));
    new.sync().unwrap();
    old.sync().unwrap();
    for c in [&*old, &new] {
        let s = load(c).unwrap().0;
        let (one, two) = (&s.devices["a1"], &s.devices["a2"]);
        assert_eq!((two.folders.as_slice(), two.schedule.on, two.last_scheduled), (&["/home/d/Docs".to_string()][..], true, 700));
        assert!(one.schedule.on && one.was.is_empty(), "the old line stays as it was");
        assert_eq!(c.heads_of(commonty_app_backup::settings::PATH).len(), 1);
    }
}

//! A change told as failed is not there: not on this device, not after a
//! restart, and not on another device after the next sync. One told as done is.
use commonty_storage::boxes::{Faults, MemStore};
use commonty_storage::keys::Keys;
use commonty_storage::Client;
use commonty_storage_core::history::Policy;
use std::sync::Arc;
use tempfile::TempDir;

fn client(dir: &TempDir, name: &str, bs: &[Arc<MemStore>]) -> Client {
    let mut c = Client::create(&dir.path().join(name), name, Keys::from_master([5; 32])).unwrap();
    attach(&mut c, bs);
    c
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
    for (i, b) in bs.iter().enumerate() {
        c.attach(i as u64 + 1, "r", &format!("h{i}"), &format!("box{i}"), b.clone());
    }
}

// f's content, how many of its versions are kept, the files and folders
// listed, the folders' settings and which devices are gone for good
type Seen = (Option<Vec<u8>>, usize, Vec<String>, Vec<(String, (u64, u64))>, Vec<(String, Policy)>, usize);

fn seen(c: &Client) -> Seen {
    let kept = c.versions_of("f").iter().filter(|v| !c.is_forgotten(v.id)).count();
    let ratios = c.cat.ratios.iter().map(|s| (s.folder.clone(), s.value)).collect();
    let keep = c.cat.keep.iter().map(|s| (s.folder.clone(), s.value)).collect();
    let names = c.list().into_iter().map(|l| l.name).chain(c.folders().into_iter().map(|f| f + "/")).collect();
    (c.get("f").ok(), kept, names, ratios, keep, c.cat.retired.len())
}

type Change = fn(&mut Client) -> Result<(), commonty_storage::Error>;

// The change with one write step failing, alone or with all after it, for
// every step; then a restart, or a sync and a new device. And made again, it is done
fn at_every_step(change: Change) {
    for (restart, full) in [(true, false), (false, false), (true, true), (false, true)] {
        let mut failed = 0;
        for step in 0.. {
            let dir = TempDir::new().unwrap();
            let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
            let mut c = client(&dir, "laptop", &bs);
            // a version the history rules keep no longer, and another device
            c.set_keep("", Policy::KeepFor { secs: 10 }).unwrap();
            c.clock = Some(1_000_000);
            c.put("f", b"none").unwrap();
            c.put("f", b"one").unwrap();
            c.clock = Some(1_000_100);
            c.put("other", b"other").unwrap();
            c.sync().unwrap();
            client_synced(&dir, "phone", &bs);
            c.sync().unwrap();
            let before = seen(&c);
            let faults = Arc::new(Faults::default());
            c.faults = Some(faults.clone());
            let catalog = dir.path().join("laptop/catalog");
            let on_disk = std::fs::read(&catalog).unwrap();
            if full { faults.full_after(step) } else { faults.fail_after(step) }
            let done = change(&mut c).is_ok();
            let more = faults.armed();
            faults.disarm();
            // the new catalog in its place, and the flush of its name failed twice
            let renamed = full && !done && std::fs::read(&catalog).unwrap() != on_disk;
            let now = seen(&c);
            assert!(renamed || (now == before) != done, "step {step}: {now:?}");
            if restart {
                drop(c);
                c = Client::open(&dir.path().join("laptop")).unwrap();
                attach(&mut c, &bs);
                assert!(renamed || seen(&c) == now, "step {step}, restart: {:?}, not {now:?}", seen(&c));
            } else {
                c.sync().unwrap();
                assert_eq!(seen(&client_synced(&dir, "new", &bs)), now, "step {step}, a new device");
                if !done {
                    // only the save after it told as failed: that one again
                    if now == before { change(&mut c).unwrap() } else { c.save().unwrap() }
                    let after = seen(&c);
                    assert!(after != before);
                    drop(c);
                    c = Client::open(&dir.path().join("laptop")).unwrap();
                    attach(&mut c, &bs);
                    assert_eq!(seen(&c), after, "step {step}, made again");
                    c.sync().unwrap();
                    assert_eq!(seen(&client_synced(&dir, "newer", &bs)), after);
                }
            }
            failed += usize::from(!done);
            if more {
                break;
            }
        }
        assert!(failed > 1, "the faults are not wired in");
    }
}

fn client_synced(dir: &TempDir, name: &str, bs: &[Arc<MemStore>]) -> Client {
    let mut c = client(dir, name, bs);
    c.sync().unwrap();
    c
}

#[test]
fn a_purge_told_as_failed_never_happens() {
    at_every_step(|c| c.purge("f", "f").map(drop));
}

#[test]
fn a_save_told_as_failed_is_not_there() {
    at_every_step(|c| c.put("f", b"two").map(drop));
}

#[test]
fn a_rename_told_as_failed_leaves_both_names_as_they_were() {
    at_every_step(|c| c.rename("f", "g").map(drop));
    at_every_step(|c| c.rename("f", "other").map(drop));
    at_every_step(|c| c.rename_all(&[("f".into(), "in/f".into()), ("other".into(), "in/other".into())]).map(drop));
}

#[test]
fn a_folder_copies_and_a_deletion_of_many_told_as_failed_are_not_there() {
    at_every_step(|c| c.copy_all(&[("f".into(), "f2".into()), ("other".into(), "other2".into())]).map(drop));
    at_every_step(|c| c.make_folder("empty").map(drop));
    at_every_step(|c| c.delete_all(&["f".into(), "other".into()]).map(drop));
}

#[test]
fn versions_put_back_told_as_failed_are_not_there() {
    at_every_step(|c| {
        let old = c.versions_of("other").first().map(|v| v.id).unwrap();
        c.restore_all(&[("f".into(), old), ("third".into(), old)]).map(drop)
    });
}

#[test]
fn a_delete_told_as_failed_is_not_there() {
    at_every_step(|c| c.delete("f"));
}

// As the apps change a file: the change, then a save. What the two say
// together is what is there
#[test]
fn a_change_and_a_save_after_it_told_as_failed_are_not_there() {
    at_every_step(|c| c.put("f", b"two").and_then(|_| c.save()));
    at_every_step(|c| c.delete("f").and_then(|()| c.save()));
    at_every_step(|c| c.put_all(&[("f", Some(b"two")), ("g", Some(b"new"))]).and_then(|()| c.save()));
}

// Several in one, a file under another name among them: all of it or none
#[test]
fn several_changes_told_as_failed_are_not_there() {
    at_every_step(|c| {
        let one = c.get("f")?;
        c.put_all(&[("f", Some(b"two")), ("moved", Some(&one)), ("other", None), ("more", Some(b"more"))])
    });
}

#[test]
fn several_changes_with_one_refused_change_nothing() {
    let dir = TempDir::new().unwrap();
    let mut c = client(&dir, "laptop", &[]);
    c.put("f", b"one").unwrap();
    let before = seen(&c);
    assert!(c.put_all(&[("f", Some(b"two")), ("g", Some(b"new")), ("no such file", None)]).is_err());
    assert!(c.put_all(&[("f", None), ("../g", Some(b"new"))]).is_err());
    assert_eq!(seen(&c), before);
    c.put_all(&[("g", Some(b"new")), ("g", None), ("f", Some(b"two"))]).unwrap();
    drop(c);
    let c = Client::open(&dir.path().join("laptop")).unwrap();
    assert_eq!((c.get("f").unwrap(), c.list().len()), (b"two".to_vec(), 1));
}

#[test]
fn a_merge_told_as_failed_is_not_there() {
    at_every_step(|c| {
        let base = c.heads_of("f")[0].id;
        c.put_over("f", b"merged", Some(base), &[]).map(drop)
    });
}

// What a sync took in and has not saved yet stays when a change after it fails
#[test]
fn a_failed_purge_keeps_what_a_sync_took_in() {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
    let mut a = client(&dir, "laptop", &bs);
    a.put("f", b"one").unwrap();
    a.sync().unwrap();
    let mut b = client_synced(&dir, "phone", &bs);
    a.put("theirs", b"theirs").unwrap();
    a.sync().unwrap();
    let taken = b.sync_take().unwrap();
    let faults = Arc::new(Faults::default());
    b.faults = Some(faults.clone());
    faults.fail_after(0);
    assert!(b.purge("f", "f").is_err());
    faults.disarm();
    b.sync_finish(taken).unwrap();
    drop(b);
    let b = Client::open(&dir.path().join("phone")).unwrap();
    assert_eq!(b.versions_of("theirs").len(), 1);
    assert!(b.versions_of("f").iter().all(|v| !b.is_forgotten(v.id)));
}

#[test]
fn a_folders_ratio_told_as_failed_is_not_set() {
    at_every_step(|c| c.set_ratio("d", 1, 1));
}

#[test]
fn a_folders_history_told_as_failed_is_not_set() {
    at_every_step(|c| c.set_keep("d", Policy::Forever));
}

#[test]
fn thinning_and_retiring_told_as_failed_never_happen() {
    at_every_step(|c| c.thin_history(true).map(|n| assert_eq!(n, 1)));
    at_every_step(|c| c.retire("phone").map(drop));
}

fn straight(c: &mut Client) -> Result<(), commonty_storage::Error> {
    let mut d = c.direct_begin()?;
    let sent = (|| {
        for (name, bytes) in [("f", b"two"), ("g", b"gee"), ("h", b"aye")] {
            c.direct_file(&mut d, name, 3)?;
            assert!(c.direct_add(&mut d, bytes)?.is_none());
        }
        if let Some(job) = c.direct_last(&mut d) {
            let p = job.prepare()?;
            assert!(c.start_upload(&p)?);
            p.send()?;
            c.finish_upload(p)?;
        }
        Ok(())
    })();
    match sent {
        Ok(()) => c.direct_commit(d).map(|v| assert_eq!(v.len(), 3)),
        Err(e) => {
            c.direct_abort(d);
            Err(e)
        }
    }
}

// Three files sent straight from their source: all of them or none
#[test]
fn files_sent_straight_told_as_failed_are_not_there() {
    at_every_step(straight);
}

// One write of an upload fails, for every step from closing the bundle to its
// record saved: its files are read here all the while, and the next sync sends
// them with what was saved since. Where a file can have a second name and
// where that is a copy
#[test]
fn an_upload_with_one_failed_write_goes_on_at_the_next_sync() {
    for no_links in [false, true] {
        let mut failed = 0;
        for step in 0.. {
            let dir = TempDir::new().unwrap();
            let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 32))).collect();
            let mut c = client(&dir, "laptop", &bs);
            c.put("f", &[1; 90_000]).unwrap();
            c.put("g", &[2; 70_000]).unwrap();
            c.save().unwrap();
            let faults = Arc::new(Faults::default());
            faults.no_links.store(no_links, std::sync::atomic::Ordering::SeqCst);
            c.faults = Some(faults.clone());
            faults.fail_after(step);
            let done = c.seal_open().and_then(|()| c.flush()).is_ok();
            let more = faults.armed();
            faults.disarm();
            let read = |c: &Client, what: &str| {
                assert_eq!(c.get("f").unwrap(), [1; 90_000], "step {step}, {what}");
                assert_eq!(c.get("g").unwrap(), [2; 70_000], "step {step}, {what}");
            };
            read(&c, "after it");
            c.put("h", b"since").unwrap();
            c.sync().unwrap();
            c.sync().unwrap();
            assert_eq!(c.waiting_uploads(), 0, "step {step}");
            drop(c);
            let c = Client::open(&dir.path().join("laptop")).unwrap();
            read(&c, "restart");
            let files = std::fs::read_dir(dir.path().join("laptop/cache")).unwrap().count();
            assert!(files <= c.cat.bundles.len(), "step {step}: {files} files of {} bundles", c.cat.bundles.len());
            let new = client_synced(&dir, "new", &bs);
            read(&new, "a new device");
            assert_eq!(new.get("h").unwrap(), b"since", "step {step}");
            failed += usize::from(!done);
            if more {
                break;
            }
        }
        assert!(failed > 1, "the faults are not wired in");
    }
}

// Android's DocumentsProvider answers (provider.rs), called as
// DriveProvider.kt calls them, on the real storage client with boxes in
// memory (files-drive.md, Tests, and each Threats row Android touches).
// The system's own side (proxy fds, the unlock intent, MANAGE_DOCUMENTS)
// is walked on the emulator (tests/android/walk.sh, DriveCheck.kt).
use super::fs::{Fs, Notice, UNKNOWN};
use super::fs_tests::{data, world, World};
use super::provider::{self, Refusal};
use super::worker::{snapshot_with, Spaces};
use commonty_accounts_core::access::Rung;
use commonty_drive::stage::{SETTLE, SETTLE_DELETE};
use commonty_drive::tree::{File, Space};
use serde_json::json;
use std::collections::HashMap;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const APP: u32 = 10_123;
const OTHER: u32 = 10_456;

// the drive as Android makes it: callers by uid, opens refused at once while locked
fn android() -> (World, Arc<Mutex<HashMap<u32, String>>>) {
    let mut w = world();
    let names: Arc<Mutex<HashMap<u32, String>>> = Arc::default();
    names.lock().unwrap().insert(APP, "org.example.files".into());
    let n = names.clone();
    let mut fs = Fs::new(&w.dir.path().join("dev").join("drive"), w.fake.clone()).callers(move |uid| provider::caller(uid, n.lock().unwrap().get(&uid).map(String::as_str)));
    fs.locked_wait = Duration::ZERO;
    fs.deadline = Duration::from_secs(5);
    w.fs = Arc::new(fs);
    (w, names)
}

fn fs(w: &World) -> Option<&Fs> {
    Some(&*w.fs)
}

fn names(w: &World, id: &str) -> Vec<String> {
    provider::children(fs(w), id).unwrap().into_iter().map(|r| r.name).collect()
}

fn read_all(w: &World, id: &str) -> Result<Vec<u8>, i32> {
    let fh = provider::open(fs(w), id, "r", APP).map_err(|_| -1)?;
    let mut out = Vec::new();
    loop {
        let b = provider::read(fs(w), fh, out.len() as u64, 128 << 10)?;
        if b.is_empty() {
            break;
        }
        out.extend_from_slice(&b);
    }
    provider::release(fs(w), fh);
    Ok(out)
}

#[test]
fn document_ids_stand_for_the_file_not_an_inode() {
    for id in ["root", "photos", "f:", "f:docs/a b.txt", "f:a:b", "p:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff"] {
        assert_eq!(provider::doc_id(&provider::key_of(id).unwrap()), id);
    }
    let space = provider::doc_id(&super::fs::Key::Store(commonty_drive::store::Spot::space("rec:1", "x/y.txt")));
    assert_eq!(provider::doc_id(&provider::key_of(&space).unwrap()), space);
    assert!(provider::key_of("f").is_none() && provider::key_of("q:x").is_none());
    assert!(provider::is_child("f:", "f:docs/a.txt") && provider::is_child("root", "f:docs") && !provider::is_child("f:docs", "f:other.txt"));
    assert!(provider::is_child("f:", &space));
}

#[test]
fn threat_indexer_listing_reads_no_chunk() {
    let (mut w, _) = android();
    let big = data(3_000_000, 1);
    w.put_up(&[("docs/a.pdf", &big), ("b.txt", b"hello")]);
    let before = w.reads();
    assert_eq!(names(&w, "root"), ["Files", "Photos"]);
    assert_eq!(names(&w, "f:"), ["b.txt", "docs"]);
    let a = provider::document(fs(&w), "f:docs/a.pdf").unwrap();
    assert_eq!((a.name.as_str(), a.size, a.folder), ("a.pdf", 3_000_000, false));
    assert!(a.write && a.delete && a.rename && a.moves && !a.create);
    let files = provider::document(fs(&w), "f:").unwrap();
    assert!(files.create && !files.delete && !files.rename, "Files takes new files and stays where it is");
    let root = provider::document(fs(&w), "root").unwrap();
    assert!(!root.create && !root.delete);
    assert_eq!(provider::call(fs(&w), "root", &json!({}), APP)["held"], true);
    assert_eq!(w.reads(), before, "listing asked the boxes nothing");
}

#[test]
fn a_range_read_by_handle_fetches_only_covering_chunks() {
    let (mut w, _) = android();
    let body = data(9_000_000, 2);
    w.put_up(&[("video.mp4", &body)]);
    let fh = provider::open(fs(&w), "f:video.mp4", "r", APP).unwrap();
    assert_eq!(provider::size(fs(&w), fh).unwrap(), 9_000_000);
    let most = w.fs.snap().plans.get("video.mp4").unwrap().chunks().iter().map(|c| c.1).max().unwrap();
    let b0 = w.read_bytes();
    assert_eq!(provider::read(fs(&w), fh, 5_000_000, 4096).unwrap(), body[5_000_000..5_004_096]);
    let read = w.read_bytes() - b0;
    assert!(read < most * 2 + (256 << 10), "read {read} bytes for one chunk of at most {most}");
    provider::release(fs(&w), fh);
}

#[test]
fn a_write_through_rw_commits_on_its_base_and_a_moved_one_is_a_conflict() {
    let (mut w, _) = android();
    w.put_up(&[("edit.txt", b"first"), ("moved.txt", b"before")]);
    let fh = provider::open(fs(&w), "f:edit.txt", "rw", APP).unwrap();
    assert_eq!(provider::write(fs(&w), fh, 0, b"second"), Ok(6));
    assert_eq!(provider::size(fs(&w), fh).unwrap(), 6);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"first", "never committed while open");
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"second");
    // "w" truncates
    let fh = provider::open(fs(&w), "f:edit.txt", "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"3").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"3");
    // another device's version arrives while it is open
    let fh = provider::open(fs(&w), "f:moved.txt", "rw", APP).unwrap();
    w.c.put("moved.txt", b"theirs").unwrap();
    w.refresh();
    provider::write(fs(&w), fh, 0, b"mine after").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    let listed = w.c.list();
    assert_eq!(listed.iter().filter(|l| l.conflict).count(), 1);
    let mut both: Vec<Vec<u8>> = listed.iter().filter(|l| l.name.starts_with("moved")).map(|l| w.c.get(&l.name).unwrap()).collect();
    both.sort();
    assert_eq!(both, [b"mine after".to_vec(), b"theirs".to_vec()]);
}

#[test]
fn create_rename_move_and_delete() {
    let (mut w, _) = android();
    w.put_up(&[("old.txt", b"old"), ("keep/a.txt", b"a"), ("keep/b/c.txt", b"c")]);
    let made = provider::create(fs(&w), "f:", "new.txt", false, APP).unwrap();
    assert_eq!(made, "f:new.txt");
    assert_eq!(provider::create(fs(&w), "f:", "new.txt", false, APP).unwrap(), "f:new (1).txt", "a name taken gets a number");
    let fh = provider::open(fs(&w), &made, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"hello").unwrap();
    provider::release(fs(&w), fh);
    let renamed = provider::rename(fs(&w), &made, "renamed.txt", APP).unwrap();
    assert_eq!(renamed, "f:renamed.txt");
    let dir = provider::create(fs(&w), "f:", "dir", true, APP).unwrap();
    let moved = provider::move_to(fs(&w), &renamed, "f:", &dir, APP).unwrap();
    assert_eq!(moved, "f:dir/renamed.txt");
    assert_eq!(provider::move_to(fs(&w), &moved, "f:", "f:keep", APP), Err(Refusal::NotFound(moved.clone())), "only from the folder it is in");
    provider::delete(fs(&w), "f:old.txt", APP).unwrap();
    provider::delete(fs(&w), "f:keep", APP).unwrap();
    assert_eq!(names(&w, "f:"), ["dir", "new (1).txt"]);
    assert_eq!(provider::touched(&["f:dir/renamed.txt", "f:x"]), ["f:", "f:dir"]);
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.stored("dir/renamed.txt").unwrap(), b"hello");
    assert!(w.stored("new.txt").is_none() && w.stored("renamed.txt").is_none());
    assert!(w.stored("old.txt").is_none() && w.stored("keep/b/c.txt").is_none(), "a folder deleted with everything in it");
    assert_eq!(provider::create(fs(&w), "root", "x", true, APP), Err(Refusal::ReadOnly("root".into())), "the top holds Files and Photos only");
}

#[test]
fn threat_view_only_space_has_no_change_flags_and_refuses_every_change() {
    let (mut w, _) = android();
    w.put_up(&[("mine.txt", b"m")]);
    let file = |p: &str| File { path: p.as_bytes().to_vec(), version: None, size: 3, time: 5, conflict: false };
    let space = Space { record: "r1".into(), name: "Acme".into(), rung: Rung::Read, files_hidden: false, files: vec![file("plan.txt"), file("dir/x.txt")], folders: vec![] };
    w.fs.swap(snapshot_with(&w.c, true, &Spaces { spaces: vec![space], ..Default::default() }));
    let acme = provider::children(fs(&w), "f:").unwrap().into_iter().find(|r| r.name == "Acme").unwrap();
    assert!(!acme.write && !acme.delete && !acme.rename && !acme.moves && !acme.create, "{acme:?}");
    for r in provider::children(fs(&w), &acme.id).unwrap() {
        assert!(!r.write && !r.delete && !r.rename && !r.moves && !r.create, "{r:?}");
    }
    let plan = format!("{}plan.txt", acme.id);
    let ro = |r: Result<String, Refusal>| assert!(matches!(r, Err(Refusal::ReadOnly(_))), "{r:?}");
    ro(provider::create(fs(&w), &acme.id, "x.txt", false, APP));
    ro(provider::create(fs(&w), &acme.id, "d", true, APP));
    ro(provider::rename(fs(&w), &plan, "p.txt", APP));
    ro(provider::delete(fs(&w), &plan, APP).map(|_| String::new()));
    ro(provider::open(fs(&w), &plan, "w", APP).map(|_| String::new()));
    ro(provider::open(fs(&w), &plan, "rw", APP).map(|_| String::new()));
    ro(provider::delete(fs(&w), &acme.id, APP).map(|_| String::new()));
    assert!(w.fs.stage.lock().unwrap().is_empty(), "nothing recorded to commit");
    // a move out of a view-only space is a copy only: the space keeps it
    assert_eq!(provider::move_to(fs(&w), &plan, &acme.id, "f:", APP), Ok("f:plan.txt".into()));
    assert!(names(&w, &acme.id).contains(&"plan.txt".to_string()), "still in the space");
    assert!(names(&w, "f:").contains(&"plan.txt".to_string()));
}

#[test]
fn threat_file_opened_while_locked_asks_to_unlock_at_once() {
    let (mut w, _) = android();
    let body = data(300_000, 7);
    w.put_up(&[("a.bin", &body)]);
    assert_eq!(read_all(&w, "f:a.bin").unwrap(), body);
    w.fs.locked();
    assert_eq!(names(&w, "f:"), ["a.bin"], "names stay listed while locked");
    let began = Instant::now();
    assert_eq!(provider::open(fs(&w), "f:a.bin", "r", APP), Err(Refusal::Locked), "kept or not, nothing opens locked");
    assert!(began.elapsed() < Duration::from_millis(200), "the Files app shows its Unlock button at once");
    assert_eq!(Refusal::Locked.why(), provider::UNLOCK);
    assert_eq!(provider::call(fs(&w), "open", &json!({ "id": "f:a.bin", "mode": "r" }), APP)["error"], "locked");
    w.refresh();
    assert_eq!(read_all(&w, "f:a.bin").unwrap(), body, "opens after the unlock");
}

#[test]
fn threat_after_the_process_ended_the_root_asks_to_unlock_and_lists_nothing() {
    let (w, _) = android();
    for drive in [None, Some(&*w.fs)] {
        assert!(!provider::held(drive));
        let root = provider::call(drive, "root", &json!({}), APP);
        assert_eq!((root["held"].clone(), root["summary"].clone()), (json!(false), json!("Unlock Commonty")));
        assert_eq!(provider::children(drive, "root"), Err(Refusal::Locked));
        assert_eq!(provider::children(drive, "f:"), Err(Refusal::Locked));
        assert_eq!(provider::open(drive, "f:a.bin", "r", APP), Err(Refusal::Locked));
        assert_eq!(provider::create(drive, "f:", "x", false, APP), Err(Refusal::Locked));
    }
}

#[test]
fn offline_a_kept_file_opens_another_fails_at_once_with_the_reason() {
    let (mut w, _) = android();
    let (a, b) = (data(700_000, 5), data(700_000, 6));
    w.put_up(&[("kept.bin", &a), ("away.bin", &b)]);
    assert_eq!(read_all(&w, "f:kept.bin").unwrap(), a);
    w.fake.offline.store(true, Ordering::SeqCst);
    for bx in &w.boxes {
        bx.inner.offline.store(true, Ordering::SeqCst);
    }
    let r0 = w.reads();
    assert_eq!(read_all(&w, "f:kept.bin").unwrap(), a, "kept here: opens offline");
    let began = Instant::now();
    let r = provider::open(fs(&w), "f:away.bin", "r", APP);
    assert!(began.elapsed() < Duration::from_millis(500), "at once, never a hang");
    assert_eq!(r, Err(Refusal::Offline("away.bin".into())));
    assert!(Refusal::Offline("away.bin".into()).why().contains("not on this device"), "the reason goes with it");
    assert_eq!(w.reads(), r0);
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Offline("away.bin".into())));
    assert_eq!(w.fs.open_handles(), 0, "the refused open left no handle");
    let fh = provider::open(fs(&w), "f:away.bin", "w", APP).unwrap();
    provider::release(fs(&w), fh);
}

#[test]
fn threat_ransomware_one_app_mass_delete_stops_and_asks() {
    let (mut w, _) = android();
    let files: Vec<String> = (0..230).map(|i| format!("f{i:03}.txt")).collect();
    for n in &files {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    for n in &files {
        provider::delete(fs(&w), &format!("f:{n}"), APP).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 230, "held: nothing deleted");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now.load(Ordering::SeqCst));
    assert_eq!(q.len(), 1);
    assert_eq!((q[0].program.as_str(), q[0].deletions), ("org.example.files [uid 10123]", 230), "the app the system names for the uid");
    assert_eq!(w.fs.answer(&q[0].program, false, q[0].upto).len(), 230, "Put them back");
    assert_eq!(names(&w, "f:").len(), 230);
}

// An app cannot pass for another: it is its uid, named by the packages the
// system gives for it; whatever its packages say, another uid is another app
#[test]
fn threat_ransomware_callers_are_their_uid_never_a_name_they_give() {
    assert_ne!(provider::caller(APP, Some("org.example.files")), provider::caller(OTHER, Some("org.example.files")));
    assert_eq!(provider::caller(APP, Some("org.example.files")), "org.example.files [uid 10123]");
    for unknown in [provider::caller(OTHER, None), provider::caller(OTHER + 1, Some(""))] {
        assert_eq!(unknown, UNKNOWN, "no package from the system: one bucket");
    }
}

// Apps the system names no package for are counted together, and "Delete
// them" lets go only the deletions the question showed
#[test]
fn threat_ransomware_unidentified_callers_share_one_count_never_allowed_on() {
    let (mut w, _) = android();
    let files: Vec<String> = (0..450).map(|i| format!("u{i:03}.txt")).collect();
    for n in &files {
        w.c.put(n, n.as_bytes()).unwrap();
    }
    w.refresh();
    for (i, n) in files[..230].iter().enumerate() {
        provider::delete(fs(&w), &format!("f:{n}"), if (i / 10) % 2 == 0 { OTHER } else { OTHER + 1 }).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 450, "held");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now.load(Ordering::SeqCst));
    assert_eq!((q.len(), q[0].program.as_str(), q[0].deletions), (1, UNKNOWN, 230));
    assert!(w.fs.answer(UNKNOWN, true, q[0].upto).is_empty());
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 220, "the deletions shown went");
    for n in &files[230..] {
        provider::delete(fs(&w), &format!("f:{n}"), OTHER).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 220, "the next ones are held again");
}

// Only the system may call the provider: the manifest asks MANAGE_DOCUMENTS
// of every caller (the system's own permission), and apps reach documents
// only through the grants the system gives for what the person picked
#[test]
fn threat_another_app_cannot_call_the_provider() {
    let manifest = include_str!("../../../android/app/src/main/AndroidManifest.xml");
    let at = manifest.find("android:name=\".DriveProvider\"").expect("the provider is declared");
    let block = &manifest[manifest[..at].rfind("<provider").unwrap()..at + manifest[at..].find("</provider>").unwrap()];
    for want in [
        "android:permission=\"android.permission.MANAGE_DOCUMENTS\"",
        "android:authorities=\"org.commonty.app.drive\"",
        "android:grantUriPermissions=\"true\"",
        "android.content.action.DOCUMENTS_PROVIDER",
    ] {
        assert!(block.contains(want), "{want}");
    }
    assert!(!block.contains("readPermission") && !block.contains("writePermission") && !block.contains("path-permission"), "no other way in");
    assert_eq!(provider::AUTHORITY, "org.commonty.app.drive");
}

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
    *fs.docs() = provider::Docs::load(None);
    w.fs = Arc::new(fs);
    (w, names)
}

fn fs(w: &World) -> Option<&Fs> {
    Some(&*w.fs)
}

// a file's or folder's id in Files by its path, found by name folder by
// folder as a file manager finds it
fn at(w: &World, path: &str) -> String {
    path.split('/').fold("f:".to_string(), |id, name| provider::children(fs(w), &id).unwrap().into_iter().find(|r| r.name == name).unwrap_or_else(|| panic!("no {path}")).id)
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
fn document_ids_stand_for_the_file_not_a_path_or_an_inode() {
    let (mut w, _) = android();
    w.put_up(&[("docs/a b.txt", b"a"), ("docs/sub/c.txt", b"c"), ("other.txt", b"o")]);
    // the top, Files, Photos, a space's folder and a Photos entry are fixed
    let photo = "p:00112233445566778899aabbccddeeff00112233445566778899aabbccddeeff";
    for id in ["root", "photos", "f:", photo] {
        assert_eq!(provider::doc_id(&w.fs, &provider::key_of(&w.fs, id).unwrap()), id);
    }
    let space = provider::doc_id(&w.fs, &super::fs::Key::Store(commonty_drive::store::Spot::space("rec:1", "")));
    assert_eq!(provider::doc_id(&w.fs, &provider::key_of(&w.fs, &space).unwrap()), space);
    // a file's is its own: no path names it
    let a = at(&w, "docs/a b.txt");
    assert!(a.starts_with("d:") && !a.contains("docs"), "{a}");
    assert_eq!(at(&w, "docs/a b.txt"), a, "the same each time");
    assert!(provider::key_of(&w.fs, "f:docs/a b.txt").is_none(), "a path is no document");
    assert!(provider::key_of(&w.fs, "f").is_none() && provider::key_of(&w.fs, "q:x").is_none() && provider::key_of(&w.fs, "d:00").is_none());
    let (docs, other) = (at(&w, "docs"), at(&w, "other.txt"));
    assert!(provider::is_child(fs(&w), "f:", &a) && provider::is_child(fs(&w), "root", &docs) && provider::is_child(fs(&w), &docs, &at(&w, "docs/sub/c.txt")));
    assert!(!provider::is_child(fs(&w), &docs, &other));
}

// threat: another app reaches a file it was never given. A grant on a file
// never passes to a new file that later takes its name, nor survives its
// folder's deletion; it follows the file through a rename or move
#[test]
fn threat_another_app_a_grant_never_passes_to_a_new_file_at_the_same_name() {
    let (mut w, _) = android();
    w.put_up(&[("x.txt", b"the old x"), ("dir/in.txt", b"inside"), ("dir/deep/d.txt", b"deep")]);
    let x = at(&w, "x.txt");
    let gone = provider::delete(fs(&w), &x, APP).unwrap();
    assert_eq!(gone, std::slice::from_ref(&x), "told to revoke");
    let again = provider::create(fs(&w), "f:", "x.txt", false, APP).unwrap();
    let fh = provider::open(fs(&w), &again, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"someone else's").unwrap();
    provider::release(fs(&w), fh);
    assert_ne!(again, x, "an id is never used again");
    assert_eq!(provider::open(fs(&w), &x, "r", APP), Err(Refusal::NotFound(x.clone())), "the old grant reads nothing of the new x.txt");
    assert!(provider::document(fs(&w), &x).is_err());
    // a folder deleted: every id in it goes
    let (dir, inner, deep) = (at(&w, "dir"), at(&w, "dir/in.txt"), at(&w, "dir/deep/d.txt"));
    let gone = provider::delete(fs(&w), &dir, APP).unwrap();
    assert_eq!(gone.len(), 4, "the folder, the folder in it and its two files: {gone:?}");
    for id in [&dir, &inner, &deep] {
        assert!(gone.contains(id), "{id}");
        assert!(provider::key_of(&w.fs, id).is_none(), "{id} still names something");
    }
    let made = provider::create(fs(&w), "f:", "dir", true, APP).unwrap();
    let back = provider::create(fs(&w), &made, "in.txt", false, APP).unwrap();
    assert!(![&dir, &inner].contains(&&made) && back != inner);
    assert!(provider::open(fs(&w), &inner, "r", APP).is_err());
}

#[test]
fn a_rename_or_move_keeps_every_id_in_it() {
    let (mut w, _) = android();
    w.put_up(&[("docs/a.txt", b"a"), ("docs/sub/b.txt", b"b")]);
    let (docs, a, b) = (at(&w, "docs"), at(&w, "docs/a.txt"), at(&w, "docs/sub/b.txt"));
    assert_eq!(provider::rename(fs(&w), &docs, "papers", APP).unwrap(), docs, "a folder keeps its id");
    assert_eq!(at(&w, "papers/a.txt"), a);
    assert_eq!(at(&w, "papers/sub/b.txt"), b);
    assert_eq!(read_all(&w, &a).unwrap(), b"a", "a grant on a file opens it after its folder's rename");
    assert_eq!(read_all(&w, &b).unwrap(), b"b");
    let dir = provider::create(fs(&w), "f:", "dir", true, APP).unwrap();
    assert_eq!(provider::move_to(fs(&w), &a, &docs, &dir, APP).unwrap(), a, "a file keeps its id when moved");
    assert_eq!(read_all(&w, &a).unwrap(), b"a");
    assert_eq!(provider::document(fs(&w), &a).unwrap().name, "a.txt");
}

#[test]
fn document_ids_are_kept_across_a_restart() {
    let (mut w, _) = android();
    w.put_up(&[("docs/a.txt", b"a"), ("b.txt", b"b")]);
    let (a, b) = (at(&w, "docs/a.txt"), at(&w, "b.txt"));
    let kept = w.fs.docs().save();
    // the process started again: no id until they are read in
    let fs2 = Fs::new(&w.dir.path().join("dev").join("drive2"), w.fake.clone());
    fs2.swap(snapshot_with(&w.c, true, &Spaces::default()));
    assert_eq!(provider::children(Some(&fs2), "f:"), Err(Refusal::Locked), "nothing listed, so no id is made twice");
    *fs2.docs() = provider::Docs::load(Some(&kept));
    assert_eq!(provider::document(Some(&fs2), &a).unwrap().name, "a.txt");
    assert_eq!(provider::document(Some(&fs2), &b).unwrap().name, "b.txt");
    let listed: Vec<String> = provider::children(Some(&fs2), "f:").unwrap().into_iter().map(|r| r.id).collect();
    assert!(listed.contains(&b), "{listed:?}");
    // a file gone after a sync takes its id with it
    w.c.delete("b.txt").unwrap();
    fs2.swap(snapshot_with(&w.c, true, &Spaces::default()));
    let gone = provider::prune(&fs2);
    assert_eq!(gone, std::slice::from_ref(&b));
    assert!(provider::document(Some(&fs2), &b).is_err());
}

#[test]
fn threat_indexer_listing_reads_no_chunk() {
    let (mut w, _) = android();
    let big = data(3_000_000, 1);
    w.put_up(&[("docs/a.pdf", &big), ("b.txt", b"hello")]);
    let before = w.reads();
    assert_eq!(names(&w, "root"), ["Files", "Photos"]);
    assert_eq!(names(&w, "f:"), ["b.txt", "docs"]);
    let a = provider::document(fs(&w), &at(&w, "docs/a.pdf")).unwrap();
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
    let fh = provider::open(fs(&w), &at(&w, "video.mp4"), "r", APP).unwrap();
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
    let fh = provider::open(fs(&w), &at(&w, "edit.txt"), "rw", APP).unwrap();
    assert_eq!(provider::write(fs(&w), fh, 0, b"second"), Ok(6));
    assert_eq!(provider::size(fs(&w), fh).unwrap(), 6);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"first", "never committed while open");
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"second");
    // "w" truncates
    let fh = provider::open(fs(&w), &at(&w, "edit.txt"), "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"3").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("edit.txt").unwrap(), b"3");
    // another device's version arrives while it is open
    let fh = provider::open(fs(&w), &at(&w, "moved.txt"), "rw", APP).unwrap();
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
    assert_eq!(made, at(&w, "new.txt"));
    assert_eq!(provider::create(fs(&w), "f:", "new.txt", false, APP).unwrap(), at(&w, "new (1).txt"), "a name taken gets a number");
    let fh = provider::open(fs(&w), &made, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"hello").unwrap();
    provider::release(fs(&w), fh);
    let renamed = provider::rename(fs(&w), &made, "renamed.txt", APP).unwrap();
    assert_eq!(renamed, at(&w, "renamed.txt"));
    assert_eq!(renamed, made, "the id follows the file");
    let dir = provider::create(fs(&w), "f:", "dir", true, APP).unwrap();
    let moved = provider::move_to(fs(&w), &renamed, "f:", &dir, APP).unwrap();
    assert_eq!(moved, at(&w, "dir/renamed.txt"));
    assert_eq!(provider::move_to(fs(&w), &moved, "f:", &at(&w, "keep"), APP), Err(Refusal::NotFound(moved.clone())), "only from the folder it is in");
    provider::delete(fs(&w), &at(&w, "old.txt"), APP).unwrap();
    provider::delete(fs(&w), &at(&w, "keep"), APP).unwrap();
    assert_eq!(names(&w, "f:"), ["dir", "new (1).txt"]);
    let keys: Vec<Option<super::fs::Key>> = [at(&w, "dir/renamed.txt"), at(&w, "dir")].iter().map(|id| provider::key_of(&w.fs, id)).collect();
    assert_eq!(provider::touched(fs(&w), &keys), [at(&w, "dir"), "f:".to_string()].into_iter().collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>());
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
    let plan = provider::children(fs(&w), &acme.id).unwrap().into_iter().find(|r| r.name == "plan.txt").unwrap().id;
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
    let copied = provider::move_to(fs(&w), &plan, &acme.id, "f:", APP).unwrap();
    assert_eq!(copied, at(&w, "plan.txt"));
    assert_ne!(copied, plan, "a copy is a document of its own");
    assert!(names(&w, &acme.id).contains(&"plan.txt".to_string()), "still in the space");
    assert!(names(&w, "f:").contains(&"plan.txt".to_string()));
}

#[test]
fn threat_file_opened_while_locked_asks_to_unlock_at_once() {
    let (mut w, _) = android();
    let body = data(300_000, 7);
    w.put_up(&[("a.bin", &body)]);
    assert_eq!(read_all(&w, &at(&w, "a.bin")).unwrap(), body);
    w.fs.locked();
    assert_eq!(names(&w, "f:"), ["a.bin"], "names stay listed while locked");
    let began = Instant::now();
    assert_eq!(provider::open(fs(&w), &at(&w, "a.bin"), "r", APP), Err(Refusal::Locked), "kept or not, nothing opens locked");
    assert!(began.elapsed() < Duration::from_millis(200), "the Files app shows its Unlock button at once");
    assert_eq!(Refusal::Locked.why(), provider::UNLOCK);
    assert_eq!(provider::call(fs(&w), "open", &json!({ "id": &at(&w, "a.bin"), "mode": "r" }), APP)["error"], "locked");
    w.refresh();
    assert_eq!(read_all(&w, &at(&w, "a.bin")).unwrap(), body, "opens after the unlock");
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
        assert_eq!(provider::open(drive, "d:00112233445566778899aabbccddeeff", "r", APP), Err(Refusal::Locked));
        assert_eq!(provider::create(drive, "f:", "x", false, APP), Err(Refusal::Locked));
    }
}

#[test]
fn offline_a_kept_file_opens_another_fails_at_once_with_the_reason() {
    let (mut w, _) = android();
    let (a, b) = (data(700_000, 5), data(700_000, 6));
    w.put_up(&[("kept.bin", &a), ("away.bin", &b)]);
    assert_eq!(read_all(&w, &at(&w, "kept.bin")).unwrap(), a);
    w.fake.offline.store(true, Ordering::SeqCst);
    for bx in &w.boxes {
        bx.inner.offline.store(true, Ordering::SeqCst);
    }
    let r0 = w.reads();
    assert_eq!(read_all(&w, &at(&w, "kept.bin")).unwrap(), a, "kept here: opens offline");
    let began = Instant::now();
    let r = provider::open(fs(&w), &at(&w, "away.bin"), "r", APP);
    assert!(began.elapsed() < Duration::from_millis(500), "at once, never a hang");
    assert_eq!(r, Err(Refusal::Offline("away.bin".into())));
    assert!(Refusal::Offline("away.bin".into()).why().contains("not on this device"), "the reason goes with it");
    assert_eq!(w.reads(), r0);
    assert!(w.fake.told.lock().unwrap().contains(&Notice::Offline("away.bin".into())));
    assert_eq!(w.fs.open_handles(), 0, "the refused open left no handle");
    let fh = provider::open(fs(&w), &at(&w, "away.bin"), "w", APP).unwrap();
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
        provider::delete(fs(&w), &at(&w, n), APP).unwrap();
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
        provider::delete(fs(&w), &at(&w, n), if (i / 10) % 2 == 0 { OTHER } else { OTHER + 1 }).unwrap();
    }
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 450, "held");
    let q = w.fs.stage.lock().unwrap().guard.questions(w.fake.now.load(Ordering::SeqCst));
    assert_eq!((q.len(), q[0].program.as_str(), q[0].deletions), (1, UNKNOWN, 230));
    assert!(w.fs.answer(UNKNOWN, true, q[0].upto).is_empty());
    w.commit(SETTLE_DELETE + 1);
    assert_eq!(w.c.list().len(), 220, "the deletions shown went");
    for n in &files[230..] {
        provider::delete(fs(&w), &at(&w, n), OTHER).unwrap();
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
}

// the ids every check found standing for another file now, to be revoked
fn refused(w: &World) -> Vec<String> {
    std::mem::take(&mut w.fs.docs().revoked)
}

fn prune(w: &World) -> Vec<String> {
    provider::prune(&w.fs)
}

// threat: another app reaches a file it was never given. A file deleted and
// made again at its name somewhere else (another device, the app's Files
// screen) is another file: a grant on the old one reads nothing of it, from
// the first call after the sync, before any prune
#[test]
fn threat_another_app_a_grant_never_reaches_a_file_deleted_and_made_again_elsewhere() {
    let (mut w, _) = android();
    w.put_up(&[("x.txt", b"the old x"), ("y.txt", b"the old y")]);
    let (x, y) = (at(&w, "x.txt"), at(&w, "y.txt"));
    assert_eq!(read_all(&w, &x).unwrap(), b"the old x");
    w.c.delete("x.txt").unwrap();
    w.c.delete("y.txt").unwrap();
    w.put_up(&[("x.txt", b"someone else's x"), ("y.txt", b"someone else's y")]);
    // between prunes: refused at once, and revoked
    assert_eq!(provider::open(fs(&w), &x, "r", APP), Err(Refusal::NotFound(x.clone())));
    assert!(provider::document(fs(&w), &x).is_err());
    assert_eq!(refused(&w), std::slice::from_ref(&x), "told to revoke");
    let again = at(&w, "x.txt");
    // the listing that found it judged y's id there too: refused and
    // revoked at once, before any prune
    assert_eq!(refused(&w), std::slice::from_ref(&y), "the listing revokes y at once");
    assert_ne!(again, x, "the new file has an id of its own");
    assert_eq!(read_all(&w, &again).unwrap(), b"someone else's x");
    // at a prune: nothing left to revoke
    assert!(prune(&w).is_empty());
    assert!(provider::key_of(&w.fs, &y).is_none());
}

// threat: another file moved onto a granted file's name brings its own
// line of saves, so the grant on what was there reads nothing of it
#[test]
fn threat_another_app_a_grant_never_reaches_a_file_moved_onto_its_name() {
    let (mut w, _) = android();
    w.put_up(&[("a.txt", b"granted a"), ("b.txt", b"never granted b")]);
    let a = at(&w, "a.txt");
    w.c.delete("a.txt").unwrap();
    w.c.rename("b.txt", "a.txt").unwrap();
    w.c.sync().unwrap();
    w.refresh();
    assert_eq!(provider::open(fs(&w), &a, "r", APP), Err(Refusal::NotFound(a.clone())));
    assert_eq!(refused(&w), std::slice::from_ref(&a));
    let now = at(&w, "a.txt");
    assert_ne!(now, a);
    assert_eq!(read_all(&w, &now).unwrap(), b"never granted b");
}

// a rename through the provider keeps the grant, committed and synced too;
// a new version, saved here or elsewhere, is the same file and keeps it,
// also after a restart
#[test]
fn a_renamed_or_saved_again_file_keeps_its_grant() {
    let (mut w, _) = android();
    w.put_up(&[("r.txt", b"r1")]);
    let r = at(&w, "r.txt");
    assert_eq!(provider::rename(fs(&w), &r, "s.txt", APP).unwrap(), r);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("s.txt").unwrap(), b"r1");
    assert_eq!(read_all(&w, &r).unwrap(), b"r1", "the grant follows the rename");
    // a save elsewhere
    w.put_up(&[("s.txt", b"r2 from another device")]);
    assert_eq!(read_all(&w, &r).unwrap(), b"r2 from another device");
    // a save through the provider
    let fh = provider::open(fs(&w), &r, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"r3 here").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(w.stored("s.txt").unwrap(), b"r3 here");
    assert_eq!(read_all(&w, &r).unwrap(), b"r3 here");
    assert!(prune(&w).is_empty() && refused(&w).is_empty(), "nothing revoked");
    assert_eq!(at(&w, "s.txt"), r);
    // kept and read in again: still bound to its file
    let kept = w.fs.docs().save();
    *w.fs.docs() = provider::Docs::load(Some(&kept));
    w.put_up(&[("s.txt", b"r4")]);
    assert_eq!(read_all(&w, &r).unwrap(), b"r4");
    w.c.delete("s.txt").unwrap();
    w.put_up(&[("s.txt", b"another s")]);
    assert!(provider::key_of(&w.fs, &r).is_none(), "made again after the restart: another file");
}

// threat: a space keeps no line of saves, so a file there is its version:
// another member's file at the name is another file. This device's own
// save carries its id (rebind), also while the listing still shows the
// version it went on
#[test]
fn threat_another_app_a_space_files_grant_follows_its_version() {
    use commonty_drive::store::Spot;
    use commonty_drive::VersionId;
    let (mut w, _) = android();
    w.put_up(&[("mine.txt", b"m")]);
    let v = |n| VersionId { device: 7, seq: n };
    let show = |w: &World, n| {
        let f = File { path: b"plan.txt".to_vec(), version: Some(v(n)), size: 3, time: 5, conflict: false };
        let space = Space { record: "r1".into(), name: "Acme".into(), rung: Rung::Write, files_hidden: false, files: vec![f], folders: vec![] };
        w.fs.swap(snapshot_with(&w.c, true, &Spaces { spaces: vec![space], ..Default::default() }));
    };
    show(&w, 1);
    let acme = provider::children(fs(&w), "f:").unwrap().into_iter().find(|r| r.name == "Acme").unwrap();
    let plan = provider::children(fs(&w), &acme.id).unwrap()[0].id.clone();
    // this device saved it: version 2, the listing still at 1 until read again
    w.fs.docs().committed(&put(&Spot::space("r1", "plan.txt"), Some(v(1))), v(2));
    assert!(provider::document(fs(&w), &plan).is_ok(), "the version its save went on");
    show(&w, 2);
    assert!(provider::document(fs(&w), &plan).is_ok(), "its own save");
    assert!(prune(&w).is_empty());
    // another member's file at the name
    show(&w, 9);
    assert!(provider::document(fs(&w), &plan).is_err());
    assert_eq!(refused(&w), std::slice::from_ref(&plan));
    // and the old version shown again later is not this id's any more
    show(&w, 1);
    assert!(provider::key_of(&w.fs, &plan).is_none());
}

// ids kept by a version that bound nothing: what each stands for is not
// known, so each is revoked as they are read in
#[test]
fn threat_another_app_ids_kept_without_a_binding_are_revoked_when_read_in() {
    let (mut w, _) = android();
    w.put_up(&[("x.txt", b"x"), ("dir/y.txt", b"y")]);
    let (x, dir) = (at(&w, "x.txt"), at(&w, "dir"));
    let mut kept: serde_json::Value = serde_json::from_slice(&w.fs.docs().save()).unwrap();
    kept.as_object_mut().unwrap().remove("binds");
    *w.fs.docs() = provider::Docs::load(Some(&serde_json::to_vec(&kept).unwrap()));
    let mut revoked = refused(&w);
    revoked.sort();
    let mut want = vec![x.clone(), dir.clone()];
    want.sort();
    assert_eq!(revoked, want, "told to revoke");
    assert!(provider::key_of(&w.fs, &x).is_none() && provider::key_of(&w.fs, &dir).is_none());
    assert_ne!(at(&w, "x.txt"), x, "the file gets an id of its own again");
}

// a stand-in listing, for what a sync can bring between two looks
#[derive(Default)]
struct Listing {
    at: HashMap<String, (bool, Option<commonty_drive::VersionId>)>,
}

impl provider::View for Listing {
    fn at(&self, k: &super::fs::Key) -> Option<(bool, Option<commonty_drive::VersionId>)> {
        match k {
            super::fs::Key::Store(s) => self.at.get(&s.path).copied(),
            _ => None,
        }
    }
    fn descends(&self, _: &super::fs::Key, _: commonty_drive::VersionId, _: commonty_drive::VersionId) -> bool {
        false
    }
    fn members(&self, _: &super::fs::Key) -> Vec<commonty_drive::VersionId> {
        Vec::new()
    }
}

// a save this device committed, as the stage reports it
fn put(at: &commonty_drive::store::Spot, base: Option<commonty_drive::VersionId>) -> commonty_drive::stage::Op {
    commonty_drive::stage::Op::Put { at: at.clone(), base, stage: commonty_drive::store::StageId(1) }
}

// threat: a file made through the provider and not saved yet binds only to
// this device's own commit of it, never to a file a sync brings to its name
#[test]
fn threat_another_app_a_pending_id_never_binds_to_a_file_synced_onto_its_name() {
    use commonty_drive::store::Spot;
    use commonty_drive::VersionId;
    let k = super::fs::Key::Store(Spot::own("p.txt"));
    let mut d = provider::Docs::load(None);
    let mut l = Listing::default();
    l.at.insert("p.txt".into(), (false, None));
    let p = d.id(&k, &l);
    assert_eq!(d.key(&p, &l), Some(k.clone()), "made here, not saved yet");
    // a sync brings someone's p.txt before this device's save
    l.at.insert("p.txt".into(), (false, Some(VersionId { device: 9, seq: 1 })));
    assert_eq!(d.key(&p, &l), None);
    assert_eq!(d.revoked, vec![p.clone()]);
    // a pending id whose own commit came: bound to it, and only it
    let mut l = Listing::default();
    l.at.insert("q.txt".into(), (false, None));
    let kq = super::fs::Key::Store(Spot::own("q.txt"));
    let q = d.id(&kq, &l);
    d.committed(&put(&Spot::own("q.txt"), None), VersionId { device: 1, seq: 5 });
    l.at.insert("q.txt".into(), (false, Some(VersionId { device: 1, seq: 5 })));
    assert_eq!(d.key(&q, &l), Some(kq.clone()));
    l.at.insert("q.txt".into(), (false, Some(VersionId { device: 9, seq: 2 })));
    assert_eq!(d.key(&q, &l), None, "another file at the name after");
}

// the same on the real drive: a file made through the provider is its own
// commit's, and a file that arrived at the name in between is never read
// through its id
#[test]
fn a_file_made_through_the_provider_binds_to_its_own_commit() {
    let (mut w, _) = android();
    w.put_up(&[("keep.txt", b"k")]);
    let made = provider::create(fs(&w), "f:", "new.txt", false, APP).unwrap();
    let fh = provider::open(fs(&w), &made, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"made here").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(read_all(&w, &made).unwrap(), b"made here");
    assert!(prune(&w).is_empty() && refused(&w).is_empty());
    // made here again while someone else's file of that name syncs in
    let other = provider::create(fs(&w), "f:", "race.txt", false, APP).unwrap();
    let fh = provider::open(fs(&w), &other, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"mine").unwrap();
    provider::release(fs(&w), fh);
    w.c.put("race.txt", b"someone else's").unwrap();
    w.c.sync().unwrap();
    w.commit(SETTLE + 1);
    let _ = prune(&w);
    if let Ok(b) = read_all(&w, &other) {
        assert_eq!(b, b"mine", "the id reads only its own file");
    }
}

// threat: a tree grant covers everything under its folder, so a folder
// deleted and made again, or another folder moved onto its name, is
// another folder and the grant on it is revoked; a file reached through
// the grant is held to the files' rule
#[test]
fn threat_another_app_a_folder_grant_never_passes_to_a_folder_made_again_or_moved_onto_it() {
    let (mut w, _) = android();
    w.put_up(&[("dir/a.txt", b"a"), ("dir/b.txt", b"b"), ("other/c.txt", b"c"), ("box/d.txt", b"d")]);
    let (dir, a, boxed) = (at(&w, "dir"), at(&w, "dir/a.txt"), at(&w, "box"));
    // deleted and made again elsewhere
    w.c.delete_folder("dir").unwrap();
    w.put_up(&[("dir/secret.txt", b"someone else's")]);
    assert_eq!(provider::children(fs(&w), &dir), Err(Refusal::NotFound(dir.clone())));
    assert!(!provider::is_child(fs(&w), &dir, &at(&w, "dir/secret.txt")));
    assert!(provider::key_of(&w.fs, &a).is_none(), "a file reached through it too");
    assert_eq!(refused(&w), vec![dir.clone()], "revoked at the first look");
    assert!(prune(&w).contains(&a), "the file gone with it, at the prune");
    // another folder moved onto the name
    w.c.delete_folder("box").unwrap();
    w.c.rename_folder("other", "box").unwrap();
    w.c.sync().unwrap();
    w.refresh();
    assert!(provider::children(fs(&w), &boxed).is_err());
    assert_eq!(refused(&w), vec![boxed.clone()]);
    assert_ne!(at(&w, "box"), boxed);
}

// a folder stays the same folder through a rename made here, new versions
// of its files and files added to it, and a file in it deleted and made
// again elsewhere is another file while the folder keeps its grant
#[test]
fn a_folder_keeps_its_grant_through_a_rename_and_changes_inside_it() {
    let (mut w, _) = android();
    w.put_up(&[("docs/a.txt", b"a"), ("docs/b.txt", b"b")]);
    let (docs, a) = (at(&w, "docs"), at(&w, "docs/a.txt"));
    assert_eq!(provider::rename(fs(&w), &docs, "papers", APP).unwrap(), docs);
    w.commit(SETTLE + 1);
    assert_eq!(names(&w, &docs).len(), 2, "renamed and committed");
    w.put_up(&[("papers/a.txt", b"a2"), ("papers/new.txt", b"n")]);
    assert_eq!(names(&w, &docs).len(), 3, "saved again and added to");
    assert!(provider::is_child(fs(&w), &docs, &a));
    // a file in it made again elsewhere
    w.c.delete("papers/a.txt").unwrap();
    w.put_up(&[("papers/a.txt", b"another a")]);
    assert!(provider::key_of(&w.fs, &a).is_none());
    assert!(!provider::is_child(fs(&w), &docs, &a));
    assert!(names(&w, &docs).contains(&"a.txt".to_string()), "the folder keeps its grant");
    assert!(prune(&w).is_empty());
}

// threat: a folder bound while empty takes in only what this device saved
// into it; a file a sync brings into it first makes it another folder
#[test]
fn threat_another_app_an_empty_folders_grant_takes_in_only_this_devices_files() {
    let (mut w, _) = android();
    w.put_up(&[("keep.txt", b"k")]);
    let mine = provider::create(fs(&w), "f:", "mine", true, APP).unwrap();
    let theirs = provider::create(fs(&w), "f:", "theirs", true, APP).unwrap();
    w.commit(SETTLE + 1);
    assert!(provider::children(fs(&w), &mine).unwrap().is_empty());
    let f = provider::create(fs(&w), &mine, "photo.jpg", false, APP).unwrap();
    let fh = provider::open(fs(&w), &f, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"jpeg").unwrap();
    provider::release(fs(&w), fh);
    w.commit(SETTLE + 1);
    assert_eq!(names(&w, &mine), vec!["photo.jpg".to_string()], "its own file taken in");
    w.put_up(&[("theirs/planted.txt", b"someone else's")]);
    assert!(provider::children(fs(&w), &theirs).is_err());
    assert_eq!(refused(&w), vec![theirs.clone()]);
}

// a folder's check walks what is under it each time (no verdict is kept
// from an earlier look): a granted folder of 10,000 files still answers a
// lookup quickly, so a file manager's isChildDocument calls never wait
#[test]
fn speed_a_folder_of_10000_files_is_checked_in_milliseconds() {
    let (w, _) = android();
    // the listing as a sync would leave it, made directly (10,000 saves
    // through the client would take the test seconds)
    let files = (0..10_000u64).map(|i| File { path: format!("big/f{i:05}.txt").into_bytes(), version: Some(commonty_drive::VersionId { device: 7, seq: i + 1 }), size: 1, time: 1, conflict: false }).collect();
    let tree = commonty_drive::tree::build(&commonty_drive::tree::Sources { files, ..Default::default() }, commonty_drive::names::System::Android);
    w.fs.swap(super::local::Snap { tree: Arc::new(tree), unlocked: true, ..Default::default() });
    let big = at(&w, "big");
    let child = provider::children(fs(&w), &big).unwrap()[0].id.clone();
    let started = Instant::now();
    for _ in 0..20 {
        assert!(provider::is_child(fs(&w), &big, &child));
    }
    let each = started.elapsed() / 20;
    eprintln!("a check of the folder and a file in it: {each:?}");
    assert!(each < Duration::from_millis(250), "{each:?}");
}

// two folder renames in one commit, the second onto the first's old name:
// every file kept (the model test's seed 1019 found them lost)
#[test]
fn a_folder_renamed_onto_a_name_another_folder_just_left_keeps_every_file() {
    let (mut w, _) = android();
    w.put_up(&[("d/a.txt", b"da"), ("d/b.txt", b"db"), ("e/a.txt", b"ea"), ("e/b.txt", b"eb")]);
    let (d, e) = (at(&w, "d"), at(&w, "e"));
    provider::rename(fs(&w), &d, "f", APP).unwrap();
    provider::rename(fs(&w), &e, "d", APP).unwrap();
    for _ in 0..3 {
        w.commit(SETTLE_DELETE + 1);
    }
    let mut stored: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    stored.sort();
    assert_eq!(stored, ["d/a.txt", "d/b.txt", "f/a.txt", "f/b.txt"]);
    assert_eq!(w.stored("d/a.txt").unwrap(), b"ea");
    assert_eq!(w.stored("f/a.txt").unwrap(), b"da");
}

// a file renamed away and a new one made at its name, in one commit: the
// new one takes the name, never a conflict beside the old (the model test's
// seed 1040)
#[test]
fn a_file_made_where_another_was_renamed_away_takes_the_name() {
    let (mut w, _) = android();
    w.put_up(&[("a.txt", b"old a")]);
    let a = at(&w, "a.txt");
    provider::rename(fs(&w), &a, "c.txt", APP).unwrap();
    let made = provider::create(fs(&w), "f:", "a.txt", false, APP).unwrap();
    let fh = provider::open(fs(&w), &made, "w", APP).unwrap();
    provider::write(fs(&w), fh, 0, b"new a").unwrap();
    provider::release(fs(&w), fh);
    for _ in 0..3 {
        w.commit(SETTLE_DELETE + 1);
    }
    let mut stored: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    stored.sort();
    assert_eq!(stored, ["a.txt", "c.txt"]);
    assert_eq!(w.stored("a.txt").unwrap(), b"new a");
    assert_eq!(w.stored("c.txt").unwrap(), b"old a");
    assert_eq!(read_all(&w, &a).unwrap(), b"old a");
    assert_eq!(read_all(&w, &made).unwrap(), b"new a");
}

// Changes made in the folder (files-drive.md, From the folder to storage;
// Spaces and permissions; Edits and how Photos follows)
use commonty_accounts_core::access::Rung;
use commonty_drive::guard::Question;
use commonty_drive::names::System;
use commonty_drive::photos::Change as Lib;
use commonty_drive::stage::{litter, target_in, Event, Outcome, Refused, Stage, Target, SETTLE, SETTLE_DELETE};
use commonty_drive::store::{DriveStore, MemStore, Root, Spot, StageId};
use commonty_drive::tree::{build, Id, Sources, Space, Tree};
use commonty_photos_core::library::{Item, Library};

const T0: u64 = 10_000;
const ACME: &str = "acacacacacacacacacacacacacacacacacacacacacacacacacacacacacacacac";

fn tree_of(store: &MemStore, acme: Option<Rung>, lib: Option<&Library>) -> Tree {
    let own = store.list(&Root::Own).unwrap();
    let spaces = acme
        .map(|rung| {
            let l = store.list(&Root::Space(ACME.into())).unwrap();
            vec![Space { record: ACME.into(), name: "Acme".into(), rung, files_hidden: false, files: l.files, folders: l.folders }]
        })
        .unwrap_or_default();
    build(&Sources { files: own.files, folders: own.folders, spaces, photos: lib, ..Default::default() }, System::Windows)
}

fn own(p: &str) -> Target {
    Target::Store(Spot::own(p))
}

fn wrote(store: &mut MemStore, at: Target, n: u64, bytes: &str) -> Event {
    store.stages.insert(StageId(n), bytes.as_bytes().to_vec());
    Event::Wrote { at, stage: StageId(n) }
}

fn renamed(a: &str, b: &str) -> Event {
    Event::Renamed { from: own(a), to: own(b) }
}

fn deleted(a: &str) -> Event {
    Event::Deleted { at: own(a) }
}

#[test]
fn libreoffice_save_is_a_new_version() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("doc.odt"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    let lock = wrote(&mut store, own(".~lock.doc.odt#"), 1, "lock");
    assert_eq!(s.record(&t, lock, "soffice", T0), Ok(Outcome::LocalOnly));
    let tmp = wrote(&mut store, own("lu1234.tmp"), 2, "two");
    s.record(&t, tmp, "soffice", T0).unwrap();
    s.record(&t, renamed("lu1234.tmp", "doc.odt"), "soffice", T0).unwrap();
    s.record(&t, deleted(".~lock.doc.odt#"), "soffice", T0).unwrap();
    assert!(s.commit(&t, &mut store, T0 + 1).committed.is_empty(), "not settled yet");
    let r = s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, [format!("put doc.odt on Some({v1:?})")]);
    assert_eq!(r.committed.len(), 1);
    assert_eq!(store.bytes(&Spot::own("doc.odt")), Some(&b"two"[..]));
    assert_eq!(store.history[&Spot::own("doc.odt")].len(), 2, "its history continues");
    assert!(s.is_empty());
}

#[test]
fn vim_save_is_a_new_version() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("notes.txt"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    let swap = wrote(&mut store, own(".notes.txt.swp"), 1, "swap");
    s.record(&t, swap, "vim", T0).unwrap();
    let probe = wrote(&mut store, own("4913"), 2, "");
    s.record(&t, probe, "vim", T0).unwrap();
    s.record(&t, deleted("4913"), "vim", T0).unwrap();
    s.record(&t, renamed("notes.txt", "notes.txt~"), "vim", T0).unwrap();
    let new = wrote(&mut store, own("notes.txt"), 3, "two");
    s.record(&t, new, "vim", T0).unwrap();
    s.record(&t, deleted("notes.txt~"), "vim", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, [format!("put notes.txt on Some({v1:?})")]);
    assert_eq!(store.bytes(&Spot::own("notes.txt")), Some(&b"two"[..]));
}

#[test]
fn word_save_is_a_new_version() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("doc.docx"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    let owner = wrote(&mut store, own("~$doc.docx"), 1, "owner");
    s.record(&t, owner, "winword", T0).unwrap();
    let tmp = wrote(&mut store, own("~WRL0001.tmp"), 2, "two");
    s.record(&t, tmp, "winword", T0).unwrap();
    s.record(&t, renamed("doc.docx", "~WRL0002.tmp"), "winword", T0).unwrap();
    s.record(&t, renamed("~WRL0001.tmp", "doc.docx"), "winword", T0).unwrap();
    s.record(&t, deleted("~WRL0002.tmp"), "winword", T0).unwrap();
    s.record(&t, deleted("~$doc.docx"), "winword", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, [format!("put doc.docx on Some({v1:?})")]);
    assert_eq!(store.history[&Spot::own("doc.docx")].len(), 2);
    assert!(s.is_empty());
}

#[test]
fn renames_are_one_change() {
    let mut store = MemStore::default();
    store.seed(&Spot::own("a.txt"), b"a");
    store.seed(&Spot::own("Docs/x.txt"), b"x");
    store.seed(&Spot::own("Docs/y/z.txt"), b"z");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    s.record(&t, renamed("a.txt", "b.txt"), "explorer", T0).unwrap();
    s.record(&t, renamed("Docs", "Papers"), "explorer", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, ["rename a.txt to b.txt", "rename folder Docs to Papers"]);
    assert!(store.bytes(&Spot::own("Papers/y/z.txt")).is_some() && store.bytes(&Spot::own("Docs/x.txt")).is_none());
    assert!(s.is_empty());
}

#[test]
fn new_folders_and_files_inside() {
    let mut store = MemStore::default();
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    s.record(&t, Event::Made { at: own("New") }, "explorer", T0).unwrap();
    let inner = Target::Store(Spot::own("New")).child("a.txt").unwrap();
    let w = wrote(&mut store, inner, 1, "a");
    s.record(&t, w, "explorer", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, ["mkdir New", "put New/a.txt on None"]);
}

// a save on top of an old version becomes a conflict beside the file;
// never an overwrite
#[test]
fn save_on_an_old_version_is_a_conflict_beside() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("r.txt"), b"one");
    let t = tree_of(&store, None, None);
    store.seed(&Spot::own("r.txt"), b"theirs");
    let mut s = Stage::new();
    let w = wrote(&mut store, own("r.txt"), 1, "mine");
    s.record(&t, w, "editor", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.calls, [format!("put r.txt on Some({v1:?})")]);
    assert_eq!(store.bytes(&Spot::own("r.txt")), Some(&b"theirs"[..]));
    assert_eq!(store.bytes(&Spot::own("r (conflict).txt")), Some(&b"mine"[..]));
}

// threat: a view-only member changes a file anyway. Every write in a space
// read at Read or Comment is refused by the core, and one recorded before
// the rung fell is refused before any call
#[test]
fn threat_view_only_member_writes_refused() {
    for rung in [Rung::Read, Rung::Comment] {
        let mut store = MemStore::default();
        store.seed(&Spot::space(ACME, "plan.txt"), b"p");
        store.seed(&Spot::own("mine.txt"), b"m");
        let t = tree_of(&store, Some(rung), None);
        let mut s = Stage::new();
        let at = |p: &str| Target::Store(Spot::space(ACME, p));
        let w = wrote(&mut store, at("plan.txt"), 1, "x");
        assert_eq!(s.record(&t, w, "editor", T0), Err(Refused::ReadOnly));
        let w = wrote(&mut store, at("new.txt"), 2, "x");
        assert_eq!(s.record(&t, w, "editor", T0), Err(Refused::ReadOnly));
        assert_eq!(s.record(&t, Event::Made { at: at("Dir") }, "explorer", T0), Err(Refused::ReadOnly));
        assert_eq!(s.record(&t, Event::Deleted { at: at("plan.txt") }, "explorer", T0), Err(Refused::ReadOnly));
        assert_eq!(s.record(&t, Event::Renamed { from: at("plan.txt"), to: at("p2.txt") }, "explorer", T0), Err(Refused::ReadOnly));
        assert_eq!(s.record(&t, Event::Renamed { from: own("mine.txt"), to: at("mine.txt") }, "explorer", T0), Err(Refused::ReadOnly));
        // a move out of a read-only space is a copy only
        s.record(&t, Event::Renamed { from: at("plan.txt"), to: own("plan.txt") }, "explorer", T0).unwrap();
        s.commit(&t, &mut store, T0 + SETTLE_DELETE);
        assert_eq!(store.calls, ["copy plan.txt to plan.txt"]);
        assert!(store.bytes(&Spot::space(ACME, "plan.txt")).is_some());
    }
    let mut store = MemStore::default();
    let writer = tree_of(&store, Some(Rung::Write), None);
    let mut s = Stage::new();
    let w = wrote(&mut store, Target::Store(Spot::space(ACME, "new.txt")), 1, "x");
    s.record(&writer, w, "editor", T0).unwrap();
    let fell = tree_of(&store, Some(Rung::Read), None);
    let r = s.commit(&fell, &mut store, T0 + SETTLE);
    assert!(store.calls.is_empty());
    assert_eq!(r.refused, [(Spot::space(ACME, "new.txt"), "You can only view this".to_string())]);
    assert!(s.pending(&Spot::space(ACME, "new.txt")), "kept on this device");
    // the edge refusing (a grant taken back meanwhile) keeps it local too
    let mut store = MemStore::default();
    store.refuse.insert(Root::Space(ACME.into()));
    let mut s = Stage::new();
    let w = wrote(&mut store, Target::Store(Spot::space(ACME, "new.txt")), 1, "x");
    s.record(&writer, w, "editor", T0).unwrap();
    let r = s.commit(&writer, &mut store, T0 + SETTLE);
    assert_eq!(r.refused.len(), 1);
    assert!(s.pending(&Spot::space(ACME, "new.txt")));
}

#[test]
fn top_and_space_folders_stay() {
    let mut store = MemStore::default();
    store.seed(&Spot::space(ACME, "plan.txt"), b"p");
    let t = tree_of(&store, Some(Rung::Manage), None);
    let mut s = Stage::new();
    assert_eq!(target_in(&t, &Id::root(), "Music"), Err(Refused::Top));
    assert_eq!(target_in(&t, &Id::files(), "x.txt"), Ok(own("x.txt")));
    let acme = Id::space(ACME, b"", true);
    assert_eq!(target_in(&t, &Id::files(), "acme"), Ok(Target::Store(Spot::space(ACME, ""))));
    assert_eq!(target_in(&t, &acme, "n.txt"), Ok(Target::Store(Spot::space(ACME, "n.txt"))));
    assert_eq!(target_in(&t, &Id::files(), ".."), Err(Refused::Name("not a usable name: \"..\"".into())));
    assert_eq!(s.record(&t, Event::Deleted { at: Target::Store(Spot::space(ACME, "")) }, "explorer", T0), Err(Refused::Fixed));
    assert_eq!(s.record(&t, Event::Deleted { at: own("") }, "explorer", T0), Err(Refused::Fixed));
    assert_eq!(s.record(&t, Event::Link { at: own("l") }, "ln", T0), Err(Refused::Link));
}

#[test]
fn litter_never_uploaded() {
    let mut store = MemStore::default();
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    for (i, n) in ["desktop.ini", "Thumbs.db", ".DS_Store", "._photo.jpg", "~$report.docx", ".~lock.a.odt#", "a.txt.swp"].iter().enumerate() {
        let w = wrote(&mut store, own(n), i as u64, "x");
        assert_eq!(s.record(&t, w, "finder", T0), Ok(Outcome::LocalOnly), "{n}");
    }
    s.commit(&t, &mut store, T0 + SETTLE_DELETE);
    assert!(store.calls.is_empty());
    assert!(litter("save.tmp", true) && !litter("save.tmp", false));
}

fn seeded(n: usize) -> (MemStore, Tree) {
    let mut store = MemStore::default();
    for i in 0..n {
        store.seed(&Spot::own(&format!("f/{i:04}.doc")), b"x");
    }
    let t = tree_of(&store, None, None);
    (store, t)
}

// threat: ransomware deletes or encrypts through the folder. 300
// deletions in a minute stop and ask; "Put them back" restores them
#[test]
fn threat_ransomware_mass_delete_stops_and_asks() {
    let (mut store, t) = seeded(300);
    let mut s = Stage::new();
    for i in 0..300u64 {
        s.record(&t, deleted(&format!("f/{i:04}.doc")), "evil.exe", T0 + i / 5).unwrap();
        s.commit(&t, &mut store, T0 + i / 5);
    }
    let r = s.commit(&t, &mut store, T0 + 120);
    assert_eq!(store.deletions(), 0, "not one deletion committed");
    assert_eq!(r.questions, [Question { program: "evil.exe".into(), deletions: 300, rewrites: 0, upto: 300 }]);
    let back = s.answer(&t, "evil.exe", false, T0 + 130);
    assert_eq!(back.len(), 300);
    assert_eq!(s.deletions(), 0);
    let r = s.commit(&t, &mut store, T0 + 400);
    assert!(r.questions.is_empty());
    assert_eq!(store.deletions(), 0);
    assert_eq!(store.files.len(), 300);

    // "Delete them": they go, restorable from history
    let (mut store, t) = seeded(300);
    let mut s = Stage::new();
    for i in 0..300u64 {
        s.record(&t, deleted(&format!("f/{i:04}.doc")), "cleaner", T0).unwrap();
    }
    assert_eq!(s.commit(&t, &mut store, T0 + SETTLE_DELETE).questions.len(), 1);
    s.answer(&t, "cleaner", true, T0 + SETTLE_DELETE);
    s.commit(&t, &mut store, T0 + SETTLE_DELETE + 1);
    assert_eq!((store.deletions(), store.files.len()), (300, 0));
    assert!(store.history.values().all(|h| h.len() == 2), "kept in history");
}

// deletions slower than the line at first: those committed before the
// question are restored with the rest; another program is not held
#[test]
fn threat_ransomware_slow_start_put_back_restores_committed() {
    let (mut store, t) = seeded(260);
    let mut s = Stage::new();
    s.record(&t, deleted("f/0259.doc"), "explorer", T0).unwrap();
    for i in 0..259u64 {
        let now = T0 + i;
        s.record(&t, deleted(&format!("f/{i:04}.doc")), "evil.exe", now).unwrap();
        s.commit(&t, &mut store, now);
    }
    assert!(store.deletions() > 0 && store.deletions() < 259);
    s.commit(&t, &mut store, T0 + 400);
    let back = s.answer(&t, "evil.exe", false, T0 + 400);
    assert_eq!(back.len(), 259);
    s.commit(&t, &mut store, T0 + 401);
    assert_eq!(store.files.len(), 259, "all of evil.exe's back, explorer's one deletion stands");
    assert!(store.bytes(&Spot::own("f/0259.doc")).is_none());
}

// threat: ransomware deletes by renaming. 300 renames onto names that
// never leave the device, or out into another root, stop and ask like
// deletions; "Put them back" restores them and nothing reaches storage
#[test]
fn threat_ransomware_renames_onto_litter_or_out_are_deletions() {
    for out in [false, true] {
        let mut store = MemStore::default();
        for i in 0..300 {
            store.seed(&Spot::own(&format!("f/{i:04}.doc")), b"x");
        }
        let t = tree_of(&store, Some(Rung::Write), None);
        let mut s = Stage::new();
        for i in 0..300u64 {
            let to = if out { Target::Store(Spot::space(ACME, &format!("{i:04}.doc"))) } else { own(&format!("f/~${i:04}.doc")) };
            s.record(&t, Event::Renamed { from: own(&format!("f/{i:04}.doc")), to }, "evil.exe", T0 + i / 5).unwrap();
            s.commit(&t, &mut store, T0 + i / 5);
        }
        let r = s.commit(&t, &mut store, T0 + 120);
        assert_eq!(r.questions.len(), 1, "out: {out}");
        assert!(store.calls.is_empty(), "out: {out}: {:?}", store.calls.first());
        assert_eq!(s.answer(&t, "evil.exe", false, T0 + 130).len(), 300);
        assert!(s.is_empty(), "the moves are undone too");
        s.commit(&t, &mut store, T0 + 500);
        assert!(store.calls.is_empty());
        assert_eq!(store.files.len(), 300);
    }
}

// renamed, then deleted under the new name: the deletion of the stored
// file still counts, and is held
#[test]
fn threat_ransomware_rename_then_delete_counts() {
    let (mut store, t) = seeded(300);
    let mut s = Stage::new();
    for i in 0..300u64 {
        s.record(&t, renamed(&format!("f/{i:04}.doc"), &format!("f/{i:04}.x")), "evil.exe", T0).unwrap();
        s.record(&t, deleted(&format!("f/{i:04}.x")), "evil.exe", T0).unwrap();
    }
    let r = s.commit(&t, &mut store, T0 + SETTLE_DELETE);
    assert_eq!(r.questions.len(), 1);
    assert_eq!(store.deletions(), 0);
}

// ordinary renames, editors' saves by rename among them, do not trip it
#[test]
fn ordinary_renames_are_not_deletions() {
    let (mut store, t) = seeded(300);
    let mut s = Stage::new();
    for i in 0..300u64 {
        s.record(&t, renamed(&format!("f/{i:04}.doc"), &format!("f/{i:04} final.doc")), "explorer", T0).unwrap();
    }
    let r = s.commit(&t, &mut store, T0 + SETTLE);
    assert!(r.questions.is_empty());
    assert_eq!(r.committed.len(), 300);
    assert_eq!(store.deletions(), 0);
}

// rewrites go on, history keeps the old versions, and they are reported
#[test]
fn mass_rewrites_go_on_and_are_reported() {
    let (mut store, t) = seeded(250);
    let mut s = Stage::new();
    for i in 0..250u64 {
        let w = wrote(&mut store, own(&format!("f/{i:04}.doc")), i, "encrypted");
        s.record(&t, w, "evil.exe", T0).unwrap();
    }
    let r = s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(r.committed.len(), 250);
    assert_eq!(r.questions, [Question { program: "evil.exe".into(), deletions: 0, rewrites: 250, upto: 0 }]);
    assert!(store.history.values().all(|h| h.len() == 2 && h[0].2 == b"x"));
}

fn photo(n: u8, name: &str) -> Item {
    let id = [n; 32];
    Item {
        id,
        fp: id,
        content: hex::encode(id),
        taken: 1,
        offset_minutes: 0,
        bytes: 10,
        width: 1,
        height: 1,
        media: 0,
        duration_ms: 0,
        name: name.into(),
        kind: "jpeg".into(),
        camera: None,
        place: None,
        caption: None,
        screenshot: false,
        favourite: false,
        hidden: false,
        trashed: None,
        edits: None,
        from: None,
        changed: 0,
        dated: false,
    }
}

// each folder action gives exactly the library change in the table, and
// none deletes bytes or reaches storage's own calls
#[test]
fn photos_actions_map_to_library_changes() {
    let mut store = MemStore::default();
    let va = store.seed(&Spot::own("a.jpg"), b"jpeg");
    store.seed(&Spot::own("notes.txt"), b"text");
    let mut lib = Library::default();
    lib.take(photo(1, "IMG_1.JPG"));
    lib.take(photo(2, "IMG_2.JPG"));
    let t = tree_of(&store, None, Some(&lib));
    let (e1, e2) = ([1u8; 32], [2u8; 32]);
    assert_eq!(target_in(&t, &Id::photos(), "img_1.jpg"), Ok(Target::Photo(e1)));
    assert_eq!(target_in(&t, &Id::photos(), "new.jpg"), Ok(Target::NewPhoto("new.jpg".into())));
    let mut s = Stage::new();
    let rec = |s: &mut Stage, ev| s.record(&t, ev, "explorer", T0);
    let p = |c| Ok(Outcome::Photos(c));
    assert_eq!(rec(&mut s, Event::Renamed { from: Target::Photo(e1), to: Target::NewPhoto("Beach.JPG".into()) }), p(Lib::Rename { entry: e1, name: "Beach.JPG".into() }));
    assert_eq!(rec(&mut s, Event::Deleted { at: Target::Photo(e1) }), p(Lib::Trash { entry: e1 }));
    assert_eq!(rec(&mut s, Event::MovedOut { at: Target::Photo(e2) }), p(Lib::TrashAfterDownload { entry: e2 }));
    assert_eq!(
        rec(&mut s, Event::Renamed { from: Target::Photo(e2), to: own("Saved/IMG_2.JPG") }),
        p(Lib::SaveToFilesThenTrash { entry: e2, to: Spot::own("Saved/IMG_2.JPG") })
    );
    assert_eq!(
        rec(&mut s, Event::Renamed { from: own("a.jpg"), to: Target::NewPhoto("a.jpg".into()) }),
        p(Lib::ImportFromFiles { from: Spot::own("a.jpg"), version: Some(va) })
    );
    assert_eq!(rec(&mut s, Event::Renamed { from: own("notes.txt"), to: Target::NewPhoto("notes.txt".into()) }), Err(Refused::NotMedia("notes.txt".into())));
    assert_eq!(rec(&mut s, Event::Wrote { at: Target::NewPhoto("b.HEIC".into()), stage: StageId(1) }), p(Lib::Import { name: "b.HEIC".into(), stage: StageId(1) }));
    assert_eq!(rec(&mut s, Event::Wrote { at: Target::NewPhoto("x.pdf".into()), stage: StageId(2) }), Err(Refused::NotMedia("x.pdf".into())));
    assert_eq!(rec(&mut s, Event::Wrote { at: Target::Photo(e1), stage: StageId(3) }), p(Lib::NewOriginal { entry: e1, stage: StageId(3) }));
    assert_eq!(rec(&mut s, Event::Made { at: Target::NewPhoto("Trip".into()) }), Ok(Outcome::LocalOnly));
    assert_eq!(
        rec(&mut s, Event::DroppedFolder { files: vec![("Trip/a.jpg".into(), StageId(4)), ("Trip/day 2/b.mp4".into(), StageId(5)), ("Trip/list.txt".into(), StageId(6))] }),
        p(Lib::ImportFlat { imports: vec![("a.jpg".into(), StageId(4)), ("b.mp4".into(), StageId(5))], left: vec!["Trip/list.txt".into()] })
    );
    assert_eq!(s.take_photos().len(), 8);
    s.commit(&t, &mut store, T0 + SETTLE_DELETE);
    assert!(store.calls.is_empty(), "Photos' edits go through the library's writer, never storage's deletion");
    assert!(store.bytes(&Spot::own("a.jpg")).is_some(), "an import keeps the file in Files");
}

// A file open for writing never commits half written; a change recorded
// while a batch's calls are made (no lock held) is kept, on the version
// the batch made, never a conflict with itself
#[test]
fn held_files_wait_and_changes_during_a_batch_are_kept() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("a.txt"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    let w = wrote(&mut store, own("a.txt"), 1, "two");
    s.record(&t, w, "editor", T0).unwrap();
    s.hold(&Spot::own("a.txt"));
    assert!(s.commit(&t, &mut store, T0 + SETTLE * 10).committed.is_empty(), "open: held");
    s.unhold(&Spot::own("a.txt"), T0 + 100);
    assert!(s.commit(&t, &mut store, T0 + 101).committed.is_empty(), "quiet from the close");
    let mut batch = s.take(&t, T0 + 100 + SETTLE);
    assert_eq!(batch.ops().count(), 1);
    // written again while the batch runs
    let again = wrote(&mut store, own("a.txt"), 2, "three");
    s.record(&t, again, "editor", T0 + 103).unwrap();
    batch.run(&mut store);
    s.finish(batch, T0 + 103);
    assert_eq!(store.bytes(&Spot::own("a.txt")), Some(&b"two"[..]));
    assert!(s.pending(&Spot::own("a.txt")), "the later change stays");
    let t = tree_of(&store, None, None);
    s.commit(&t, &mut store, T0 + 200);
    assert_eq!(store.bytes(&Spot::own("a.txt")), Some(&b"three"[..]), "on the version the batch made: no conflict");
    assert!(!store.files.keys().any(|k| k.path.contains("conflict")));
    let _ = v1;
}

// A save on the version a handle opened at: the file moved on since, so it
// is a conflict beside it
#[test]
fn wrote_on_an_old_version_is_a_conflict() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("a.txt"), b"one");
    store.seed(&Spot::own("a.txt"), b"theirs");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    store.stages.insert(StageId(1), b"mine".to_vec());
    s.wrote_on(&t, Spot::own("a.txt"), StageId(1), Some(v1), "editor", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.bytes(&Spot::own("a.txt")), Some(&b"theirs"[..]));
    assert_eq!(store.bytes(&Spot::own("a (conflict).txt")), Some(&b"mine"[..]));
}

// Over the line across all programs together: two programs deleting 120
// each are held, as one deleting 240 would be. A question's count is
// exactly what its answer settles; deletions after it stay held and are
// asked about anew
#[test]
fn threat_ransomware_all_programs_together_are_counted() {
    use commonty_drive::guard::Guard;
    let mut g = Guard::default();
    let mut ids = (Vec::new(), Vec::new());
    for i in 0..120 {
        ids.0.push(g.deleted("tool-a", T0 + i));
        ids.1.push(g.deleted("tool-b", T0 + i));
    }
    assert!(g.holds("tool-a", ids.0[0]) && g.holds("tool-b", ids.1[0]), "240 together: held");
    let q = g.questions(T0 + 130);
    assert_eq!(q.iter().map(|q| (q.program.as_str(), q.deletions)).collect::<Vec<_>>(), [("tool-a", 120), ("tool-b", 120)]);
    // a deletion made after the question was shown
    let late = g.deleted("tool-a", T0 + 135);
    g.allow("tool-a", q[0].upto);
    assert!(ids.0.iter().all(|id| !g.holds("tool-a", *id)), "the 120 shown go");
    assert!(g.holds("tool-a", late), "the one after stays held");
    let again = g.questions(T0 + 140);
    assert_eq!((again[0].program.as_str(), again[0].deletions, again[0].upto), ("tool-a", 1, late), "and is asked about anew");
    assert!(g.holds("tool-b", ids.1[5]));
    assert!(g.put_back("tool-b", q[1].upto).is_empty());
    g.allow("tool-a", late);
    assert!(g.questions(T0 + 150).is_empty(), "all answered");
    assert!(!g.holding("tool-a") && !g.holding("tool-b"));
    // a normal mix under the line goes
    let mut g = Guard::default();
    let a: Vec<u64> = (0..120).map(|i| g.deleted("nautilus", T0 + i)).collect();
    let b: Vec<u64> = (0..60).map(|i| g.deleted("rm", T0 + i)).collect();
    assert!(!g.holds("nautilus", a[0]) && !g.holds("rm", b[0]));
    assert!(g.questions(T0 + 200).is_empty());
}

// Through the stage: "Delete them" for a question settles what it showed,
// and a deletion recorded after it was shown is not committed
#[test]
fn threat_ransomware_an_answer_covers_only_what_it_showed() {
    let mut store = MemStore::default();
    for i in 0..230 {
        store.seed(&Spot::own(&format!("f{i:03}")), b"x");
    }
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    for i in 0..229 {
        s.record(&t, deleted(&format!("f{i:03}")), "evil.exe", T0).unwrap();
    }
    let q = s.commit(&t, &mut store, T0 + SETTLE_DELETE).questions;
    assert_eq!(store.deletions(), 0);
    assert_eq!(q[0].deletions, 229);
    s.record(&t, deleted("f229"), "evil.exe", T0 + 61).unwrap();
    s.answer_upto(&t, "evil.exe", true, q[0].upto, T0 + 62);
    let r = s.commit(&t, &mut store, T0 + 62 + SETTLE_DELETE);
    assert_eq!(store.deletions(), 229, "exactly the ones shown");
    assert!(store.files.contains_key(&Spot::own("f229")), "the late one held");
    assert_eq!(r.questions.len(), 1);
    assert_eq!(r.questions[0].deletions, 1);
}

// A space that cannot be reached, or that refuses, never holds up the
// person's own files: each root commits on its own
#[test]
fn a_space_away_never_holds_up_own_files() {
    let mut store = MemStore::default();
    store.seed(&Spot::space(ACME, "plan.txt"), b"one");
    let t = tree_of(&store, Some(Rung::Write), None);
    let mut s = Stage::new();
    let a = wrote(&mut store, Target::Store(Spot::space(ACME, "plan.txt")), 1, "two");
    s.record(&t, a, "editor", T0).unwrap();
    let b = wrote(&mut store, own("mine.txt"), 2, "mine");
    s.record(&t, b, "editor", T0).unwrap();
    store.away.insert(Root::Space(ACME.into()));
    let r = s.commit(&t, &mut store, T0 + SETTLE);
    assert_eq!(store.bytes(&Spot::own("mine.txt")), Some(&b"mine"[..]), "own files commit");
    assert!(r.later.is_some());
    assert!(s.pending(&Spot::space(ACME, "plan.txt")), "the space's change waits");
    store.away.clear();
    s.commit(&t, &mut store, T0 + SETTLE + commonty_drive::stage::WAIT_FIRST);
    assert_eq!(store.bytes(&Spot::space(ACME, "plan.txt")), Some(&b"two"[..]));
}

// Calls through two stores keep the batch's order: a move of an own file
// into a space waits while an own call before it was put off, and the
// space's store never runs ahead of an own call it may follow
#[test]
fn calls_for_two_stores_keep_their_order() {
    use commonty_drive::stage::Op;
    let own_only = |op: &Op| op.roots().iter().all(|r| **r == Root::Own);
    let mut store = MemStore::default();
    store.seed(&Spot::own("x.txt"), b"x");
    let t = tree_of(&store, Some(Rung::Write), None);
    let mut s = Stage::new();
    s.record(&t, Event::Made { at: own("d") }, "files", T0).unwrap();
    s.record(&t, Event::Renamed { from: own("x.txt"), to: Target::Store(Spot::space(ACME, "x.txt")) }, "files", T0).unwrap();
    store.away.insert(Root::Own);
    let mut batch = s.take(&t, T0 + SETTLE_DELETE + 1);
    assert!(batch.ops().any(|o| matches!(o, Op::Copy { .. })));
    batch.run_where(&mut store, &own_only);
    batch.run_where(&mut store, &|o| !own_only(o));
    assert!(!store.calls.iter().any(|c| c.starts_with("copy")), "the move waits for the own call before it: {:?}", store.calls);
    s.finish(batch, T0 + SETTLE_DELETE + 1);
    assert!(store.bytes(&Spot::space(ACME, "x.txt")).is_none());
    store.away.clear();
    let mut batch = s.take(&t, T0 + SETTLE_DELETE + 2);
    batch.run_where(&mut store, &own_only);
    batch.run_where(&mut store, &|o| !own_only(o));
    s.finish(batch, T0 + SETTLE_DELETE + 2);
    let made = store.calls.iter().position(|c| c.starts_with("mkdir")).unwrap();
    let copied = store.calls.iter().position(|c| c.starts_with("copy")).unwrap();
    assert!(made < copied, "in the batch's order: {:?}", store.calls);
    assert_eq!(store.bytes(&Spot::space(ACME, "x.txt")), Some(&b"x"[..]));
}

// A folder renamed onto the name another folder left, in one commit: the
// one leaving goes first, and every file is where it was put
#[test]
fn threat_a_folder_onto_a_name_just_left_loses_nothing() {
    let mut store = MemStore::default();
    for p in ["A/x.txt", "A/only a.txt", "B/x.txt", "B/only b.txt"] {
        store.seed(&Spot::own(p), p.as_bytes());
    }
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    s.record(&t, renamed("A", "Z"), "files", T0).unwrap();
    s.record(&t, renamed("B", "A"), "files", T0).unwrap();
    s.commit(&t, &mut store, T0 + SETTLE);
    let now: Vec<(&str, &[u8])> = store.files.iter().map(|(k, f)| (k.path.as_str(), f.bytes.as_slice())).collect();
    assert_eq!(now, [("A/only b.txt", &b"B/only b.txt"[..]), ("A/x.txt", b"B/x.txt"), ("Z/only a.txt", b"A/only a.txt"), ("Z/x.txt", b"A/x.txt")]);
    assert!(s.is_empty());
}

// A new file made where another was renamed away from, still open while the
// rename commits, is saved under its own name once closed: not dropped with
// the rename, and no conflict beside
#[test]
fn threat_a_new_file_where_one_was_renamed_away_is_kept() {
    let mut store = MemStore::default();
    store.seed(&Spot::own("a.txt"), b"old");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    s.record(&t, renamed("a.txt", "b.txt"), "files", T0).unwrap();
    let w = wrote(&mut store, own("a.txt"), 1, "new");
    s.record(&t, w, "files", T0).unwrap();
    s.hold(&Spot::own("a.txt"));
    s.commit(&t, &mut store, T0 + SETTLE);
    let t = tree_of(&store, None, None);
    s.unhold(&Spot::own("a.txt"), T0 + 10);
    s.commit(&t, &mut store, T0 + 10 + SETTLE);
    assert_eq!(store.files.len(), 2);
    assert_eq!(store.bytes(&Spot::own("a.txt")), Some(&b"new"[..]));
    assert_eq!(store.bytes(&Spot::own("b.txt")), Some(&b"old"[..]));
    assert!(s.is_empty());
}

fn live(store: &MemStore) -> Vec<String> {
    let mut b: Vec<String> = store.files.values().map(|f| String::from_utf8(f.bytes.clone()).unwrap()).collect();
    b.sort();
    b
}

// Another device's file arrives where one was made or moved to here, and
// the listing is read again before the change commits: both are kept
#[test]
fn threat_a_file_that_arrived_since_is_never_replaced() {
    for moved in [false, true] {
        let mut store = MemStore::default();
        store.seed(&Spot::own("a.txt"), b"mine");
        store.seed(&Spot::own("b.txt"), b"seen");
        let t = tree_of(&store, None, None);
        let mut s = Stage::new();
        let to = if moved {
            s.record(&t, renamed("a.txt", "b.txt"), "files", T0).unwrap();
            "b.txt"
        } else {
            let w = wrote(&mut store, own("n.txt"), 1, "new");
            s.record(&t, w, "files", T0).unwrap();
            "n.txt"
        };
        store.seed(&Spot::own(to), b"theirs");
        let t = tree_of(&store, None, None);
        s.commit(&t, &mut store, T0 + SETTLE);
        assert!(live(&store).contains(&"theirs".to_string()), "moved {moved}: replaced unseen: {:?}", live(&store));
        assert!(live(&store).contains(&if moved { "mine" } else { "new" }.to_string()), "moved {moved}: {:?}", live(&store));
    }
}

// A file deleted here that another device saved since is not deleted: that
// version was never seen, whether it was listed before the commit or not
#[test]
fn threat_a_version_that_arrived_since_is_never_deleted() {
    for listed in [false, true] {
        let mut store = MemStore::default();
        store.seed(&Spot::own("a.txt"), b"one");
        let mut t = tree_of(&store, None, None);
        let mut s = Stage::new();
        s.record(&t, deleted("a.txt"), "files", T0).unwrap();
        store.seed(&Spot::own("a.txt"), b"theirs");
        if listed {
            t = tree_of(&store, None, None);
        }
        for i in 1..4 {
            s.commit(&t, &mut store, T0 + SETTLE_DELETE * i);
            t = tree_of(&store, None, None);
        }
        assert_eq!(live(&store), ["theirs"], "listed {listed}");
        assert!(s.is_empty(), "it shows again");
    }
}

// Renamed with new bytes, and the call after the rename fails: the bytes
// are saved at the next step
#[test]
fn threat_a_rename_cut_off_keeps_the_new_bytes() {
    let mut store = MemStore::default();
    store.seed(&Spot::own("a.txt"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    let w = wrote(&mut store, own("a.txt"), 1, "two");
    s.record(&t, w, "files", T0).unwrap();
    s.record(&t, renamed("a.txt", "b.txt"), "files", T0).unwrap();
    // the staged bytes cannot be read yet: the calls that need them fail
    let bytes = store.stages.remove(&StageId(1)).unwrap();
    store.stages_later = true;
    s.commit(&t, &mut store, T0 + SETTLE);
    store.stages_later = false;
    store.stages.insert(StageId(1), bytes);
    for i in 1..4 {
        let t = tree_of(&store, None, None);
        s.commit(&t, &mut store, T0 + SETTLE_DELETE * i);
    }
    assert_eq!(live(&store), ["two"]);
    assert!(store.files.contains_key(&Spot::own("b.txt")));
}

// The same for a file moved here, opened, and saved by another device before
// this save: both are kept
#[test]
fn threat_a_save_on_a_moved_file_never_replaces_one_that_arrived() {
    let mut store = MemStore::default();
    let v1 = store.seed(&Spot::own("a.txt"), b"one");
    let t = tree_of(&store, None, None);
    let mut s = Stage::new();
    s.record(&t, renamed("a.txt", "b.txt"), "editor", T0).unwrap();
    store.seed(&Spot::own("a.txt"), b"theirs");
    let mut t = tree_of(&store, None, None);
    s.listed(&t, T0);
    store.stages.insert(StageId(1), b"mine".to_vec());
    s.wrote_on(&t, Spot::own("b.txt"), StageId(1), Some(v1), "editor", T0).unwrap();
    for i in 1..4 {
        s.commit(&t, &mut store, T0 + SETTLE_DELETE * i);
        t = tree_of(&store, None, None);
        s.listed(&t, T0 + SETTLE_DELETE * i);
    }
    assert_eq!(live(&store), ["mine", "theirs"]);
    assert!(s.is_empty());
}

// commits every other second for an hour against a service that refuses
// every call with `why`: how many calls were made, and the stage after
fn refused_for_an_hour(files: u64, why: &str) -> (u64, Stage, Tree) {
    use commonty_drive::store::StoreError;
    let mut store = MemStore::default();
    let tree = tree_of(&store, None, None);
    let mut s = Stage::new();
    for n in 0..files {
        let ev = wrote(&mut store, own(&format!("f{n}")), n, "x");
        s.record(&tree, ev, "p", 0).unwrap();
    }
    let mut calls = 0;
    for now in (SETTLE..3600).step_by(2) {
        let mut b = s.take(&tree, now);
        while b.next(&|_| true).is_some() {
            calls += 1;
            b.answer(Err(StoreError::Later(why.into())));
        }
        s.finish(b, now);
    }
    (calls, s, tree)
}

#[test]
fn a_refused_file_is_tried_ever_less_often() {
    let (calls, s, _) = refused_for_an_hour(1, "recovery commitment is pending verified data placement");
    // 77 tries in ten seconds were seen in the real app
    assert!((8..=20).contains(&calls), "{calls}");
    let [(_, w)] = &s.waiting()[..] else { panic!("{:?}", s.waiting()) };
    assert_eq!((w.tries as u64, w.since), (calls, SETTLE));
}

#[test]
fn threat_a_refusing_service_is_not_hammered_by_many_files() {
    let (calls, _, _) = refused_for_an_hour(500, "busy");
    // the whole drive's limit: a burst, then one each FAIL_EVERY
    assert!(calls <= commonty_drive::stage::FAILS_AT_ONCE + 3600 / commonty_drive::stage::FAIL_EVERY, "{calls}");
}

#[test]
fn the_services_wait_is_never_cut_short() {
    let (calls, _, _) = refused_for_an_hour(1, "the users service refused (429): slow down; retry after 900 s");
    assert!(calls <= 4, "{calls}");
}

#[test]
fn a_change_of_network_tries_at_once() {
    let (_, mut s, tree) = refused_for_an_hour(1, "offline");
    let due = |s: &mut Stage| !s.plan(&tree, 3600).is_empty();
    let waited = due(&mut s);
    s.network_changed();
    assert!(due(&mut s), "waited before: {waited}");
}

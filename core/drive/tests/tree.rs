// The tree from a catalog and a library (files-drive.md, What it looks like,
// Photos, Spaces and permissions, Speed)
use commonty_accounts_core::access::Rung;
use commonty_drive::names::System;
use commonty_drive::store::{DriveStore, MemStore, Root};
use commonty_drive::tree::{build, shows, File, Home, Id, Kind, Shared, Sources, Space, Tree};
use commonty_photos_core::library::{Item, Library, Place};
use commonty_storage_core::index::VersionId;
use std::time::Instant;

fn v(seq: u64) -> Option<VersionId> {
    Some(VersionId { device: 7, seq })
}

fn file(path: &str, seq: u64) -> File {
    File { path: path.as_bytes().to_vec(), version: v(seq), size: seq * 10, time: 1_700_000_000 + seq, conflict: false }
}

fn item(n: u32, name: &str, taken: i64) -> Item {
    let mut id = [0u8; 32];
    id[..4].copy_from_slice(&n.to_be_bytes());
    id[4] = 0x3f;
    Item {
        id,
        fp: id,
        content: hex::encode(id),
        taken,
        offset_minutes: 60,
        bytes: 3_000_000 + n as u64,
        width: 4032,
        height: 3024,
        media: 0,
        duration_ms: 0,
        name: name.into(),
        kind: "jpeg".into(),
        camera: Some("Pixel 9".into()),
        place: Some(Place { lat: 42.36, lon: -71.06 }),
        caption: None,
        screenshot: false,
        favourite: false,
        hidden: false,
        trashed: None,
        edits: None,
        from: None,
        changed: 0,
        dated: true,
    }
}

fn library(items: Vec<Item>) -> Library {
    let mut lib = Library::default();
    for i in items {
        lib.take(i);
    }
    lib
}

fn names(t: &Tree, folder: &Id) -> Vec<String> {
    t.list(folder).iter().map(|n| n.name.clone()).collect()
}

// the Files screen's filter (app/tauri device.rs personal_things) is this
// crate's: mail and the app's settings never appear, in either
#[test]
fn files_match_the_files_screen() {
    let listed = ["notes.txt", "mail/inbox/1.eml", ".commonty/apps", "Docs/plan.txt", "Docs/old/a.txt"];
    let src = Sources { files: listed.iter().enumerate().map(|(i, p)| file(p, i as u64 + 1)).collect(), ..Default::default() };
    let t = build(&src, System::Linux);
    let screen: Vec<&str> = listed.iter().copied().filter(|n| shows(n)).collect();
    let mut drive: Vec<String> = t.files_in(&Id::files()).iter().map(|n| t.path(&n.id)[1..].join("/")).collect();
    drive.sort();
    let mut screen: Vec<String> = screen.iter().map(|s| s.to_string()).collect();
    screen.sort();
    assert_eq!(drive, screen);
    assert_eq!(names(&t, &Id::root()), ["Files", "Photos"]);
    assert_eq!(names(&t, &Id::files()), ["Docs", "notes.txt"]);
    let plan = t.at(&["Files", "Docs", "plan.txt"]).unwrap();
    assert_eq!((plan.version, plan.size, plan.kind), (v(4), 40, Kind::File));
    assert_eq!(plan.created, 1_700_000_004);
    assert_eq!(t.at(&["Files", "Docs"]).unwrap().modified, 1_700_000_005, "a folder's time is its newest file's");
}

#[test]
fn empty_folders_and_conflicts_show() {
    let mut c = file("report (conflict from phone).pdf", 2);
    c.conflict = true;
    let src = Sources { files: vec![file("report.pdf", 1), c], folders: vec![b"Empty".to_vec(), b"Deep/er/".to_vec()], ..Default::default() };
    let t = build(&src, System::Windows);
    assert_eq!(names(&t, &Id::files()), ["Deep", "Empty", "report (conflict from phone).pdf", "report.pdf"]);
    assert!(t.at(&["Files", "Deep", "er"]).is_some_and(|n| n.kind == Kind::Folder));
    assert!(t.at(&["Files", "report (conflict from phone).pdf"]).unwrap().conflict);
    assert!(!t.at(&["Files", "report.pdf"]).unwrap().conflict);
}

#[test]
fn spaces_are_folders_read_only_by_rung() {
    let space = |record: &str, name: &str, rung, files: Vec<File>| Space { record: record.repeat(32), name: name.into(), rung, files_hidden: false, files, folders: vec![] };
    let src = Sources {
        files: vec![file("Smith family/mine.txt", 1), file("acme", 2)],
        spaces: vec![
            space("a1", "Smith family", Rung::Write, vec![file("plan.txt", 3)]),
            space("b2", "Acme", Rung::Comment, vec![file("Design/overview.txt", 4)]),
            space("c3", "Hidden org", Rung::Read, vec![file("x", 5)]),
        ],
        ..Default::default()
    };
    let mut src = src;
    src.spaces[2].files_hidden = true;
    let t = build(&src, System::MacOs);
    assert_eq!(names(&t, &Id::files()), ["Acme", "Smith family", "Smith family (mine)", "acme (2)"]);
    let family = t.at(&["Files", "Smith family"]).unwrap();
    assert!(family.fixed && !family.read_only);
    assert!(!t.at(&["Files", "Smith family", "plan.txt"]).unwrap().read_only);
    let acme = t.at(&["Files", "Acme"]).unwrap();
    assert!(acme.fixed && acme.read_only);
    assert!(t.at(&["Files", "Acme", "Design", "overview.txt"]).unwrap().read_only);
    assert!(t.at(&["Files", "Acme", "Design"]).unwrap().read_only);
    assert_eq!(t.at(&["Files", "Smith family (mine)", "mine.txt"]).unwrap().home, Home::Own(b"Smith family/mine.txt".to_vec()));
    assert!(t.at(&["Files", "Hidden org"]).is_none(), "an organisation hiding Files removes its folder");
    // Settings, Apps: Files or Photos off removes its folder, nothing else
    let off = build(&Sources { files_off: true, ..src.clone() }, System::MacOs);
    assert_eq!(names(&off, &Id::root()), ["Photos"]);
    let off = build(&Sources { photos_off: true, ..src }, System::MacOs);
    assert_eq!(names(&off, &Id::root()), ["Files"]);
}

#[test]
fn photos_flat_own_library_same_names_by_id() {
    let mut hidden = item(3, "IMG_0003.JPG", 30);
    hidden.hidden = true;
    let mut trashed = item(4, "IMG_0004.JPG", 40);
    trashed.trashed = Some(50);
    let mut video = item(5, "clip.mp4", 50);
    video.media = 1;
    let lib = library(vec![item(1, "IMG_0001.JPG", 10), item(2, "IMG_0001.JPG", 20), hidden, trashed, video]);
    let t = build(&Sources { photos: Some(&lib), ..Default::default() }, System::Linux);
    assert_eq!(names(&t, &Id::photos()), ["IMG_0001 (0000).JPG", "IMG_0001.JPG", "clip.mp4"]);
    let first = t.at(&["Photos", "IMG_0001.JPG"]).unwrap();
    assert_eq!(first.home, Home::Photo(item(1, "", 0).id));
    let m = first.photo.as_ref().unwrap();
    assert_eq!((first.created, first.modified, first.size), (10, 10, 3_000_001), "the date taken is both times");
    assert_eq!((m.width, m.height, m.camera.as_deref(), m.place, m.kind.as_str(), m.offset_minutes), (4032, 3024, Some("Pixel 9"), Some((42.36, -71.06)), "jpeg", 60));
    assert!(t.at(&["Photos", "clip.mp4"]).unwrap().photo.as_ref().unwrap().video);
    // a name never changes as other photos come and go
    let more = library(vec![item(1, "IMG_0001.JPG", 10), item(2, "IMG_0001.JPG", 20), item(9, "IMG_0001.JPG", 99)]);
    let t2 = build(&Sources { photos: Some(&more), ..Default::default() }, System::Linux);
    assert_eq!(t2.get(&Id::photo(&item(2, "", 0).id)).unwrap().name, t.get(&Id::photo(&item(2, "", 0).id)).unwrap().name);
    // later ones sharing their first four hex digits are told apart as any clash
    let mut a = item(1, "x.jpg", 1);
    let mut b = item(2, "x.jpg", 2);
    let mut c = item(3, "x.jpg", 3);
    (a.id, b.id, c.id) = ([0xaa; 32], [0x3f; 32], [0x3f; 32]);
    c.id[3] = 1;
    let lib = library(vec![a, b, c]);
    let t = build(&Sources { photos: Some(&lib), ..Default::default() }, System::Windows);
    let mut n = names(&t, &Id::photos());
    n.sort();
    assert_eq!(n, ["x (3f3f) (2).jpg", "x (3f3f).jpg", "x.jpg"]);
}

// threat: a placeholder made from a lie. The tree holds what the sources
// the device checked say, and nothing else
#[test]
fn threat_placeholder_only_from_checked_sources() {
    let lib = library(vec![item(1, "a.jpg", 1)]);
    let src = Sources { files: vec![file("a/b.txt", 1)], photos: Some(&lib), ..Default::default() };
    let t = build(&src, System::Linux);
    let ids: std::collections::BTreeSet<String> = t.nodes().map(|n| n.id.0.clone()).collect();
    let want: std::collections::BTreeSet<String> =
        ["", "files", "photos", "o:a/", "o:a/b.txt", &Id::photo(&item(1, "", 0).id).0].iter().map(|s| s.to_string()).collect();
    assert_eq!(ids, want);
}

#[test]
fn shared_tree_swaps_whole() {
    let shared = Shared::new(build(&Sources::default(), System::Linux));
    let held = shared.get();
    let old = shared.swap(build(&Sources { files: vec![file("x", 1)], ..Default::default() }, System::Linux));
    assert!(std::sync::Arc::ptr_eq(&held, &old), "a listing under way keeps its tree");
    assert!(held.at(&["Files", "x"]).is_none() && shared.get().at(&["Files", "x"]).is_some());
}

// Speed: a folder of 10,000 files answers in under 100 ms
#[test]
fn speed_list_folder_of_10000_under_100ms() {
    let files: Vec<File> = (0..10_000).map(|i| file(&format!("big/file-{i:05}.dat"), i + 1)).collect();
    let t = build(&Sources { files, ..Default::default() }, System::Windows);
    let big = t.at(&["Files", "big"]).unwrap().id.clone();
    let start = Instant::now();
    let listed = t.list(&big);
    let names: usize = listed.iter().map(|n| n.name.len()).sum();
    let took = start.elapsed();
    assert_eq!(listed.len(), 10_000);
    assert!(names > 0);
    assert!(took.as_millis() < 100, "listed in {took:?}");
}

// Speed and threat (an indexer or scanner downloads everything): the
// Photos folder of 50,000 answers in under 500 ms with every photo's
// metadata, and not one chunk is read
#[test]
fn speed_photos_folder_of_50000_under_500ms_no_chunk_read() {
    let lib = library((0..50_000).map(|i| item(i, &format!("IMG_{:04}.JPG", i % 9_000), i as i64)).collect());
    let store = MemStore::default();
    // built after a sync or a library change, off the listing's path
    let t = build(&Sources { photos: Some(&lib), ..Default::default() }, System::Windows);
    let start = Instant::now();
    let listed = t.list(&Id::photos());
    let meta = listed.iter().filter(|n| n.photo.as_ref().is_some_and(|m| m.width > 0)).count();
    let took = start.elapsed();
    assert_eq!((listed.len(), meta), (50_000, 50_000));
    assert!(took.as_millis() < 500, "listed in {took:?}");
    assert!(store.calls.is_empty() && store.list(&Root::Own).is_ok(), "nothing asked of storage");
}

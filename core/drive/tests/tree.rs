// The tree from a catalog (files-drive.md, What it looks like, Spaces and permissions, Speed)
use commonty_accounts_core::access::Rung;
use commonty_drive::names::System;
use commonty_drive::tree::{build, shows, File, Home, Id, Kind, Shared, Sources, Space, Tree};
use commonty_storage_core::index::VersionId;
use std::time::Instant;

fn v(seq: u64) -> Option<VersionId> {
    Some(VersionId { device: 7, seq })
}

fn file(path: &str, seq: u64) -> File {
    File { path: path.as_bytes().to_vec(), version: v(seq), size: seq * 10, time: 1_700_000_000 + seq, conflict: false }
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
    assert_eq!(names(&t, &Id::root()), ["Files"]);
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
    // Settings, Apps: Files off removes its folder
    let off = build(&Sources { files_off: true, ..src }, System::MacOs);
    assert!(names(&off, &Id::root()).is_empty());
}

// threat: a placeholder made from a lie. The tree holds what the sources
// the device checked say, and nothing else
#[test]
fn threat_placeholder_only_from_checked_sources() {
    let src = Sources { files: vec![file("a/b.txt", 1)], ..Default::default() };
    let t = build(&src, System::Linux);
    let ids: std::collections::BTreeSet<String> = t.nodes().map(|n| n.id.0.clone()).collect();
    let want: std::collections::BTreeSet<String> =
        ["", "files", "o:a/", "o:a/b.txt"].iter().map(|s| s.to_string()).collect();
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

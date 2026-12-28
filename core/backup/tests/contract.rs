//! What commonty-backup promises its dependents: a file put through a tree
//! comes back byte for byte, a restore never leaves its target, thinning
//! keeps the newest and every kept one, and a mass change holds thinning.

use commonty_backup::paths::safe_join;
use commonty_backup::retention::{plan, Item, Outcome, Policy};
use commonty_backup::store::MemStore;
use commonty_backup::tree::{read_file, read_tree, Entry, Kind, TreeWriter};
use std::path::Path;

#[test]
fn a_file_comes_back_byte_for_byte() {
    let mut store = MemStore::new([7; 32]);
    let data: Vec<u8> = (0..300_000u32).map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
    let root = {
        let mut tw = TreeWriter::new(&mut store, "s");
        let mut e = Entry::new(b"f", Kind::File);
        e.size = data.len() as u64;
        let e = tw.file(e, &mut &data[..]).unwrap();
        tw.root(vec![e]).unwrap()
    };
    let entries = read_tree(&store, &root).unwrap();
    assert_eq!(entries.len(), 1);
    let mut out = Vec::new();
    read_file(&store, &entries[0], &mut out).unwrap();
    assert_eq!(out, data);
}

#[test]
fn restore_never_leaves_its_target() {
    let target = Path::new("/restore/here");
    for bad in [vec![b"..".to_vec()], vec![b"a".to_vec(), b"../../etc".to_vec()], vec![b"/abs".to_vec()], vec![b"a/b".to_vec()]] {
        assert!(safe_join(target, &bad).is_err(), "{bad:?}");
    }
    assert!(safe_join(target, &[b"a".to_vec(), b"b".to_vec()]).unwrap().starts_with(target));
}

fn item(id: &str, day: u64) -> Item {
    Item { id: id.into(), time: day * 86_400, on_demand: false, pinned: false, fully_checked: false, mass_change: false, mass_change_seen: false }
}

#[test]
fn thinning_keeps_the_newest_and_the_pinned() {
    let mut items: Vec<Item> = (0..40).map(|d| item(&format!("b{d:02}"), 20_000 + d)).collect();
    items[0].pinned = true;
    let policy = Policy { keep_all: false, newest: 3, weekly: 0, monthly: 2, keep_on_demand: true };
    let Outcome::Thin(gone) = plan(&policy, &items) else { panic!("held") };
    assert!(!gone.is_empty());
    for kept in ["b39", "b38", "b37", "b00"] {
        assert!(!gone.contains(&kept.to_string()), "{kept}");
    }
}

#[test]
fn a_backup_is_put_back_beside_what_is_there_and_says_what_is_not_back() {
    use commonty_backup::check::Expect;
    use commonty_backup::files::restore_backup;
    use commonty_backup::snapshot::{commit, BackupKind, FolderRoot, Snapshot};
    let mut store = MemStore::new([7; 32]);
    let mut tw = TreeWriter::new(&mut store, "s");
    let mut file = |name: &[u8], data: &[u8]| {
        let mut e = Entry::new(name, Kind::File);
        e.size = data.len() as u64;
        tw.file(e, &mut &data[..]).unwrap()
    };
    let kids = vec![file(b"a", b"one"), file(b"b", b"two")];
    let commonty_backup::tree::Content::Chunks(b) = kids[1].content.clone() else { panic!() };
    let tree = tw.root(kids).unwrap();
    let mut snap = Snapshot::new("laptop", "1", BackupKind::Folders);
    snap.roots.push(FolderRoot { path: b"/home/x/docs".to_vec(), tree, files: 2, bytes: 6 });
    commit(&mut store, "s", &mut snap, &Expect::default(), 1).unwrap();

    let to = tempfile::tempdir().unwrap();
    assert!(restore_backup(&store, "laptop", "1", to.path()).unwrap().whole());
    assert_eq!(std::fs::read(to.path().join("docs/a")).unwrap(), b"one");
    // every copy of one file's bytes damaged: the other file is back, and it is said
    for copy in 0..store.copies {
        store.alter(&b[0].id, copy);
    }
    let r = restore_backup(&store, "laptop", "1", to.path()).unwrap();
    assert!(!r.whole());
    assert_eq!(r.left_out[0].0, to.path().join("docs (2)/b"));
    assert_eq!(std::fs::read(to.path().join("docs/b")).unwrap(), b"two", "the first is as it was");
    assert!(!to.path().join("docs (2)/b").exists());
}

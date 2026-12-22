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

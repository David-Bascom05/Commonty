// Differences (files-drive.md, From other devices to the folder): the
// difference between two trees, applied to the first, gives the second;
// any order of signals ends at the same tree
use commonty_drive::diff::{apply, batches, diff, Change};
use commonty_drive::names::{System, ALL};
use commonty_drive::tree::{build, File, Sources, Tree};
use commonty_photos_core::library::{Item, Library};
use commonty_storage_core::index::VersionId;
use proptest::prelude::*;
use std::collections::BTreeMap;

const PATHS: &[&str] = &["a.txt", "A.TXT", "docs/plan.txt", "docs/old/plan.txt", "docs", "x/y/z/deep.bin", "CON", "report.", "photos.jpg"];

// one catalog change: a path's version, or its deletion
#[derive(Clone, Debug)]
struct Signal {
    path: usize,
    seq: u64,
    size: u64,
    deleted: bool,
}

fn signal() -> impl Strategy<Value = Signal> {
    (0..PATHS.len(), 1..50u64, 0..1000u64, any::<bool>()).prop_map(|(path, seq, size, deleted)| Signal { path, seq, size, deleted })
}

// the catalog after some signals: per path the newest version wins, as
// storage's merge does, whatever order they came in
fn merged(signals: &[Signal]) -> BTreeMap<usize, Signal> {
    let mut m: BTreeMap<usize, Signal> = BTreeMap::new();
    for s in signals {
        let newer = m.get(&s.path).is_none_or(|o| (s.seq, s.deleted, s.size) > (o.seq, o.deleted, o.size));
        if newer {
            m.insert(s.path, s.clone());
        }
    }
    m
}

fn photo(n: u8, name: &str) -> Item {
    let id = [n; 32];
    Item {
        id,
        fp: id,
        content: hex::encode(id),
        taken: n as i64,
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
        hidden: n % 3 == 0,
        trashed: None,
        edits: None,
        from: None,
        changed: 0,
        dated: false,
    }
}

fn tree_of(signals: &[Signal], sys: System) -> Tree {
    let state = merged(signals);
    let mut lib = Library::default();
    for s in state.values().filter(|s| s.seq % 4 == 0 && !s.deleted) {
        lib.take(photo(s.path as u8, if s.size % 2 == 0 { "IMG.JPG" } else { "img.jpg" }));
    }
    let files = state
        .into_values()
        .filter(|s| !s.deleted)
        .map(|s| File { path: PATHS[s.path].as_bytes().to_vec(), version: Some(VersionId { device: 1, seq: s.seq }), size: s.size, time: s.seq, conflict: false })
        .collect();
    build(&Sources { files, photos: Some(&lib), ..Default::default() }, sys)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn diff_applied_gives_the_second(a in prop::collection::vec(signal(), 0..20), b in prop::collection::vec(signal(), 0..20)) {
        for sys in ALL {
            let (old, new) = (tree_of(&a, sys), tree_of(&b, sys));
            let changes = diff(&old, &new);
            prop_assert!(apply(&old, &changes) == new);
            // in batches, each applied in turn, the same; and every folder
            // exists before anything is made in it
            let mut held = old.clone();
            for batch in batches(&changes, 3) {
                for c in batch {
                    if let Change::Create(n) | Change::Update(n) = c {
                        if let Some(parent) = &n.parent {
                            prop_assert!(held.get(parent).is_some(), "{:?} before its folder", n.id);
                        }
                    }
                    held = apply(&held, std::slice::from_ref(c));
                }
            }
            prop_assert!(held == new);
            prop_assert!(diff(&new, &new).is_empty());
        }
    }

    #[test]
    fn any_order_of_signals_ends_at_the_same_tree(signals in prop::collection::vec(signal(), 1..16), seed in any::<u64>()) {
        let mut shuffled = signals.clone();
        // a permutation from the seed
        let mut x = seed | 1;
        for i in (1..shuffled.len()).rev() {
            x ^= x << 13; x ^= x >> 7; x ^= x << 17;
            shuffled.swap(i, (x % (i as u64 + 1)) as usize);
        }
        for sys in ALL {
            let end = tree_of(&signals, sys);
            for order in [&signals, &shuffled] {
                // the system told only differences, signal by signal
                let mut told = tree_of(&[], sys);
                for i in 1..=order.len() {
                    let next = tree_of(&order[..i], sys);
                    told = apply(&told, &diff(&told, &next));
                }
                prop_assert!(told == end);
            }
        }
    }
}

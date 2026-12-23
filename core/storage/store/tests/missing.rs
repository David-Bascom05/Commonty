//! Pieces that are recorded as stored and are on no box (src/missing.rs): what
//! app 0.13 left behind when a sync ran beside an upload
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{Client, Look, ShortBundle, LOOKS_APART};
use commonty_storage::keys::Keys;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::Arc;
use tempfile::TempDir;

fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    (0..len).map(|_| { s ^= s << 13; s ^= s >> 7; s ^= s << 17; s as u8 }).collect()
}

struct World {
    dir: TempDir,
    root: Keys,
    boxes: Vec<Arc<MemStore>>,
    c: Client,
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{i}"), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, key) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { dir, root: Keys::from_recovery(&key).unwrap(), boxes, c }
}

impl World {
    // saved and stored, a bundle of its own; which one
    fn save(&mut self, name: &str, bytes: &[u8]) -> [u8; 32] {
        let before: Vec<_> = self.c.cat.bundles.keys().copied().collect();
        self.c.put(name, bytes).unwrap();
        self.c.sync().unwrap();
        *self.c.cat.bundles.keys().find(|b| !before.contains(b)).unwrap()
    }

    // the piece gone from every box, and with `record` the bundle's record too
    // where nothing of it is left, as the boxes' repair does
    fn lose(&self, bundle: &[u8; 32], pieces: &[u32], record: bool) {
        let id = commonty_storage::stripe::hex(bundle);
        for b in &self.boxes {
            for n in b.list("pieces/").unwrap() {
                if n.contains(&id) && pieces.iter().any(|i| n.ends_with(&format!(".{i}"))) {
                    b.delete(&n).unwrap();
                }
            }
            if record && !b.list("pieces/").unwrap().iter().any(|n| n.contains(&id)) {
                for n in b.list("stripes/").unwrap().iter().filter(|n| n.contains(&id)) {
                    b.delete(n).unwrap();
                }
            }
        }
    }

    fn look(&self) -> Look {
        let mut l = self.c.look_for_pieces().unwrap();
        while l.step().unwrap() {}
        l
    }

    fn short(&self) -> Vec<ShortBundle> {
        self.c.short_of(&self.look())
    }

    fn elsewhere(&self, name: &str) -> Result<Vec<u8>, String> {
        let t = TempDir::new().unwrap();
        let mut r = Client::create(&t.path().join("dev"), "reader", Keys::from_master(*self.root.master())).unwrap();
        r.clock = Some(1_000_000);
        attach(&mut r, &self.boxes);
        r.sync().unwrap();
        r.get(name).map_err(|e| e.to_string())
    }
}

#[test]
fn what_is_whole_is_not_found_and_costs_a_request_a_box() {
    let mut w = world();
    for i in 0..5 {
        w.save(&format!("f{i}"), &data(20_000, i));
    }
    let l = w.look();
    assert_eq!((w.c.short_of(&l), l.requests), (vec![], 3));
}

// The save the laptop still reads from its cache, and no other device: every
// piece gone, the boxes' records with them. The same for one or two pieces
#[test]
fn what_the_cache_still_has_goes_up_again_whole() {
    for (pieces, record) in [(vec![0, 1, 2], true), (vec![0, 1, 2], false), (vec![0, 2], true), (vec![1], true)] {
        let mut w = world();
        let bytes = data(300_000, 7);
        w.save("other", &data(50_000, 1));
        let b = w.save("notes", &bytes);
        w.lose(&b, &pieces, record);
        assert_eq!(w.elsewhere("notes").is_ok(), pieces.len() < 2, "{pieces:?}");
        let short = w.short();
        assert_eq!(short, vec![ShortBundle { bundle: b, missing: pieces.clone(), rebuildable: pieces.len() < 2, cached: true }]);
        w.c.resend(&short[0]).unwrap().send().unwrap();
        w.c.note_look(&short, true).unwrap();
        assert_eq!(w.short(), vec![], "{pieces:?}");
        assert_eq!(w.elsewhere("notes").as_ref(), Ok(&bytes), "{pieces:?}");
        let id = commonty_storage::stripe::hex(&b);
        assert!(w.boxes.iter().all(|b| b.list("stripes/").unwrap().iter().any(|n| n.contains(&id))), "the record goes with the pieces");
        w.c.clock = Some(1_000_000 + 2 * LOOKS_APART);
        assert!(w.c.files_not_on_boxes().is_empty());
        assert!(!w.c.look_due(false), "nothing was beyond help");
        w.c.note_look(&short, false).unwrap();
        w.c.clock = Some(1_000_000 + 2 * LOOKS_APART + 3600);
        assert!(w.c.look_due(false), "what could not go up is tried again");
    }
}

// Not in the cache: one piece is made again from the two left
#[test]
fn one_missing_piece_is_made_again_from_the_others() {
    let mut w = world();
    let b = w.save("notes", &data(300_000, 8));
    assert_eq!(w.c.reclaim_cache(), 1);
    w.lose(&b, &[2], true);
    let short = w.short();
    assert_eq!((short.len(), short[0].cached, short[0].rebuildable), (1, false, true));
    w.c.resend(&short[0]).unwrap().send().unwrap();
    assert_eq!(w.short(), vec![]);
}

// A file is named only after two looks a day apart, an older version and a
// deleted file count as short but are no names to read, and the line goes
// away when the file is whole again
#[test]
fn threat_a_file_is_named_only_after_two_looks_a_day_apart() {
    let mut w = world();
    let old = w.save("album/a.jpg", &data(300_000, 9));
    let b = w.save("album/a.jpg", &data(300_000, 10));
    let gone = w.save("gone", &data(300_000, 11));
    w.c.delete("gone").unwrap();
    w.c.sync().unwrap();
    w.save("fine", &data(300_000, 12));
    let whole: Vec<Vec<(String, Vec<u8>)>> =
        w.boxes.iter().map(|b| b.list("pieces/").unwrap().into_iter().map(|n| (n.clone(), b.get(&n).unwrap())).collect()).collect();
    assert_eq!(w.c.reclaim_cache(), 4);
    for x in [&old, &b, &gone] {
        w.lose(x, &[0, 1], true);
    }
    assert!(w.c.look_due(false), "none was done yet");
    let short = w.short();
    assert_eq!(short.len(), 3, "older versions and deleted files too");
    assert!(short.iter().all(|s| w.c.resend(s).is_none()));
    w.c.note_look(&short, true).unwrap();
    assert!(w.c.files_not_on_boxes().is_empty(), "named after one look");
    // the same day again: still one day's word
    w.c.clock = Some(1_000_000 + LOOKS_APART - 1);
    assert!(!w.c.look_due(false));
    w.c.note_look(&w.short(), true).unwrap();
    assert!(w.c.files_not_on_boxes().is_empty());
    w.c.clock = Some(1_000_000 + 2 * LOOKS_APART);
    assert!(w.c.look_due(false));
    w.c.note_look(&w.short(), true).unwrap();
    assert_eq!(w.c.files_not_on_boxes(), ["album/a.jpg"]);
    // kept over a restart
    drop(std::mem::replace(&mut w.c, Client::init(&w.dir.path().join("spare"), "x").unwrap().0));
    w.c = Client::open(&w.dir.path().join("dev")).unwrap();
    w.c.clock = Some(1_000_000 + 3 * LOOKS_APART);
    attach(&mut w.c, &w.boxes);
    assert_eq!(w.c.files_not_on_boxes(), ["album/a.jpg"]);
    // another device sent them again
    for (b, all) in w.boxes.iter().zip(&whole) {
        for (n, bytes) in all {
            b.put(n, bytes).unwrap();
        }
    }
    w.c.note_look(&w.short(), true).unwrap();
    assert!(w.c.files_not_on_boxes().is_empty(), "whole again, and still named");
    assert!(!w.c.look_due(false));
}

// A box that does not answer, or answers half way and then no more: nothing
// is said to be missing. Nor of a bundle stored after the look began
#[test]
fn threat_a_box_away_makes_nothing_missing() {
    let mut w = world();
    w.save("a", &data(300_000, 13));
    let mut l = w.c.look_for_pieces().unwrap();
    assert!(l.step().unwrap());
    w.boxes[1].offline.store(true, SeqCst);
    assert!(l.step().is_err());
    assert!(!l.done());
    assert_eq!(w.c.short_of(&l), vec![]);
    w.boxes[1].offline.store(false, SeqCst);
    let mut l = w.c.look_for_pieces().unwrap();
    assert!(l.step().unwrap());
    w.save("b", &data(300_000, 14));
    while l.step().unwrap() {}
    assert_eq!(w.c.short_of(&l), vec![], "stored after its box was asked");
}

// More pieces than a page: folder by folder, each name once
#[test]
fn a_large_library_is_asked_folder_by_folder() {
    let mut w = world();
    let b = w.save("a", &data(300_000, 15));
    for (i, s) in w.boxes.iter().enumerate() {
        for n in 0..3_000u32 {
            let id = blake3::hash(&(n, i as u32).0.to_le_bytes()).to_hex().to_string();
            s.put(&format!("pieces/{}/{id}.2-1.{i}", &id[..2]), b"x").unwrap();
        }
    }
    let l = w.look();
    assert_eq!(w.c.short_of(&l), vec![]);
    assert_eq!(l.requests, 3 * 257);
    w.lose(&b, &[1], false);
    assert_eq!(w.short().iter().map(|s| s.missing.clone()).collect::<Vec<_>>(), [vec![1]]);
}

#[test]
fn a_damaged_copy_here_is_not_sent() {
    let mut w = world();
    let id = w.save("a", &data(20_000, 1));
    w.lose(&id, &[0, 1], true);
    let short = w.short();
    assert!(short[0].cached && !short[0].rebuildable);
    let path = w.dir.path().join("dev/cache").join(commonty_storage::stripe::hex(&id));
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[100] ^= 1;
    std::fs::write(&path, bytes).unwrap();
    assert!(matches!(w.c.resend(&short[0]).unwrap().send(), Err(commonty_storage::Error::Tampered(_))));
    assert_eq!(w.short(), short, "nothing went up");
}

#[test]
fn a_bundle_the_boxes_do_not_show_whole_is_looked_for_after_a_day() {
    let mut w = world();
    w.save("a", &data(20_000, 1));
    w.c.note_look(&[], true).unwrap();
    assert!(!w.c.look_due(true));
    w.c.clock = Some(1_000_000 + LOOKS_APART);
    assert!(w.c.look_due(true) && !w.c.look_due(false));
}

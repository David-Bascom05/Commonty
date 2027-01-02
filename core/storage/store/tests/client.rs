use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::Client;
use commonty_storage::keys::Keys;
use commonty_storage::stripe::piece_name;
use commonty_storage_core::history::Policy;
use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Seek, SeekFrom};
use std::sync::atomic::Ordering;
use std::sync::Arc;
use tempfile::TempDir;

// the recovery keys of the owners these tests made, by owner key
static ROOTS: std::sync::Mutex<Vec<([u8; 32], commonty_storage::keys::Keys)>> =
    std::sync::Mutex::new(Vec::new());

fn init_client(dir: &std::path::Path, name: &str) -> (Client, String) {
    let (c, rk) = Client::init(dir, name).unwrap();
    let keys = commonty_storage::keys::Keys::from_recovery(&rk).unwrap();
    ROOTS.lock().unwrap().push((c.owner(), keys));
    (c, rk)
}

// the owner's recovery key, as its first device was given it
fn root(c: &Client) -> commonty_storage::keys::Keys {
    let roots = ROOTS.lock().unwrap();
    roots
        .iter()
        .find(|(o, _)| *o == c.owner())
        .unwrap()
        .1
        .clone()
}

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
}

// deterministic bytes that do not compress or repeat
fn data(len: usize, seed: u64) -> Vec<u8> {
    let mut s = seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
    let mut out = Vec::with_capacity(len + 8);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(&s.to_le_bytes());
    }
    out.truncate(len);
    out
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(
            100 + i as u64,
            &format!("region{}", i % 3),
            &format!("home{i}"),
            &format!("box{i}"),
            b.clone(),
        );
    }
}

fn world(n: usize) -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = init_client(&dir.path().join("dev"), "laptop");
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World {
        _dir: dir,
        c,
        boxes,
    }
}

fn other_device(w: &World, name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let mut c = Client::create(
        &dir.path().join("dev"),
        name,
        Keys::from_master(*root(&w.c).master()),
    )
    .unwrap();
    c.clock = w.c.clock;
    attach(&mut c, &w.boxes);
    (dir, c)
}

// a device with no cache: every read goes to the boxes
fn fresh_reader(w: &mut World) -> (TempDir, Client) {
    w.c.sync().unwrap();
    let (d, mut c) = other_device(w, "reader");
    c.sync().unwrap();
    (d, c)
}

#[test]
fn put_get_list_delete_history_restore() {
    let mut w = world(3);
    let small = b"hello".to_vec();
    let big = data(9_000_000, 1);
    w.c.put("docs/a.txt", &small).unwrap();
    w.c.put("/movies//b.bin", &big).unwrap();
    w.c.put("empty", b"").unwrap();
    assert_eq!(w.c.get("docs/a.txt").unwrap(), small);
    assert_eq!(w.c.get("movies/b.bin").unwrap(), big);
    assert_eq!(w.c.get("empty").unwrap(), b"");
    let names: Vec<String> = w.c.list().into_iter().map(|l| l.name).collect();
    assert_eq!(names, vec!["docs/a.txt", "empty", "movies/b.bin"]);
    w.c.flush().unwrap();
    // from the boxes alone, on a device that never saw the files
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("movies/b.bin").unwrap(), big);
    assert_eq!(r.get("docs/a.txt").unwrap(), small);

    w.c.clock = Some(1_000_100);
    w.c.put("docs/a.txt", b"second").unwrap();
    w.c.clock = Some(1_000_200);
    w.c.delete("docs/a.txt").unwrap();
    assert!(w.c.get("docs/a.txt").is_err());
    let h = w.c.history("docs/a.txt").unwrap();
    assert_eq!(h.len(), 3);
    assert!(h[0].deleted);
    // an old version read as it was, the newest left as it is
    let mut was = Vec::new();
    std::io::Read::read_to_end(&mut w.c.reader_of("docs/a.txt", h[1].version).unwrap(), &mut was).unwrap();
    assert_eq!(was, b"second");
    assert!(w.c.reader_of("docs/a.txt", h[0].version).is_err(), "a deletion has nothing to read");
    assert!(w.c.reader_of("movies/b.bin", h[1].version).is_err(), "another path's version");
    w.c.restore("docs/a.txt", h[2].version).unwrap();
    assert_eq!(w.c.get("docs/a.txt").unwrap(), small);
}

#[test]
fn identical_chunks_are_stored_once() {
    let mut w = world(3);
    let big = data(6_000_000, 2);
    w.c.put("a", &big).unwrap();
    let chunks = w.c.cat.chunks.len();
    let bytes: u64 = w.c.cat.bundles.values().map(|b| b.len).sum();
    w.c.put("copy of a", &big).unwrap();
    let mut edited = big.clone();
    edited[3_000_000] ^= 1;
    w.c.put("a", &edited).unwrap();
    // one edited byte costs about one chunk, not the file
    let added: u64 = w.c.cat.bundles.values().map(|b| b.len).sum::<u64>() - bytes;
    assert!(w.c.cat.chunks.len() <= chunks + 2);
    assert!(added < 4_300_000, "{added}");
    assert_eq!(w.c.get("a").unwrap(), edited);
    assert_eq!(w.c.get("copy of a").unwrap(), big);
}

#[test]
fn a_changed_piece_is_found_before_use() {
    let mut w = world(3);
    let big = data(3_000_000, 3);
    w.c.put("f", &big).unwrap();
    w.c.flush().unwrap();
    // change a byte deep in every piece on box 0
    let names = w.boxes[0].list("pieces/").unwrap();
    assert!(!names.is_empty());
    for n in &names {
        assert!(w.boxes[0].tamper(n, 200_000));
    }
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("f").unwrap(), big);
    // the box's own check finds it, throws it away, and the piece is rebuilt
    let rep = w.c.repair(false).unwrap();
    assert_eq!(rep.bad_pieces, names.len());
    assert_eq!(rep.rebuilt, names.len());
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("f").unwrap(), big);
}

#[test]
fn losing_m_boxes_loses_nothing_and_repair_restores_the_spare() {
    let mut w = world(5);
    w.c.set_ratio("/", 3, 2).unwrap();
    let files: Vec<Vec<u8>> = (0..6)
        .map(|i| data(500_000 + i * 300_000, 10 + i as u64))
        .collect();
    for (i, f) in files.iter().enumerate() {
        w.c.put(&format!("f{i}"), f).unwrap();
    }
    w.c.flush().unwrap();
    // five boxes, five pieces: two lost for good
    w.boxes[1].wipe();
    w.boxes[3].offline.store(true, Ordering::SeqCst);
    let (_d, r) = fresh_reader(&mut w);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(&r.get(&format!("f{i}")).unwrap(), f);
    }
    // a wiped box answers without its pieces: rebuilt at once
    let rep = w.c.repair(false).unwrap();
    assert!(rep.rebuilt > 0);
    assert_eq!(rep.stuck, 0);
    // the silent box waits; after ten minutes with no spare it would go, with
    // one spare left (3+2 lost one) it waits about a day
    w.boxes[3].offline.store(false, Ordering::SeqCst);
    w.boxes[1].wipe();
    w.boxes[4].wipe();
    let rep = w.c.repair(false).unwrap();
    assert_eq!(rep.stuck, 0);
    let (_d, r) = fresh_reader(&mut w);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(&r.get(&format!("f{i}")).unwrap(), f);
    }
}

#[test]
fn a_silent_box_is_repaired_by_the_rules_and_its_copies_dropped_when_back() {
    let mut w = world(4);
    let f = data(2_000_000, 20);
    w.c.put("f", &f).unwrap();
    w.c.flush().unwrap();
    w.c.repair(false).unwrap();
    // which box holds a piece? silence one of them
    let st =
        w.c.cat
            .bundles
            .values()
            .next()
            .unwrap()
            .stripe
            .clone()
            .unwrap();
    let silent = st.holders[0].place;
    let silent_box = w.boxes[(silent - 100) as usize].clone();
    silent_box.offline.store(true, Ordering::SeqCst);
    // 2+1 with one silent: no spare left, so ten minutes
    w.c.clock = Some(1_000_000 + 599);
    assert_eq!(w.c.repair(false).unwrap().rebuilt, 0);
    w.c.clock = Some(1_000_000 + 601);
    let rep = w.c.repair(false).unwrap();
    assert_eq!(rep.rebuilt, 1, "{rep:?}");
    silent_box.offline.store(false, Ordering::SeqCst);
    let rep = w.c.repair(false).unwrap();
    assert_eq!(rep.removed, 1);
    assert!(silent_box.list("pieces/").unwrap().is_empty());
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("f").unwrap(), f);
}

#[test]
fn the_recovery_key_alone_recovers_everything() {
    let dir = TempDir::new().unwrap();
    let (mut c, key) = init_client(&dir.path().join("dev"), "laptop");
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    let files: Vec<Vec<u8>> = (0..5)
        .map(|i| data(100_000 * (i + 1), 30 + i as u64))
        .collect();
    for (i, f) in files.iter().enumerate() {
        c.put(&format!("dir/f{i}"), f).unwrap();
    }
    c.sync().unwrap();
    drop(c);
    // the laptop is gone; a new device has the key on paper and the boxes
    let mut r = Client::recover(&dir.path().join("new"), "phone", &key).unwrap();
    attach(&mut r, &boxes);
    r.sync().unwrap();
    for (i, f) in files.iter().enumerate() {
        assert_eq!(&r.get(&format!("dir/f{i}")).unwrap(), f);
    }
    // any other key gets nothing
    let (mut stranger, _) = init_client(&dir.path().join("stranger"), "x");
    attach(&mut stranger, &boxes);
    stranger.sync().unwrap();
    assert!(stranger.list().is_empty());
}

#[test]
fn offline_devices_keep_both_edits_and_agree() {
    let mut w = world(3);
    // Imported devices conservatively enforce protection; this fixture models
    // three independent retention authorities rather than unprotected blobs.
    w.boxes=(0..3).map(|_|Arc::new(MemStore::retaining(1<<40))).collect();
    attach(&mut w.c,&w.boxes);
    w.c.put("notes.txt", b"v1").unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.get("notes.txt").unwrap(), b"v1");
    // both edit while apart
    w.c.clock = Some(1_000_010);
    w.c.put("notes.txt", b"laptop edit").unwrap();
    phone.clock = Some(1_000_020);
    phone.put("notes.txt", b"phone edit").unwrap();
    phone.sync().unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    let a = w.c.list();
    let b = phone.list();
    assert_eq!(a, b);
    let names: Vec<&str> = a.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(names, vec!["notes.txt", "notes (conflict from laptop).txt"]);
    assert_eq!(w.c.get("notes.txt").unwrap(), b"phone edit");
    assert_eq!(
        w.c.get("notes (conflict from laptop).txt").unwrap(),
        b"laptop edit"
    );
    assert_eq!(
        phone.get("notes (conflict from laptop).txt").unwrap(),
        b"laptop edit"
    );
}

// Two copies from one device had one name: both listed, only the first could
// be opened or deleted
#[test]
fn every_conflict_copy_has_a_name_of_its_own() {
    let mut w = world(3);
    let base = w.c.put("notes.txt", b"v1").unwrap();
    for (i, text) in [&b"one"[..], b"two", b"three"].into_iter().enumerate() {
        w.c.clock = Some(1_000_010 + i as u64);
        w.c.put_on("notes.txt", text, Some(base)).unwrap();
    }
    // a file that has such a name already keeps it
    w.c.put("notes (conflict from laptop).txt", b"a file").unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "laptop");
    phone.sync().unwrap();
    assert_eq!(w.c.list(), phone.list(), "every device gives the same names");
    let opened = |c: &Client| -> BTreeMap<String, Vec<u8>> { c.list().into_iter().map(|l| (l.name.clone(), c.get(&l.name).unwrap())).collect() };
    let files = opened(&w.c);
    let mut texts: Vec<&[u8]> = files.values().map(Vec::as_slice).collect();
    texts.sort();
    assert_eq!(texts, [&b"a file"[..], b"one", b"three", b"two"], "{:?}", files.keys());
    assert_eq!(files["notes.txt"], b"three");
    assert_eq!(files["notes (conflict from laptop).txt"], b"a file");
    // the one named goes, the others stay
    let two = files.iter().find(|(_, b)| *b == b"two").unwrap().0;
    w.c.delete(two).unwrap();
    assert_eq!(opened(&w.c).into_values().collect::<BTreeSet<_>>(), [&b"a file"[..], b"one", b"three"].map(<[u8]>::to_vec).into());
}

#[test]
fn changing_the_ratio_moves_pieces_and_keeps_the_file() {
    let mut w = world(6);
    let f = data(1_500_000, 40);
    w.c.put("photos/x.jpg", &f).unwrap();
    w.c.put("other", b"stays 2+1").unwrap();
    w.c.flush().unwrap();
    let before: usize = w
        .boxes
        .iter()
        .map(|b| b.list("pieces/").unwrap().len())
        .sum();
    assert_eq!(before, 3);
    w.c.set_ratio("photos", 4, 2).unwrap();
    let r = w.c.flush().unwrap();
    assert_eq!(r.migrated, 1);
    let names: Vec<String> = w
        .boxes
        .iter()
        .flat_map(|b| b.list("pieces/").unwrap())
        .collect();
    assert_eq!(names.len(), 6, "{names:?}");
    assert!(names.iter().all(|n| n.contains(".4-2.")));
    let (_d, rd) = fresh_reader(&mut w);
    assert_eq!(rd.get("photos/x.jpg").unwrap(), f);
    assert_eq!(rd.get("other").unwrap(), b"stays 2+1");
    // nothing more to do the second time
    assert_eq!(w.c.flush().unwrap().migrated, 0);
}

#[test]
fn cleanup_frees_what_nothing_uses_and_nothing_else() {
    let mut w = world(3);
    let keep = data(700_000, 50);
    let gone = data(900_000, 51);
    w.c.put("keep", &keep).unwrap();
    w.c.flush().unwrap();
    w.c.put("gone", &gone).unwrap();
    w.c.flush().unwrap();
    let pieces = |w: &World| {
        w.boxes
            .iter()
            .map(|b| b.list("pieces/").unwrap().len())
            .sum::<usize>()
    };
    assert_eq!(pieces(&w), 6);
    w.c.delete("gone").unwrap();
    // deleted files keep their history: nothing to free yet
    assert_eq!(w.c.gc().unwrap().deleted, 0);
    let n = w.c.purge("gone", "gone").unwrap();
    assert_eq!(n, 2);
    let g = w.c.gc().unwrap();
    assert_eq!((g.condemned, g.deleted), (1, 1));
    assert_eq!(pieces(&w), 3);
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("keep").unwrap(), keep);
    assert!(w.c.purge("keep", "kep").is_err());
}

#[test]
fn cleanup_waits_for_a_device_that_reused_a_chunk_offline() {
    let mut w = world(3);
    let shared = data(600_000, 60);
    w.c.put("a", &shared).unwrap();
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    // the phone, offline, saves the same bytes again: dedup points at the bundle
    phone.put("phone copy", &shared).unwrap();
    // the laptop purges its only use and cleans up
    w.c.purge("a", "a").unwrap();
    let g = w.c.gc().unwrap();
    assert_eq!((g.condemned, g.deleted, g.waiting_for_devices), (1, 0, 1));
    assert_eq!(w.c.gc().unwrap().deleted, 0);
    // the phone comes back: its catalog shows the bundle is used again
    phone.sync().unwrap();
    w.c.sync().unwrap();
    assert_eq!(w.c.gc().unwrap().deleted, 0);
    let (_d2, r) = fresh_reader(&mut w);
    assert_eq!(r.get("phone copy").unwrap(), shared);
}

#[test]
fn random_access_reads_only_what_it_needs() {
    let mut w = world(3);
    let movie = data(64_000_000, 70);
    w.c.put("movie.mkv", &movie).unwrap();
    w.c.flush().unwrap();
    let (_d, r) = fresh_reader(&mut w);
    for b in &w.boxes {
        b.read_bytes.store(0, Ordering::SeqCst);
    }
    let start = std::time::Instant::now();
    let mut f = r.reader("movie.mkv").unwrap();
    f.seek(SeekFrom::Start(40_000_000)).unwrap();
    let mut buf = vec![0u8; 100_000];
    f.read_exact(&mut buf).unwrap();
    let first_byte = start.elapsed();
    assert_eq!(&buf[..], &movie[40_000_000..40_100_000]);
    let fetched: u64 = w
        .boxes
        .iter()
        .map(|b| b.read_bytes.load(Ordering::SeqCst))
        .sum();
    // one chunk (at most 4 MB) and its block hashes, not the 64 MB file
    assert!(fetched < 5_000_000, "fetched {fetched}");
    assert!(first_byte.as_millis() < 1000, "{first_byte:?}");
    let mut rest = Vec::new();
    f.seek(SeekFrom::Start(63_000_000)).unwrap();
    f.read_to_end(&mut rest).unwrap();
    assert_eq!(&rest[..], &movie[63_000_000..]);
}

// a box is far: data pieces it holds are decoded from nearer pieces
struct FarBox(u64);

impl commonty_storage::client::Ranker for FarBox {
    fn distance(&self, place: u64) -> u64 {
        if place == self.0 {
            1000
        } else {
            1
        }
    }
}

// Range reads come from the nearest pieces: a far data piece is rebuilt from
// the same range of nearer pieces, and the far box is not asked at all.
#[test]
fn range_reads_take_the_nearest_pieces() {
    let mut w = world(3);
    let movie = data(24_000_000, 71);
    w.c.put("movie.mkv", &movie).unwrap();
    w.c.flush().unwrap();
    let (_d, mut r) = fresh_reader(&mut w);
    // the box holding data piece 0 of the first bundle is far
    let st = r
        .cat
        .bundles
        .values()
        .find_map(|b| b.stripe.clone())
        .unwrap();
    let far = st.holders.iter().find(|h| h.piece == 0).unwrap().place;
    r.ranker = Arc::new(FarBox(far));
    let far_box = &w.boxes[(far - 100) as usize];
    for b in &w.boxes {
        b.reads.store(0, Ordering::SeqCst);
    }
    let mut f = r.reader("movie.mkv").unwrap();
    for at in [0u64, 5_000_123, 11_999_000, 23_000_000] {
        f.seek(SeekFrom::Start(at)).unwrap();
        let mut buf = vec![0u8; 300_001];
        let n = f.read(&mut buf).unwrap();
        assert!(n > 0);
        assert_eq!(&buf[..n], &movie[at as usize..at as usize + n]);
    }
    assert_eq!(
        far_box.reads.load(Ordering::SeqCst),
        0,
        "the far box was read"
    );
    // all near: the data pieces alone, as before
    r.ranker = Arc::new(commonty_storage::client::Flat);
    let mut f = r.reader("movie.mkv").unwrap();
    let mut all = Vec::new();
    f.read_to_end(&mut all).unwrap();
    assert_eq!(all, movie);
}

#[test]
fn one_box_says_so_loudly() {
    let mut w = world(1);
    w.c.put("a", b"x").unwrap();
    let r = w.c.flush().unwrap();
    assert!(!r.warnings.is_empty());
    let s = w.c.status();
    assert!(
        s.warnings.iter().any(|w| w.starts_with("ONE BOX")),
        "{:?}",
        s.warnings
    );
    assert!(s.warnings.iter().any(|w| w.starts_with("HOME-LOSS PROTECTION UNMET:")));
    assert!(s.warnings.iter().any(|w| w.starts_with("BEST EFFORT:")));
    assert!(
        s.warnings
            .iter()
            .any(|w| w.starts_with("FEWER DISKS THAN PIECES: only 1 of 3 pieces stored")),
        "{:?}",
        s.warnings
    );
    // one disk: one whole sealed copy, the same space as 2+1 would take
    let st =
        w.c.cat
            .bundles
            .values()
            .next()
            .unwrap()
            .stripe
            .clone()
            .unwrap();
    assert_eq!((st.k, st.m), (1, 0));
    assert_eq!(s.ratios[0].target, (2, 1));
    assert_eq!(s.ratios[0].effective, vec![((1, 0), 1)]);
    let none = world(0);
    assert!(none
        .c
        .status()
        .warnings
        .iter()
        .any(|w| w.starts_with("NO BOXES")));
}

#[test]
fn home_loss_status_checks_holders_and_never_certifies_metadata_by_piece_count() {
    let mut w = world(3);
    w.c.put("kept", b"important").unwrap();
    w.c.flush().unwrap();
    let warnings = w.c.status().warnings;
    assert!(!warnings.iter().any(|s| s.starts_with("HOME-LOSS PROTECTION UNMET:")), "{warnings:?}");
    assert!(warnings.iter().any(|s| s.starts_with("BEST EFFORT:")), "{warnings:?}");

    // A catalog claiming three holders of one piece is not three pieces.
    w.c.cat.bundles.change(|_| true, |b| {
        if let Some(st) = &mut b.stripe {
            for h in &mut st.holders {
                h.piece = 0;
            }
        }
    });
    assert!(w.c.status().warnings.iter().any(|s| s.starts_with("HOME-LOSS PROTECTION UNMET:")));
    assert_eq!(w.c.status().worst.unwrap().home_failures, 0);
}

#[test]
fn home_loss_status_includes_stored_bundles_with_missing_stripes() {
    let mut w = world(3);
    w.c.put("kept", b"important").unwrap();
    w.c.flush().unwrap();
    assert!(w.c.status().worst.unwrap().home_failures > 0);
    let mut unknown = w.c.cat.bundles.values().next().unwrap().clone();
    unknown.id[0] ^= 1;
    unknown.stripe = None;
    w.c.cat.bundles.insert(unknown.id, unknown);
    let status = w.c.status();
    assert!(status.warnings.iter().any(|s| s.starts_with("HOME-LOSS PROTECTION UNMET:")));
    assert_eq!(status.worst.unwrap().home_failures, 0);
}

#[test]
fn home_loss_status_does_not_treat_three_boxes_or_unknown_homes_as_protection() {
    let mut w = world(3);
    w.c.put("kept", b"important").unwrap();
    w.c.flush().unwrap();
    for b in &mut w.c.cat.boxes {
        b.region = "same-region".into();
        b.home = "same-home".into();
    }
    assert!(w.c.status().warnings.iter().any(|s| s.starts_with("HOME-LOSS PROTECTION UNMET:")));
    for (i, b) in w.c.cat.boxes.iter_mut().enumerate() {
        b.region = format!("region{i}");
        b.home = "unknown".into();
    }
    assert!(w.c.status().warnings.iter().any(|s| s.starts_with("HOME-LOSS PROTECTION UNMET:")));
    assert_eq!(w.c.status().worst.unwrap().home_failures, 0);
}

#[test]
fn history_thins_by_the_rules() {
    let mut w = world(3);
    let day = 86_400;
    let t0 = 10_000 * day;
    // a large file saved three times a day for 60 days
    let base = data(9_000_000, 80);
    for i in 0..180u64 {
        w.c.clock = Some(t0 + i * day / 3);
        let mut v = base.clone();
        v[0] = i as u8;
        w.c.put("big.bin", &v).unwrap();
        w.c.put("small.txt", format!("{i}").as_bytes()).unwrap();
    }
    w.c.clock = Some(t0 + 60 * day);
    let gone = w.c.thin_history(true).unwrap();
    let big = w.c.history("big.bin").unwrap();
    // the last 30 days whole (90 saves), one a day before that (30)
    assert_eq!(big.len(), 90 + 30, "forgot {gone}");
    assert_eq!(w.c.history("small.txt").unwrap().len(), 180);
    assert!(w.c.get("big.bin").unwrap()[0] == 179);
}

// A folder that keeps its history for a day: a file deleted there keeps every
// version until the deletion has waited its whole time, whatever the clock of
// the device that deleted it said
#[test]
fn a_deleted_files_history_waits_as_long_as_its_deletion() {
    let mut w = world(3);
    let (day, t0) = (86_400, 10_000 * 86_400);
    w.c.set_keep("d", Policy::KeepFor { secs: day }).unwrap();
    for (name, clock) in [("d/there", t0), ("d/gone", t0), ("d/long", t0 - 900 * day)] {
        w.c.clock = Some(clock);
        w.c.put(name, b"one").unwrap();
        w.c.put(name, b"two").unwrap();
        if name != "d/there" { w.c.delete(name).unwrap(); }
    }
    let left = |w: &mut World, name: &str| w.c.history(name).map_or(0, |h| h.len());
    let mut went = None;
    for n in 2..60 {
        w.c.clock = Some(t0 + n * day);
        w.c.thin_history(n < 40 && n != 35).unwrap();
        if n == 2 { assert_eq!(left(&mut w, "d/there"), 1, "a file that is there is thinned as before"); }
        let now = (left(&mut w, "d/gone"), left(&mut w, "d/long"));
        if now != (3, 3) { went = Some((n, now)); break; }
    }
    // no sooner than core holds any deletion, and the two alike
    assert_eq!(went, Some((36, (1, 1))));
}

#[test]
fn a_deleted_files_history_stays_while_a_device_is_not_heard() {
    let mut w = world(3);
    let (day, t0) = (86_400, 10_000 * 86_400);
    w.c.set_keep("d", Policy::KeepFor { secs: day }).unwrap();
    w.c.clock = Some(t0);
    w.c.put("d/f", b"one").unwrap();
    w.c.delete("d/f").unwrap();
    for n in 1..100 {
        w.c.clock = Some(t0 + n * day);
        assert_eq!(w.c.thin_history(false).unwrap(), 0);
    }
    assert_eq!(w.c.thin_history(true).unwrap(), 1);
}

// the places holding data pieces of each stored bundle
fn data_places(c: &Client) -> Vec<Vec<u64>> {
    c.cat
        .bundles
        .values()
        .filter_map(|b| b.stripe.as_ref())
        .map(|st| {
            st.holders
                .iter()
                .filter(|h| h.piece < st.k as u64)
                .map(|h| h.place)
                .collect()
        })
        .collect()
}

// A large file keeps one data piece on a box in the owner's own home while
// that box is no fuller than the others on average; a small file ignores
// where the owner lives; a home box fuller than the rest takes none.
#[test]
fn large_files_keep_a_data_piece_at_home() {
    let mut w = world(6);
    // the home box is the largest, so it stays below the others' fill
    for (i, b) in w.boxes.iter().enumerate() {
        let cap = if i == 3 { 8 << 30 } else { 1 << 30 };
        b.capacity.store(cap, Ordering::SeqCst);
    }
    w.c.set_own_home(Some("box3")).unwrap();
    w.c.put("movie.mkv", &data(70 << 20, 7)).unwrap();
    w.c.flush().unwrap();
    let all = data_places(&w.c);
    assert!(all.len() >= 4);
    for d in &all {
        assert!(d.contains(&103), "no data piece at home: {d:?}");
    }
    let s = w.c.status();
    assert!(s.warnings.iter().any(|w|w.starts_with("BEST EFFORT:")));
    assert!(s.warnings.iter().all(|w|w.starts_with("BEST EFFORT:") || w.starts_with("RECOVERY VERIFICATION OVERDUE:")),"{:?}",s.warnings);

    let mut small = world(6);
    small.c.set_own_home(Some("box3")).unwrap();
    for i in 0..8 {
        small.c.put(&format!("note{i}"), &data(100_000, i)).unwrap();
    }
    small.c.flush().unwrap();
    // nothing moved for ownership: the same places as with no home named
    let mut plain = world(6);
    for i in 0..8 {
        plain.c.put(&format!("note{i}"), &data(100_000, i)).unwrap();
    }
    plain.c.flush().unwrap();
    let holders = |c: &Client| {
        let mut v: Vec<Vec<u64>> = c
            .cat
            .bundles
            .values()
            .filter_map(|b| b.stripe.as_ref())
            .map(|st| st.holders.iter().map(|h| h.place).collect())
            .collect();
        v.sort();
        v
    };
    assert_eq!(holders(&small.c), holders(&plain.c));

    // the home box is fuller than the others on average: no local piece
    let mut full = world(6);
    full.boxes[3].capacity.store(128 << 20, Ordering::SeqCst);
    full.boxes[3].put("filler", &vec![0u8; 100 << 20]).unwrap();
    full.c.set_own_home(Some("box3")).unwrap();
    full.c.put("movie.mkv", &data(70 << 20, 7)).unwrap();
    full.c.flush().unwrap();
    for d in data_places(&full.c) {
        assert!(!d.contains(&103), "a full home box took a piece: {d:?}");
    }
}

// A large file that rarely changes is kept whole: the default thins only
// large files saved at least once a week over the last 13 weeks.
#[test]
fn large_files_that_rarely_change_keep_every_version() {
    let mut w = world(3);
    let day = 86_400;
    let t0 = 10_000 * day;
    let base = data(9_000_000, 81);
    // once a fortnight for a year: 26 versions, under one a week
    for i in 0..26u64 {
        w.c.clock = Some(t0 + i * 14 * day);
        let mut v = base.clone();
        v[0] = i as u8;
        w.c.put("movie.mkv", &v).unwrap();
    }
    w.c.clock = Some(t0 + 26 * 14 * day);
    assert_eq!(w.c.thin_history(true).unwrap(), 0);
    assert_eq!(w.c.history("movie.mkv").unwrap().len(), 26);
}

#[test]
fn catalog_survives_reopening() {
    let mut w = world(3);
    w.c.put("a", b"1").unwrap();
    w.c.set_ratio("x", 3, 1).unwrap();
    w.c.flush().unwrap();
    let dir = w._dir.path().join("dev");
    let mut again = Client::open(&dir).unwrap();
    attach(&mut again, &w.boxes);
    assert_eq!(again.list(), w.c.list());
    assert_eq!(again.get("a").unwrap(), b"1");
    assert_eq!(again.cat.rules(), w.c.cat.rules());
    let _ = piece_name;
}

// Text compresses before it is sealed: the bundle is smaller than the file,
// and it reads back whole, from the device and from the boxes.
#[test]
fn compressible_files_are_stored_smaller() {
    let mut w = world(3);
    let text: Vec<u8> = (0..200_000)
        .flat_map(|i: u32| format!("line {} of a log file\n", i % 977).into_bytes())
        .collect();
    w.c.put("log.txt", &text).unwrap();
    let stored: u64 = w.c.cat.bundles.values().map(|b| b.len).sum();
    assert!(stored * 4 < text.len() as u64, "{stored} of {}", text.len());
    assert_eq!(w.c.get("log.txt").unwrap(), text);
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("log.txt").unwrap(), text);
    let mut f = r.reader("log.txt").unwrap();
    f.seek(SeekFrom::Start(1_000_000)).unwrap();
    let mut part = vec![0u8; 5000];
    f.read_exact(&mut part).unwrap();
    assert_eq!(part, text[1_000_000..1_005_000]);
}

// A chunk sealed by the format before codecs (no codec byte) and before
// chunk keys still reads, from the cache and from the boxes.
#[test]
fn chunks_sealed_before_codecs_still_read() {
    let mut w = world(3);
    let body = data(300_000, 9);
    w.c.put("old.bin", &body).unwrap();
    let id = w.c.manifest(w.c.resolve("old.bin").unwrap()).unwrap()[0].id;
    let mut loc = w.c.cat.chunks[&id];
    // from before chunk keys too: sealed under the generation's key
    loc.key = None;
    let old = commonty_storage::crypto::seal(&w.c.ring().current().1.data, &id, &body).unwrap();
    let cache = w
        ._dir
        .path()
        .join("dev/cache")
        .join(commonty_storage::stripe::hex(&loc.bundle));
    std::fs::write(&cache, &old).unwrap();
    loc.sealed = old.len() as u32;
    w.c.cat.chunks.insert(id, loc);
    let b = w.c.cat.bundles.get_mut(&loc.bundle).unwrap();
    b.len = old.len() as u64;
    b.chunks[0].len = old.len() as u64;
    w.c.save().unwrap();
    assert_eq!(w.c.get("old.bin").unwrap(), body);
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("old.bin").unwrap(), body);
}

// A file shared by reference as its reader reads it: from the boxes alone,
// with the chunk keys and hashes the owner handed over (no owner keys, no
// cache), with a box gone, and never with a chunk that is not the one named,
// a stripe the owner did not sign, or another owner's file.
#[test]
fn a_shared_file_reads_from_the_boxes_with_its_chunk_keys() {
    use commonty_storage::shared::{bundles, decode, encode, RefReader};
    let mut w = world(3);
    let body = data(9_000_000, 13);
    w.c.put("video.mp4", &body).unwrap();
    w.c.sync().unwrap();
    let shared = decode(&encode(&w.c.shared_file("video.mp4").unwrap())).unwrap();
    assert!(shared.chunks.len() > 1);
    assert!(!bundles(&shared.chunks).is_empty());
    let stores = || w.boxes.iter().enumerate().map(|(i, b)| (100 + i as u64, b.clone() as Arc<dyn PieceStore>)).collect();
    let reader = RefReader::new(w.c.owner(), stores());
    assert_eq!(reader.read(&shared).unwrap(), body);
    // one box down: rebuilt from the other two
    w.boxes[0].offline.store(true, Ordering::SeqCst);
    assert_eq!(reader.read(&shared).unwrap(), body);
    w.boxes[0].offline.store(false, Ordering::SeqCst);
    let mut wrong = shared.clone();
    wrong.chunks[0].hash = [0; 32];
    assert!(reader.read(&wrong).is_err(), "held to the named hash");
    let mut other = shared.clone();
    other.chunks[0].key = [7; 32];
    assert!(reader.read(&other).is_err());
    assert!(RefReader::new([9; 32], stores()).read(&shared).is_err(), "another owner's file");
    let mut unsigned = shared.clone();
    unsigned.chunks[0].stripe.signature = [0; 64];
    assert!(reader.read(&unsigned).is_err(), "a stripe the owner did not sign");
    let mut stranger = shared.clone();
    stranger.signers.root = Some([5; 32]);
    stranger.signers.devices.clear();
    assert!(reader.read(&stranger).is_err(), "signed by keys that are not the owner's");
    assert!(decode(b"commonty shared file v1 and then nothing").is_err());
}

// A shared video played by ranges: a range reads only the chunks covering
// it (the boxes are asked for little more than those chunks' sealed bytes),
// each held to its hash like a whole read, cut at the file's end.
#[test]
fn a_shared_file_range_reads_only_its_chunks() {
    use commonty_storage::shared::{length, RefReader};
    use std::sync::atomic::AtomicU64;
    struct Counting(Arc<dyn PieceStore>, Arc<AtomicU64>);
    impl PieceStore for Counting {
        fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
        fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
            let b = self.0.get(n)?;
            self.1.fetch_add(b.len() as u64, Ordering::SeqCst);
            Ok(b)
        }
        fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> {
            let b = self.0.get_range(n, o, l)?;
            self.1.fetch_add(b.len() as u64, Ordering::SeqCst);
            Ok(b)
        }
        fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
        fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
        fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
        fn free(&self) -> std::io::Result<u64> { self.0.free() }
        fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
            commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
        }
        fn space(&self) -> std::io::Result<(u64, u64)> {
            self.free().map(|f| (f, 0))
        }
        fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
            Ok(vec![])
        }
        fn takes_checkpoints(&self) -> std::io::Result<bool> {
            Ok(true)
        }
        commonty_storage::no_retention!();
    }
    let mut w = world(3);
    let body = data(9_000_000, 15);
    w.c.put("video.mp4", &body).unwrap();
    w.c.sync().unwrap();
    let shared = w.c.shared_file("video.mp4").unwrap();
    assert_eq!(length(&shared).unwrap(), body.len() as u64);
    let read = Arc::new(AtomicU64::new(0));
    let stores = w.boxes.iter().enumerate()
        .map(|(i, b)| (100 + i as u64, Arc::new(Counting(b.clone() as Arc<dyn PieceStore>, read.clone())) as Arc<dyn PieceStore>))
        .collect();
    let reader = RefReader::new(w.c.owner(), stores);
    let most_chunk = shared.chunks.iter().map(|c| c.len).max().unwrap();
    for (at, len) in [(0u64, 1u64 << 20), (5_000_000, 100_000), (8_999_000, 1 << 20), (0, 9_000_000)] {
        read.store(0, Ordering::SeqCst);
        let got = reader.range(&shared, at, len).unwrap();
        let end = (at + len).min(body.len() as u64) as usize;
        assert_eq!(got, body[at as usize..end], "range {at}+{len}");
        let covering: u64 = {
            let mut pos = 0;
            shared.chunks.iter().filter(|c| { let hit = pos + c.len > at && pos < end as u64; pos += c.len; hit }).map(|c| c.len).sum()
        };
        // the covering chunks, their seal and piece blocks, never the rest
        assert!(read.load(Ordering::SeqCst) <= covering + covering / 4 + (256 << 10), "range {at}+{len} read too much");
        if len < 1 << 21 {
            assert!(read.load(Ordering::SeqCst) < 2 * most_chunk + (1 << 20), "range {at}+{len} read too much");
        }
    }
    assert!(reader.range(&shared, 9_000_000, 10).unwrap().is_empty(), "past the end");
    let mut wrong = shared.clone();
    let last = wrong.chunks.len() - 1;
    wrong.chunks[last].hash = [0; 32];
    assert!(reader.range(&wrong, 8_999_990, 10).is_err(), "held to the named hash");
    assert!(reader.range(&wrong, 0, 10).is_ok(), "a chunk not asked for is not read");
    assert!(RefReader::new([9; 32], std::collections::HashMap::new()).range(&shared, 0, 10).is_err(), "another owner's file");
}

// A video a box converts for its owner (movies.md, Playing): the chunks'
// own keys and no hash, read by ranges; nothing read to make the list; a
// key or a stripe changed reads nothing.
#[test]
fn a_keyed_file_is_read_by_ranges_without_hashes() {
    use commonty_storage::shared::{decode, encode, length, RefReader};
    let mut w = world(3);
    let body = data(9_000_000, 16);
    w.c.put("video.mkv", &body).unwrap();
    w.c.sync().unwrap();
    let keyed = decode(&encode(&w.c.keyed_file("video.mkv").unwrap())).unwrap();
    assert!(keyed.chunks.iter().all(|c| c.hash == [0; 32]), "no hash named");
    assert_eq!(length(&keyed).unwrap(), body.len() as u64);
    let stores = w.boxes.iter().enumerate()
        .map(|(i, b)| (100 + i as u64, b.clone() as Arc<dyn PieceStore>)).collect();
    let reader = RefReader::new(w.c.owner(), stores);
    for (at, len) in [(0u64, 1u64 << 20), (4_000_000, 2_500_000), (8_999_000, 1 << 20)] {
        let end = (at + len).min(body.len() as u64) as usize;
        assert_eq!(reader.range_keyed(&keyed, at, len).unwrap(), body[at as usize..end], "range {at}+{len}");
    }
    // the hashed read still wants its hashes
    assert!(reader.range(&keyed, 0, 10).is_err());
    let mut wrong = keyed.clone();
    wrong.chunks[0].key[0] ^= 1;
    assert!(reader.range_keyed(&wrong, 0, 10).is_err(), "held to its key");
    let mut moved = keyed.clone();
    moved.chunks[0].stripe.len += 1;
    assert!(reader.range_keyed(&moved, 0, 10).is_err(), "held to the signed stripe");
    w.c.put("later.mkv", &data(1000, 17)).unwrap();
    assert!(w.c.keyed_file("later.mkv").is_err(), "not uploaded yet");
}

// Hostile shared files and stripes (another member wrote the entry, a box
// gave the holders): any field at any value, any byte changed or cut. Never
// a panic or a huge allocation, and nothing read but the true bytes.
#[test]
fn a_hostile_shared_file_reads_nothing_else() {
    use commonty_storage::shared::{check_stripe, decode, encode, RefReader, SharedFile};
    use proptest::prelude::*;
    use proptest::test_runner::{Config, TestRunner};
    let mut w = world(3);
    let body = data(600_000, 14);
    w.c.put("photo.jpg", &body).unwrap();
    w.c.sync().unwrap();
    let good = w.c.shared_file("photo.jpg").unwrap();
    let stores: std::collections::HashMap<u64, Arc<dyn PieceStore>> =
        w.boxes.iter().enumerate().map(|(i, b)| (100 + i as u64, b.clone() as Arc<dyn PieceStore>)).collect();
    let reader = RefReader::new(w.c.owner(), stores);
    let bytes = encode(&good);
    let read = |f: &SharedFile| {
        if let Ok(got) = reader.read(f) {
            assert_eq!(got, body, "only the true bytes");
        }
    };
    let mut runner = TestRunner::new(Config { cases: 96, ..Config::default() });
    runner
        .run(
            &(any::<u32>(), any::<u32>(), any::<u64>(), any::<u64>(), any::<u64>(), any::<u32>(), any::<u64>(), 0usize..12, 0u8..8),
            |(k, m, piece_len, len, offset, sealed, clen, prints, which)| {
                let mut f = good.clone();
                let c = &mut f.chunks[0];
                match which {
                    0 => c.stripe.k = k,
                    1 => c.stripe.m = m,
                    2 => c.stripe.piece_len = piece_len,
                    3 => c.stripe.len = len,
                    4 => c.offset = offset,
                    5 => c.sealed = sealed,
                    6 => c.len = clen,
                    _ => c.stripe.fingerprints.truncate(prints),
                }
                let _ = check_stripe(&c.stripe);
                read(&f);
                // and as bytes: decoding checks the same before anything is sized by it
                if let Ok(back) = decode(&encode(&f)) {
                    read(&back);
                }
                Ok(())
            },
        )
        .unwrap();
    // holders are the boxes' word, unsigned: any of them, anywhere
    runner
        .run(&proptest::collection::vec((0u64..6, 95u64..110, any::<u64>()), 0..12), |hs| {
            let mut f = good.clone();
            f.chunks[0].stripe.holders = hs.into_iter().map(|(piece, place, gen)| commonty_storage_core::durable::Holder { piece, place, gen }).collect();
            read(&f);
            Ok(())
        })
        .unwrap();
    // any byte changed, or the bytes cut short
    runner
        .run(&(0..bytes.len(), any::<u8>(), any::<bool>()), |(at, to, cut)| {
            let mut b = bytes.clone();
            if cut { b.truncate(at) } else { b[at] = to }
            if let Ok(f) = decode(&b) {
                read(&f);
            }
            Ok(())
        })
        .unwrap();
}

// A file shared by reference (an album pointing at the owner's copy): every
// chunk comes with a key of its own, never a generation's; a chunk from
// before chunk keys is moved under one first, and still reads the same.
#[test]
fn a_shared_file_hands_out_chunk_keys_only() {
    let mut w = world(3);
    let body = data(300_000, 12);
    w.c.put("photo.jpg", &body).unwrap();
    let id = w.c.manifest(w.c.resolve("photo.jpg").unwrap()).unwrap()[0].id;
    // as if stored before chunk keys
    let mut loc = w.c.cat.chunks[&id];
    let old = commonty_storage::crypto::seal_chunk(&w.c.ring().current().1.data, &id, &body).unwrap();
    let cache = w._dir.path().join("dev/cache").join(commonty_storage::stripe::hex(&loc.bundle));
    std::fs::write(&cache, &old).unwrap();
    loc.key = None;
    loc.sealed = old.len() as u32;
    w.c.cat.chunks.insert(id, loc);
    let b = w.c.cat.bundles.get_mut(&loc.bundle).unwrap();
    b.len = old.len() as u64;
    b.chunks[0].len = old.len() as u64;
    w.c.save().unwrap();
    w.c.sync().unwrap();
    let gen = w.c.ring().current().1.data;
    // as the app does it: its flushes only close bundles for upload. While
    // the boxes take nothing the file is where it was
    w.c.upload_elsewhere = true;
    for s in &w.boxes {
        s.fail_puts.store(true, Ordering::SeqCst);
    }
    assert!(w.c.shared_chunks("photo.jpg").is_err());
    for s in &w.boxes {
        s.fail_puts.store(false, Ordering::SeqCst);
    }
    w.c.sync().unwrap();
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("photo.jpg").unwrap(), body);
    // sent ahead of it with the client free between the steps
    let (before, mut sent) = (w.c.cat.chunks[&id], Default::default());
    let up = w.c.read_copy().own_keys("photo.jpg", &mut sent).unwrap().unwrap().prepare().unwrap();
    assert!(w.c.start_upload(&up).unwrap());
    w.c.put("meanwhile", b"saved").unwrap();
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("photo.jpg").unwrap(), body);
    up.send().unwrap();
    w.c.finish_upload(up).unwrap();
    assert!(w.c.own_keys("photo.jpg", &mut sent).unwrap().is_none());
    // a merge brought another device's place back: not sent again and again
    let moved = w.c.cat.chunks.insert(id, before).unwrap();
    assert!(w.c.own_keys("photo.jpg", &mut sent).is_err());
    assert_eq!(w.c.get("photo.jpg").unwrap(), body);
    w.c.cat.chunks.insert(id, moved);
    let shared = w.c.shared_chunks("photo.jpg").unwrap();
    for b in &w.boxes {
        b.offline.store(true, Ordering::SeqCst);
    }
    assert_eq!(w.c.get("photo.jpg").unwrap(), body, "from this device");
    for b in &w.boxes {
        b.offline.store(false, Ordering::SeqCst);
    }
    let (_d, r) = fresh_reader(&mut w);
    assert_eq!(r.get("photo.jpg").unwrap(), body);
    assert_eq!(shared.len(), 1);
    assert_ne!(shared[0].key, gen, "never a generation's key");
    let bundle = w.c.fetch_bundle(&shared[0].stripe).unwrap();
    let sealed = bundle[shared[0].offset as usize..(shared[0].offset + shared[0].sealed as u64) as usize].to_vec();
    let mut out = vec![0u8; shared[0].len as usize];
    // as the album's reader opens it: no naming key, held to the hash
    commonty_storage::crypto::open_chunk_hashed(&shared[0].key, &id, &shared[0].hash, &mut sealed.clone(), &mut out).unwrap();
    assert_eq!(out, body);
    assert!(commonty_storage::crypto::open_chunk_hashed(&shared[0].key, &id, &[0; 32], &mut sealed.clone(), &mut out).is_err());
    assert_eq!(w.c.get("photo.jpg").unwrap(), body);
}

// A flush with a budget stops between bundles and says there is more, at
// least one bundle each time; flushing again until it says no more uploads
// everything, readable from the boxes alone (the app's client goes back to
// the window between turns)
#[test]
fn a_budgeted_flush_goes_a_bundle_at_a_time() {
    let mut w = world(3);
    let files: Vec<Vec<u8>> = (0..3).map(|i| data(17_000_000, 40 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        w.c.put(&format!("big/{i}"), f).unwrap();
    }
    w.c.flush_budget = Some(std::time::Duration::ZERO);
    let mut turns = 0;
    loop {
        let r = w.c.flush().unwrap();
        turns += 1;
        assert!(r.uploaded + r.migrated <= 1, "one bundle a turn with no time to spare");
        if !r.more {
            break;
        }
        assert!(turns < 20, "a budgeted flush always goes forward");
    }
    assert!(turns >= 3, "more than one turn: {turns}");
    w.c.flush_budget = None;
    let (_d, r) = fresh_reader(&mut w);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(&r.get(&format!("big/{i}")).unwrap(), f);
    }
}


// A device that saved nothing new since its last recovery commit commits
// none on a flush (a catch-up sync). Only a commit that left it protected
// counts as done: a best-effort or failed one is tried again by such a flush
// within the hour (storage-speed-net: each try took a minute), and its
// warning is said every time meanwhile
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_flush_with_nothing_new_commits_no_recovery_and_never_claims_protection() {
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("dev"), "dev").unwrap();
    for b in ["b1", "b2"] {
        c.add_box(&t.path().join(b), "r", b, b).unwrap();
    }
    c.put("notes/a", b"one").unwrap();
    c.sync().unwrap();
    let mark = t.path().join("dev/recovery-flush-seq");
    let note = std::fs::read_to_string(&mark).unwrap();
    let seq: u64 = note.split_whitespace().next().unwrap().parse().unwrap();
    // "ok" only for a protected state; these two boxes in one region are not
    assert!(!c.protection_status().current_protected);
    assert!(note.contains(" best-effort ") || note.contains(" failed "), "{note}");
    let warned = |r: &commonty_storage::client::FlushReport, what: &str| r.warnings.iter().any(|w| w.contains(what));
    let now = c.now();
    // protected and nothing new: no commit, nothing to say
    std::fs::write(&mark, format!("{seq} ok")).unwrap();
    let r = c.flush().unwrap();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), format!("{seq} ok"));
    assert!(r.warnings.is_empty(), "{:?}", r.warnings);
    // best effort a minute ago: not tried again yet, and still said
    std::fs::write(&mark, format!("{seq} best-effort {}", now - 60)).unwrap();
    let r = c.flush().unwrap();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), format!("{seq} best-effort {}", now - 60));
    assert!(warned(&r, "BEST EFFORT"), "{:?}", r.warnings);
    // failed a minute ago: the same, pending
    std::fs::write(&mark, format!("{seq} failed {}", now - 60)).unwrap();
    let r = c.flush().unwrap();
    assert_eq!(std::fs::read_to_string(&mark).unwrap(), format!("{seq} failed {}", now - 60));
    assert!(warned(&r, "RECOVERY COMMIT PENDING"), "{:?}", r.warnings);
    // an hour ago: tried again
    std::fs::write(&mark, format!("{seq} failed {}", now - 3601)).unwrap();
    c.flush().unwrap();
    assert_ne!(std::fs::read_to_string(&mark).unwrap(), format!("{seq} failed {}", now - 3601));
    // a version of its own: committed at once
    std::fs::write(&mark, format!("{seq} ok")).unwrap();
    c.put("notes/b", b"two").unwrap();
    c.flush().unwrap();
    assert_ne!(std::fs::read_to_string(&mark).unwrap(), format!("{seq} ok"));
    // the note cannot be kept: said, and the commit's own result still is
    std::fs::remove_file(&mark).unwrap();
    std::fs::create_dir(&mark).unwrap();
    c.put("notes/c", b"three").unwrap();
    let r = c.flush().unwrap();
    assert!(warned(&r, "was not noted"), "{:?}", r.warnings);
    assert!(warned(&r, "BEST EFFORT") || warned(&r, "RECOVERY COMMIT PENDING"), "{:?}", r.warnings);
}

// A box's physical home is the owner's enrollment fact, pinned on one of
// their devices (`protect-home`), never a Worker's claim. Another device of
// the owner (a phone recovered from the key) takes those owner-signed pins
// from the boxes; without them every recovery commit it made failed
// ("needs a reachable pinned bootstrap authority"), so nothing it saved was
// ever protected.
#[test]
fn another_device_takes_the_owners_pinned_homes_and_commits_recovery() {
    use commonty_storage::boxes::MemStore;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    let stores: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect();
    let attach = |c: &mut Client| {
        for (i, s) in stores.iter().enumerate() {
            c.attach(100 + i as u64, "eu", &format!("home{i}"), &format!("box{i}"), s.clone());
        }
    };
    // a fleet: a Worker says where boxes are, which pins nothing
    attach(&mut laptop);
    laptop.set_worker_key([5; 32]).unwrap();
    for i in 0..3 {
        laptop.pin_recovery_home(&format!("box{i}"), "eu", &format!("home{i}")).unwrap();
    }
    laptop.put("notes/a", b"one").unwrap();
    laptop.sync().unwrap();
    laptop.commit_recovery().unwrap();

    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    phone.set_worker_key([5; 32]).unwrap();
    attach(&mut phone);
    phone.sync().unwrap();
    assert_eq!(phone.pinned_recovery_locations().unwrap(), laptop.pinned_recovery_locations().unwrap());
    phone.put("notes/b", b"two").unwrap();
    phone.sync().unwrap();
    phone.commit_recovery().unwrap();

    // pins a box made up, signed by no device of the account, are never
    // taken: a third device sees only the owner's
    let other = tempfile::TempDir::new().unwrap();
    let (mut stranger, _) = Client::init(&other.path().join("s"), "s").unwrap();
    stranger.attach(900, "eu", "elsewhere", "box9", Arc::new(MemStore::retaining(1 << 20)));
    stranger.pin_recovery_home("box9", "eu", "elsewhere").unwrap();
    let made_up = std::fs::read(other.path().join("s/recovery-homes")).unwrap();
    // numbered past the owner's, put on every box
    let mut v: serde_json::Value = serde_json::from_slice(&made_up).unwrap();
    v["seq"] = serde_json::json!(99);
    for s in &stores {
        s.put("recovery/homes", &serde_json::to_vec(&v).unwrap()).unwrap();
        s.put(&format!("o/{}/recovery/homes", hex::encode(laptop.owner())), &serde_json::to_vec(&v).unwrap()).unwrap();
    }
    let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
    tablet.set_worker_key([5; 32]).unwrap();
    attach(&mut tablet);
    tablet.sync().unwrap();
    assert!(tablet.pinned_recovery_locations().unwrap().is_empty());
}

mod pins {
    use commonty_storage::boxes::{MemStore, PieceStore};
    use commonty_storage::client::Client;
    use std::sync::Arc;

    fn stores() -> Vec<Arc<MemStore>> {
        (0..3).map(|_| Arc::new(MemStore::retaining(256 << 20))).collect()
    }
    fn attach(c: &mut Client, stores: &[Arc<MemStore>]) {
        for (i, s) in stores.iter().enumerate() {
            c.attach(100 + i as u64, "eu", &format!("home{i}"), &format!("box{i}"), s.clone());
        }
        c.set_worker_key([5; 32]).unwrap();
    }
    fn pin_all(c: &mut Client) {
        for i in 0..3 {
            c.pin_recovery_home(&format!("box{i}"), "eu", &format!("home{i}")).unwrap();
        }
    }

    // pins signed by `c`'s device key, numbered `seq`, as the device writes them
    fn signed(c: &Client, homes: &std::collections::BTreeMap<u64, (String, String)>, seq: u64) -> Vec<u8> {
        let key = c.device_key();
        let signer = hex::encode(key.public());
        let body = |sig: &str| format!(r#"{{"homes":{},"signer":"{signer}","signature":"{sig}","seq":{seq}}}"#, serde_json::to_string(homes).unwrap());
        let mut message = b"commonty recovery home pins v1\0".to_vec();
        message.extend(body("").into_bytes());
        body(&hex::encode(key.sign(&message))).into_bytes()
    }

    // A revoked device's pins neither count nor set the bar: the device that
    // revoked it signs the pins again and puts them on the boxes, so a new
    // device takes them
    #[test]
    fn pins_outlive_the_device_that_made_them_being_revoked() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        pin_all(&mut laptop);
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        let pinned = laptop.pinned_recovery_locations().unwrap();
        assert_eq!(phone.pinned_recovery_locations().unwrap(), pinned);
        phone.revoke("laptop").unwrap();
        phone.sync().unwrap();
        assert_eq!(phone.pinned_recovery_locations().unwrap(), pinned);
        let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
        attach(&mut tablet, &s);
        tablet.sync().unwrap();
        assert_eq!(tablet.pinned_recovery_locations().unwrap(), pinned);
        // and the phone can pin again
        phone.pin_recovery_home("box0", "eu", "home0").unwrap();
    }

    // A device pinning a box first takes the pins another device made, so
    // none of theirs is lost
    #[test]
    fn pinning_keeps_the_other_devices_pins() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        laptop.pin_recovery_home("box0", "eu", "home0").unwrap();
        phone.pin_recovery_home("box1", "eu", "home1").unwrap();
        assert_eq!(phone.pinned_recovery_locations().unwrap().len(), 2);
    }

    // Once protected, newer pins that move or drop a pinned home are not
    // taken, however they are numbered and whoever of the account signed them
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    #[test]
    fn protected_homes_are_never_moved_or_dropped_by_newer_pins() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        pin_all(&mut laptop);
        laptop.put("notes/a", b"one").unwrap();
        laptop.flush().unwrap();
        assert!(laptop.protection_status().established);
        let before = laptop.pinned_recovery_locations().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        let homes = |n: usize, moved: bool| -> std::collections::BTreeMap<u64, (String, String)> {
            (0..n).map(|i| (100 + i as u64, ("eu".to_string(), if moved && i == 0 { "elsewhere".into() } else { format!("home{i}") }))).collect()
        };
        for (bad, seq) in [(homes(2, false), 50), (homes(3, true), 60)] {
            let bytes = signed(&phone, &bad, seq);
            for st in &s {
                st.put("recovery/homes", &bytes).unwrap();
            }
            laptop.sync().unwrap();
            assert_eq!(laptop.pinned_recovery_locations().unwrap(), before);
        }
        // nor pinned by hand
        assert!(laptop.pin_recovery_home("box0", "eu", "elsewhere").is_err());
        // a jump past any plausible pinning is not taken either
        let far = signed(&phone, &homes(3, false), u64::MAX - 1);
        for st in &s {
            st.put("recovery/homes", &far).unwrap();
        }
        laptop.sync().unwrap();
        laptop.pin_recovery_home("box1", "eu", "home1").unwrap();
    }

    // The list of homes on this device that cannot be read now is not an empty
    // one, and a damaged one comes back from the boxes, never from nothing
    #[test]
    fn pins_that_do_not_read_are_never_replaced_by_fewer() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        laptop.pin_recovery_home("box0", "eu", "home0").unwrap();
        laptop.pin_recovery_home("box1", "eu", "home1").unwrap();
        let (pins, on_box) = (t.path().join("laptop/recovery-homes"), s[0].get("recovery/homes").unwrap());
        let whole = std::fs::read(&pins).unwrap();
        // there, and not to be read
        std::fs::rename(&pins, t.path().join("held")).unwrap();
        std::fs::create_dir(&pins).unwrap();
        assert!(laptop.pin_recovery_home("box2", "eu", "home2").is_err());
        assert_eq!(s[0].get("recovery/homes").unwrap(), on_box);
        std::fs::remove_dir(&pins).unwrap();
        std::fs::rename(t.path().join("held"), &pins).unwrap();
        assert_eq!(std::fs::read(&pins).unwrap(), whole);
        // damaged, and no box has them: refused, left as it is
        std::fs::write(&pins, &whole[..whole.len() / 2]).unwrap();
        for b in &s {
            b.delete("recovery/homes").unwrap();
        }
        assert!(laptop.pin_recovery_home("box2", "eu", "home2").is_err());
        assert_eq!(std::fs::read(&pins).unwrap(), &whole[..whole.len() / 2]);
        // a box is back with them: whole again, and the new one beside them
        s[1].put("recovery/homes", &on_box).unwrap();
        laptop.pin_recovery_home("box2", "eu", "home2").unwrap();
        assert_eq!(laptop.pinned_recovery_locations().unwrap().len(), 3);
        assert_eq!(std::fs::read(t.path().join("laptop/recovery-homes.unreadable-1")).unwrap(), &whole[..whole.len() / 2]);
    }

    // The signed assignment of boxes to homes that cannot be read now is not
    // "none yet": nothing is signed in its place
    #[test]
    #[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
    fn an_assignment_that_cannot_be_read_is_not_begun_again() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        for i in 0..3 {
            laptop.pin_recovery_home(&format!("box{i}"), "eu", &format!("home{i}")).unwrap();
        }
        laptop.put("a", b"one").unwrap();
        laptop.sync().unwrap();
        laptop.commit_recovery().unwrap();
        let (at, held) = (t.path().join("laptop/recovery-assignment"), t.path().join("held"));
        let whole = std::fs::read(&at).unwrap();
        std::fs::rename(&at, &held).unwrap();
        std::fs::create_dir(&at).unwrap();
        laptop.put("b", b"two").unwrap();
        assert!(laptop.sync().and_then(|_| laptop.commit_recovery()).is_err());
        std::fs::remove_dir(&at).unwrap();
        std::fs::rename(&held, &at).unwrap();
        laptop.commit_recovery().unwrap();
        assert_eq!(std::fs::read(&at).unwrap(), whole, "the same assignment, at its own epoch");
    }

    // Pins below any this device ever took are a replay, never taken, even
    // when the pins it holds were signed by a device revoked since
    #[test]
    fn older_pins_are_never_taken_back() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        phone.pin_recovery_home("box0", "eu", "home0").unwrap();
        let old = s[0].get("recovery/homes").unwrap();
        laptop.sync().unwrap();
        laptop.pin_recovery_home("box1", "eu", "home1").unwrap();
        laptop.pin_recovery_home("box2", "eu", "home2").unwrap();
        let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
        attach(&mut tablet, &s);
        tablet.sync().unwrap();
        assert_eq!(tablet.pinned_recovery_locations().unwrap().len(), 3);
        // the laptop is revoked elsewhere; the boxes hand the tablet the
        // phone's first pins again (still signed by a device of the account)
        phone.revoke("laptop").unwrap();
        let resigned = s[0].get("recovery/homes").unwrap();
        for st in &s {
            st.put("recovery/homes", &old).unwrap();
        }
        tablet.sync().unwrap();
        // not taken: the tablet keeps the three pins it had (signed by the
        // revoked laptop, so they count for nothing until the owner's pins
        // signed again reach it: it fails closed meanwhile)
        let held: serde_json::Value = serde_json::from_slice(&std::fs::read(t.path().join("tablet/recovery-homes")).unwrap()).unwrap();
        assert_eq!(held["homes"].as_object().unwrap().len(), 3);
        assert!(tablet.pinned_recovery_locations().is_err());
        for st in &s {
            st.put("recovery/homes", &resigned).unwrap();
        }
        tablet.sync().unwrap();
        assert_eq!(tablet.pinned_recovery_locations().unwrap().len(), 3);
    }

    // A revoke first takes the newest pins the boxes hold, while their
    // signer is still accepted, so a pin made meanwhile on the revoked
    // device is not lost
    #[test]
    fn a_revoke_keeps_the_newest_pins() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        laptop.pin_recovery_home("box0", "eu", "home0").unwrap();
        laptop.pin_recovery_home("box1", "eu", "home1").unwrap();
        phone.sync().unwrap();
        laptop.pin_recovery_home("box2", "eu", "home2").unwrap();
        phone.revoke("laptop").unwrap();
        assert_eq!(phone.pinned_recovery_locations().unwrap().len(), 3);
        let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
        attach(&mut tablet, &s);
        tablet.sync().unwrap();
        assert_eq!(tablet.pinned_recovery_locations().unwrap().len(), 3);
    }

    // A box copy numbered far past any plausible pinning neither exhausts
    // the numbers nor holds back new pins: it is out of range and replaced
    #[test]
    fn far_future_pins_are_out_of_range_and_replaced() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        let far = signed(&laptop, &[(100u64, ("eu".to_string(), "home0".to_string()))].into_iter().collect(), u64::MAX);
        for st in &s {
            st.put("recovery/homes", &far).unwrap();
        }
        laptop.pin_recovery_home("box1", "eu", "home1").unwrap();
        let mine: serde_json::Value = serde_json::from_slice(&std::fs::read(t.path().join("laptop/recovery-homes")).unwrap()).unwrap();
        assert!(mine["seq"].as_u64().unwrap() < 1 << 20, "{mine}");
        for st in &s {
            assert_eq!(st.get("recovery/homes").unwrap(), std::fs::read(t.path().join("laptop/recovery-homes")).unwrap());
        }
    }

    // A device whose pins' signer was revoked elsewhere never puts them on
    // a box, and takes the owner's pins signed again even when numbered at
    // or below the highest it held, as long as they keep every home it held
    #[test]
    fn unaccepted_pins_are_never_shared_and_have_a_way_back() {
        let t = tempfile::TempDir::new().unwrap();
        let s = stores();
        let (mut laptop, key) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
        attach(&mut laptop, &s);
        laptop.sync().unwrap();
        let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
        attach(&mut phone, &s);
        phone.sync().unwrap();
        for i in 0..3 {
            laptop.pin_recovery_home(&format!("box{i}"), "eu", &format!("home{i}")).unwrap();
        }
        let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
        attach(&mut tablet, &s);
        tablet.sync().unwrap();
        // the phone revokes the laptop while the boxes hold nothing: the
        // tablet's laptop-signed pins are not put back
        for st in &s {
            let _ = st.delete("recovery/homes");
        }
        phone.revoke("laptop").unwrap();
        for st in &s {
            let _ = st.delete("recovery/homes");
        }
        tablet.sync().unwrap();
        for st in &s {
            assert!(st.get("recovery/homes").is_err());
        }
        // the owner's pins signed again, numbered low, keeping every home
        let homes = (0..3).map(|i| (100 + i as u64, ("eu".to_string(), format!("home{i}")))).collect();
        let back = signed(&phone, &homes, 1);
        for st in &s {
            st.put("recovery/homes", &back).unwrap();
        }
        tablet.sync().unwrap();
        assert_eq!(tablet.pinned_recovery_locations().unwrap().len(), 3);
    }
}

// Homes are fully automatic (docs/design/addresses.md, Homes): an owner
// with the app only, who never pins a home, gets protected admission once
// the boxes' observed homes put its boxes in three homes; and protection,
// once established, never falls back to best effort when those homes fold.
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn observed_homes_give_an_app_only_owner_protected_admission() {
    use commonty_storage::boxes::MemStore;
    use commonty_storage::locate::box_place;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("phone"), "phone").unwrap();
    let keys: Vec<[u8; 32]> = (1..=3u8).map(|i| [i; 32]).collect();
    for (i, k) in keys.iter().enumerate() {
        // what the box was added with says nothing once a Worker is used
        c.attach(box_place(k), "unknown", "unknown", &format!("box{i}"), Arc::new(MemStore::retaining(256 << 20)));
    }
    c.set_worker_key([5; 32]).unwrap();
    let homes = |ids: [&str; 3]| -> BTreeMap<[u8; 32], String> { keys.iter().copied().zip(ids.iter().map(|s| s.to_string())).collect() };
    // two observed homes: best effort, said so
    c.set_observed_homes(homes(["obs:aa", "obs:aa", "obs:bb"])).unwrap();
    c.put("notes/a", b"one").unwrap();
    c.sync().unwrap();
    c.commit_recovery().unwrap();
    assert!(!c.account().protected());
    assert_eq!(c.homes_short(), Some(2), "said, where a member can act");
    // three: protected, from the observed homes alone
    c.set_observed_homes(homes(["obs:aa", "obs:bb", "obs:cc"])).unwrap();
    assert_eq!(c.pinned_recovery_locations().unwrap().len(), 3);
    let s = c.commit_recovery().unwrap();
    assert!(c.account().protected(), "three observed homes protect");
    assert_eq!(c.homes_short(), None);
    assert!(s.established && s.current_protected, "{s:?}");
    // the homes fold into one: still protected, never best effort again
    c.set_observed_homes(homes(["obs:aa", "obs:aa", "obs:aa"])).unwrap();
    c.put("notes/b", b"two").unwrap();
    c.sync().unwrap();
    let _ = c.commit_recovery();
    assert!(c.protection_established());
    assert!(!c.protection_status().current_protected, "a protected save waits; it is not admitted as best effort");
}

// an account with a fixed allowance (a declared account): a save past it is
// refused before anything is written, one within it and one already kept are not
#[test]
fn a_save_past_the_allowance_is_refused_and_writes_nothing() {
    let mut w = world(3);
    let first = data(2_000_000, 7);
    w.c.put("a.bin", &first).unwrap();
    let kept = w.c.kept_bytes();
    w.c.limit = Some(kept + 1_000_000);
    // the same bytes again cost nothing
    w.c.put("again.bin", &first).unwrap();
    assert!(w.c.put("b.bin", &data(3_000_000, 8)).is_err());
    assert_eq!(w.c.kept_bytes(), kept);
    assert!(w.c.get("b.bin").is_err());
    w.c.put("c.bin", &data(200_000, 9)).unwrap();
    w.c.limit = None;
    w.c.put("b.bin", &data(3_000_000, 8)).unwrap();
}

// an account already above its allowance (a smaller one since, a box taken
// away) loses nothing but new saves: it reads, moves, deletes and syncs, and
// a new device of it reads everything
#[test]
fn an_account_above_its_allowance_still_reads_deletes_and_syncs() {
    let mut w = world(3);
    let (one, two) = (data(2_000_000, 31), data(1_000_000, 32));
    w.c.put("one.bin", &one).unwrap();
    w.c.put("two.bin", &two).unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    w.c.limit = Some(w.c.kept_bytes() / 4);
    assert!(w.c.put("three.bin", &data(200_000, 33)).is_err());
    assert_eq!(w.c.get("one.bin").unwrap(), one);
    // what is kept already may be saved again
    w.c.put("one again.bin", &one).unwrap();
    w.c.delete("one.bin").unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    assert!(w.c.get("one.bin").is_err());
    assert_eq!(w.c.get("one again.bin").unwrap(), one);
    assert_eq!(w.c.get("two.bin").unwrap(), two);
}

// with retention, a deleted file's bytes are kept for their 90 days and still
// count against a declared allowance: deleting does not make room to save past it
#[test]
fn deleted_files_still_count_against_the_allowance_while_retained() {
    let mut w = world(3);
    w.c.put("a.bin", &data(2_000_000, 21)).unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    let kept = w.c.kept_bytes();
    w.c.limit = Some(kept + 500_000);
    w.c.delete("a.bin").unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    assert_eq!(w.c.kept_bytes(), kept, "a deleted file's retained bytes left the count");
    assert!(w.c.put("b.bin", &data(2_000_000, 22)).is_err(), "deleting made room past the allowance");
}

// A file another device has listed but not finished sending must not stop
// everything else from being protected: it is on its way, said as such, and
// covered by itself once it arrives (found on a first device that never
// reached "protected": "recovery chunk missing").
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_file_still_on_its_way_from_another_device_holds_up_only_itself() {
    use commonty_storage::boxes::MemStore;
    use commonty_storage::locate::box_place;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let keys: Vec<[u8; 32]> = (1..=3u8).map(|i| [i; 32]).collect();
    let boxes: Vec<Arc<MemStore>> = keys.iter().map(|_| Arc::new(MemStore::retaining(8 << 20))).collect();
    let homes: BTreeMap<[u8; 32], String> = keys.iter().copied().zip(["obs:aa", "obs:bb", "obs:cc"].map(String::from)).collect();
    let attach = |c: &mut Client| {
        for (i, k) in keys.iter().enumerate() {
            c.attach(box_place(k), "unknown", "unknown", &format!("box{i}"), boxes[i].clone());
        }
        c.set_worker_key([5; 32]).unwrap();
        c.set_observed_homes(homes.clone()).unwrap();
    };
    let (mut phone, key) = Client::init(&t.path().join("phone"), "phone").unwrap();
    attach(&mut phone);
    phone.put("notes/a", b"one").unwrap();
    phone.sync().unwrap();
    assert!(phone.commit_recovery().unwrap().current_protected);
    let mut laptop = Client::recover(&t.path().join("laptop"), "laptop", &key).unwrap();
    attach(&mut laptop);
    laptop.sync().unwrap();
    // a file too big for the boxes: listed, its pieces never there
    let mut noise = vec![0u8; 48 << 20];
    blake3::Hasher::new().update(b"noise").finalize_xof().fill(&mut noise);
    laptop.put("films/big", &noise).unwrap();
    let report = laptop.sync().unwrap();
    assert!(laptop.waiting_uploads() > 0, "{report:?}");
    phone.sync().unwrap();
    assert!(!phone.list().iter().any(|e| e.name == "films/big"), "not shown until it can be read");
    phone.put("notes/b", b"two").unwrap();
    phone.sync().unwrap();
    let status = phone.commit_recovery().unwrap();
    assert_eq!(status.on_their_way, 1, "{status:?}");
    assert!(status.current_protected && status.pending, "the rest is protected, not all of it: {status:?}");
    // the rest is committed: another device restores it
    let mut tablet = Client::recover(&t.path().join("tablet"), "tablet", &key).unwrap();
    attach(&mut tablet);
    tablet.sync().unwrap();
    assert_eq!(tablet.get("notes/b").unwrap(), b"two");
    // there is room now: it arrives, and is covered with no one asking
    for b in &boxes {
        b.capacity.store(1 << 30, std::sync::atomic::Ordering::SeqCst);
    }
    while laptop.waiting_uploads() > 0 {
        laptop.sync().unwrap();
    }
    laptop.sync().unwrap();
    phone.sync().unwrap();
    let status = phone.commit_recovery().unwrap();
    assert!(status.on_their_way == 0 && status.current_protected && !status.pending, "{status:?}");
}

// Data stored while every box counted as one home is moved once the boxes'
// homes are known: by the owner's own device, a part with each sync (never
// all at once), each sync going on by itself until it is protected.
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn data_stored_under_one_home_is_spread_a_part_at_a_time() {
    use commonty_storage::boxes::MemStore;
    use commonty_storage::locate::box_place;
    use std::collections::BTreeMap;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let keys: Vec<[u8; 32]> = (1..=5u8).map(|i| [i; 32]).collect();
    let boxes: Vec<Arc<MemStore>> = keys.iter().map(|_| Arc::new(MemStore::retaining(1 << 30))).collect();
    let (mut c, _) = Client::init(&t.path().join("phone"), "phone").unwrap();
    let attach = |c: &mut Client, i: usize| c.attach(box_place(&keys[i]), "unknown", "unknown", &format!("box{i}"), boxes[i].clone());
    for i in 0..3 {
        attach(&mut c, i);
    }
    c.set_worker_key([5; 32]).unwrap();
    let homes = |ids: [&str; 5]| -> BTreeMap<[u8; 32], String> { keys.iter().copied().zip(ids.map(String::from)).collect() };
    c.set_observed_homes(homes(["obs:aa"; 5])).unwrap();
    for n in 0..4 {
        c.put(&format!("notes/{n}"), format!("note {n}").as_bytes()).unwrap();
        c.sync().unwrap();
    }
    c.flush().unwrap();
    assert!(!c.account().protected());
    // two more boxes appear, in houses of their own; nothing of the phone's
    // own changes
    attach(&mut c, 3);
    attach(&mut c, 4);
    c.set_observed_homes(homes(["obs:aa", "obs:aa", "obs:aa", "obs:bb", "obs:cc"])).unwrap();
    c.flush_budget = Some(std::time::Duration::ZERO);
    let mut moving = 0;
    for sync in 0.. {
        let report = c.flush().unwrap();
        if c.protection_status().current_protected {
            break;
        }
        assert!(report.more && sync < 100, "{sync}: {report:?}");
        moving += usize::from(report.warnings.iter().any(|w| w.starts_with("MOVING:")));
    }
    assert!(moving >= 3, "a part at a time: {moving}");
    for n in 0..4 {
        assert_eq!(c.get(&format!("notes/{n}")).unwrap(), format!("note {n}").as_bytes());
    }
}

// A file saved while one box of three did not answer is cut for two; the next
// sync of its device cuts it anew for three and drops the old pieces. A device
// that knows only those opens it all the same, and its own sync meets no
// error, whichever of two such bundles is named first.
#[test]
fn a_file_cut_anew_by_another_device_opens_before_and_after_a_sync() {
    use commonty_storage::boxes::MemStore;
    use std::sync::{atomic::Ordering, Arc};
    let mut orders = std::collections::BTreeSet::new();
    for round in 0..24 {
        let t = tempfile::TempDir::new().unwrap();
        let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(sized())).collect();
        let attach = |c: &mut Client| {
            for (i, b) in boxes.iter().enumerate() {
                c.attach(100 + i as u64, "claimed", "claimed", &format!("box{i}"), b.clone());
            }
        };
        let (mut a, key) = Client::init(&t.path().join("a"), "a").unwrap();
        attach(&mut a);
        a.sync().unwrap();
        let mut b = Client::recover(&t.path().join("b"), "b", &key).unwrap();
        attach(&mut b);
        b.sync().unwrap();
        boxes[2].offline.store(true, Ordering::SeqCst);
        let (one, two) = (format!("first {round}"), format!("second {round}"));
        a.put("one", one.as_bytes()).unwrap();
        a.flush().unwrap();
        let first: Vec<_> = a.cat.bundles.keys().copied().collect();
        a.put("two", two.as_bytes()).unwrap();
        a.sync().unwrap();
        let second = a.cat.bundles.keys().find(|k| !first.contains(k)).copied().unwrap();
        orders.insert(first[0] < second);
        b.sync().unwrap();
        boxes[2].offline.store(false, Ordering::SeqCst);
        let report = a.sync().unwrap();
        assert!(report.flush.is_none(), "{report:?}");
        assert_eq!(b.get("one").unwrap(), one.as_bytes(), "before its sync");
        let report = b.sync().unwrap();
        assert!(report.flush.is_none(), "{report:?}");
        assert_eq!(b.get("two").unwrap(), two.as_bytes(), "after its sync");
        if orders.len() == 2 {
            break;
        }
    }
    assert_eq!(orders.len(), 2, "both orders of the bundles' names");
}

// The same for a flush without a sync (the app's sender): it takes the other
// device's record over and fails on nothing.
#[test]
fn a_flush_takes_over_what_another_device_cut_anew() {
    use commonty_storage::boxes::MemStore;
    use std::sync::{atomic::Ordering, Arc};
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(sized())).collect();
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, "claimed", "claimed", &format!("box{i}"), b.clone());
        }
    };
    let (mut a, key) = Client::init(&t.path().join("a"), "a").unwrap();
    attach(&mut a);
    a.sync().unwrap();
    boxes[2].offline.store(true, Ordering::SeqCst);
    a.put("one", b"cut for two boxes").unwrap();
    a.sync().unwrap();
    let mut b = Client::recover(&t.path().join("b"), "b", &key).unwrap();
    attach(&mut b);
    b.sync().unwrap();
    boxes[2].offline.store(false, Ordering::SeqCst);
    a.sync().unwrap();
    b.flush().unwrap();
    assert_eq!(b.get("one").unwrap(), b"cut for two boxes");
}

fn sized() -> commonty_storage::boxes::MemStore {
    let store = commonty_storage::boxes::MemStore::default();
    store.capacity.store(1 << 30, std::sync::atomic::Ordering::SeqCst);
    store
}

// Both records of a bundle there, the pieces of neither readable (boxes
// away): an error, after a bounded number of requests, and no second search
// for a file opened again until a sync takes something in.
#[test]
fn a_file_no_record_can_read_is_looked_for_once() {
    use commonty_storage::boxes::{MemStore, PieceStore};
    use std::sync::{atomic::Ordering, Arc};
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(sized())).collect();
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, "claimed", "claimed", &format!("box{i}"), b.clone());
        }
    };
    let (mut a, key) = Client::init(&t.path().join("a"), "a").unwrap();
    attach(&mut a);
    a.sync().unwrap();
    boxes[2].offline.store(true, Ordering::SeqCst);
    a.put("one", b"cut for two boxes").unwrap();
    a.sync().unwrap();
    let mut b = Client::recover(&t.path().join("b"), "b", &key).unwrap();
    attach(&mut b);
    b.sync().unwrap();
    let old: Vec<_> = boxes[..2].iter().map(|s| (s, s.list("stripes/").unwrap()))
        .flat_map(|(s, names)| names.into_iter().map(|n| (s.clone(), s.get(&n).unwrap(), n))).collect();
    boxes[2].offline.store(false, Ordering::SeqCst);
    a.sync().unwrap();
    for (store, bytes, name) in &old {
        store.put(name, bytes).unwrap();
    }
    for store in &boxes {
        for name in store.list("pieces/").unwrap() {
            store.delete(&name).unwrap();
        }
    }
    let gets = || boxes.iter().map(|s| s.reads.load(Ordering::Relaxed)).sum::<u64>();
    let open = |b: &Client| {
        let before = gets();
        assert!(b.get("one").is_err());
        gets() - before
    };
    let first = open(&b);
    assert!(first < 60, "{first}");
    let again = open(&b);
    assert!(again + 3 <= first, "looked again: {again} of {first}");
    for _ in 0..20 {
        assert_eq!(open(&b), again);
    }
    // another device's news: looked for again
    a.put("two", b"news").unwrap();
    a.sync().unwrap();
    b.sync().unwrap();
    assert!(open(&b) > again);
}

// A device back after a week: a thousand small changes of another device's to
// take in. It has nothing of its own to protect, so it reads catalogs and
// records, never what is stored back: not because it learned the boxes' homes
// for the first time, and not because its note of the last commit is old
// (storage-speed-net: 58 seconds, against 8).
#[test]
fn a_catch_up_without_changes_of_its_own_reads_nothing_back() {
    use commonty_storage::boxes::MemStore;
    use std::sync::{atomic::Ordering, Arc};
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..4).map(|_| Arc::new(MemStore::retaining(1 << 30))).collect();
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, "claimed", if i < 2 { "house1" } else { "claimed" }, &format!("box{i}"), b.clone());
        }
    };
    let cost = || -> (u64, u64) {
        boxes.iter().fold((0, 0), |(n, b), s| (n + s.reads.load(Ordering::Relaxed), b + s.read_bytes.load(Ordering::Relaxed)))
    };
    let (mut house, key) = Client::init(&t.path().join("house"), "house").unwrap();
    attach(&mut house);
    // stored data far larger than any catalog
    let mut film = vec![0u8; 8 << 20];
    blake3::Hasher::new().finalize_xof().fill(&mut film);
    house.put("film", &film).unwrap();
    house.sync().unwrap();
    let mut phone = Client::recover(&t.path().join("phone"), "phone", &key).unwrap();
    attach(&mut phone);
    phone.sync().unwrap();
    let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let catch_up = |house: &mut Client, phone: &mut Client, round: u32| {
        for i in 0..1000 {
            house.put(&format!("notes/{}", i % 300), format!("round {round} change {i}").as_bytes()).unwrap();
        }
        house.sync().unwrap();
        let before = cost();
        phone.sync().unwrap();
        let after = cost();
        assert_eq!(phone.get("notes/1").unwrap(), format!("round {round} change 901").as_bytes());
        (after.0 - before.0, after.1 - before.1)
    };
    let check = |what: &str, (reads, bytes): (u64, u64)| {
        assert!(reads <= 150 && bytes < 2 << 20, "{what}: {reads} reads, {bytes} bytes");
    };
    check("back", catch_up(&mut house, &mut phone, 0));
    // the boxes' homes, heard for the first time
    let homes = |name: &str| (0..4u8).map(|i| ([i + 1; 32], format!("obs:{name}{}", i / 2))).collect();
    phone.set_observed_homes(homes("a")).unwrap();
    check("homes first heard", catch_up(&mut house, &mut phone, 1));
    // homes that differ later, and a week later
    phone.set_observed_homes(homes("b")).unwrap();
    check("homes changed", catch_up(&mut house, &mut phone, 2));
    phone.clock = Some(start + 8 * 86400);
    check("a week later", catch_up(&mut house, &mut phone, 3));
}

// Saves first, the boxes' homes heard after: the commit made without them may
// hold everything in one house, so the next flush commits again.
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn homes_first_heard_after_a_save_make_the_next_flush_commit_again() {
    use commonty_storage::boxes::MemStore;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("laptop"), "laptop").unwrap();
    for i in 0..2u64 {
        c.attach(100 + i, "claimed", "claimed", &format!("box{i}"), Arc::new(MemStore::retaining(1 << 30)));
    }
    c.put("note", b"kept in one house").unwrap();
    c.flush().unwrap();
    let note = t.path().join("laptop").join("recovery-flush-seq");
    assert!(note.exists());
    c.set_observed_homes([1u8, 2].map(|i| ([i; 32], "obs:aa".to_string())).into()).unwrap();
    assert!(!note.exists());
    c.flush().unwrap();
    assert!(note.exists());
}

// Something new arrives at every sync for a week: the checks that read back
// are put off, and each still runs.
#[test]
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
fn recovery_checks_run_though_every_sync_takes_something_in() {
    use commonty_storage::boxes::MemStore;
    use std::sync::Arc;
    let t = tempfile::TempDir::new().unwrap();
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::retaining(1 << 30))).collect();
    let attach = |c: &mut Client| {
        for (i, b) in boxes.iter().enumerate() {
            c.attach(100 + i as u64, "region", &format!("home{i}"), &format!("box{i}"), b.clone());
        }
    };
    let (mut house, key) = Client::init(&t.path().join("house"), "house").unwrap();
    attach(&mut house);
    house.put("first", b"stored").unwrap();
    house.sync().unwrap();
    let dir = t.path().join("phone");
    let mut phone = Client::recover(&dir, "phone", &key).unwrap();
    attach(&mut phone);
    let start = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    let checks = ["recovery-ciphertext-verification", "recovery-verification", "recovery-synthetic-verification"];
    for step in 0..=4 * 8 {
        house.put(&format!("new/{step}"), format!("change {step}").as_bytes()).unwrap();
        house.sync().unwrap();
        phone.clock = Some(start + step * 6 * 3600);
        phone.sync().unwrap();
        if step == 0 {
            assert!(checks.iter().all(|c| !dir.join(c).exists()), "nothing is read back in the first catch-up");
        }
    }
    for check in checks {
        assert!(dir.join(check).exists(), "{check} never ran");
    }
}

// A folder box a device never read the other devices' catalogs from (on
// Windows its listing once named them with '\', so it skipped them): once it
// does read them, a sync and a clean-up keep every file of both devices
#[test]
fn a_device_that_never_saw_the_others_catalogs_deletes_nothing_of_theirs() {
    use commonty_storage::boxes::DirStore;
    let t = TempDir::new().unwrap();
    let (mut a, _) = init_client(&t.path().join("a"), "laptop");
    let mut places = Vec::new();
    for b in ["b1", "b2", "b3"] {
        places.push((a.add_box(&t.path().join(b), "r", b, b).unwrap(), b));
    }
    let (theirs, mine) = (data(800_000, 70), data(700_000, 71));
    a.put("laptop's", &theirs).unwrap();
    a.sync().unwrap();
    let mut b = Client::create(&t.path().join("b"), "phone", Keys::from_master(*root(&a).master())).unwrap();
    for (place, n) in &places {
        b.attach(*place, "r", n, n, Arc::new(DirStore::open(&t.path().join(n)).unwrap()));
    }
    // the laptop's catalogs out of the phone's sight, as its listing hid them
    let hidden = t.path().join("hidden");
    let index = |n: &str| t.path().join(n).join("index");
    for (_, n) in &places {
        std::fs::create_dir_all(hidden.join(n)).unwrap();
        std::fs::rename(index(n), hidden.join(n).join("index")).unwrap();
    }
    b.put("phone's", &mine).unwrap();
    b.sync().unwrap();
    b.gc().unwrap();
    b.clean_strays();
    // the laptop's catalogs seen at last, beside the phone's own
    for (_, n) in &places {
        for f in std::fs::read_dir(hidden.join(n).join("index")).unwrap() {
            let f = f.unwrap();
            std::fs::rename(f.path(), index(n).join(f.file_name())).unwrap();
        }
    }
    b.sync().unwrap();
    b.gc().unwrap();
    b.clean_strays();
    a.sync().unwrap();
    a.gc().unwrap();
    a.clean_strays();
    for c in [&a, &b] {
        assert_eq!(c.get("laptop's").unwrap(), theirs);
        assert_eq!(c.get("phone's").unwrap(), mine);
    }
    let mut r = Client::create(&t.path().join("r"), "reader", Keys::from_master(*root(&a).master())).unwrap();
    for (place, n) in &places {
        r.attach(*place, "r", n, n, Arc::new(DirStore::open(&t.path().join(n)).unwrap()));
    }
    r.sync().unwrap();
    assert_eq!(r.get("laptop's").unwrap(), theirs);
    assert_eq!(r.get("phone's").unwrap(), mine);
}

// Eight devices of one account, one saves: each other takes it in once, one
// of them writes it too, as the second copy, and none reads more for there
// being many.
#[test]
fn a_change_among_many_devices_is_written_twice_however_many_there_are() {
    use commonty_storage::boxes::{MemStore, PieceStore};
    use std::sync::{atomic::Ordering, Arc};
    let t = tempfile::TempDir::new().unwrap();
    let store = Arc::new(MemStore::default());
    store.capacity.store(1 << 30, Ordering::SeqCst);
    let attach = |c: &mut Client| c.attach(100, "claimed", "claimed", "box0", store.clone());
    let (mut first, key) = Client::init(&t.path().join("0"), "d0").unwrap();
    attach(&mut first);
    first.sync().unwrap();
    let mut ds = vec![first];
    for i in 1..8 {
        let mut c = Client::recover(&t.path().join(i.to_string()), &format!("d{i}"), &key).unwrap();
        attach(&mut c);
        c.sync().unwrap();
        ds.push(c);
    }
    for _ in 0..3 {
        for d in &mut ds {
            d.sync().unwrap();
        }
    }
    let catalogs = || store.list("index/").unwrap();
    for who in [0usize, 5] {
        let before = catalogs();
        ds[who].put("note", format!("saved by {who}").as_bytes()).unwrap();
        ds[who].flush().unwrap();
        ds[who].sync().unwrap();
        let told = catalogs();
        assert_ne!(told, before);
        let reads = store.reads.load(Ordering::SeqCst);
        // what the first round leaves: one more catalog than the writer's
        let mut kept = Vec::new();
        for round in 0..2 {
            for (i, d) in ds.iter_mut().enumerate() {
                if i != who {
                    d.sync().unwrap();
                    assert_eq!(d.get("note").unwrap(), format!("saved by {who}").as_bytes(), "device {i}, round {round}");
                }
            }
            if round == 0 {
                kept = catalogs();
            }
        }
        // a catalog written again has a new mark
        let written = |from: &[String]| from.iter().filter(|n| !told.contains(n)).count();
        assert_eq!(catalogs(), kept, "written again");
        assert_eq!(written(&kept), 1, "one device that took it in writes its own, for the second copy: {kept:?}");
        // each of seven: two catalogs, and in two syncs and opening the file
        // the account, the settings and the piece's record, however many
        // devices there are
        let reads = store.reads.load(Ordering::SeqCst) - reads;
        assert!(reads <= 7 * 13, "{reads} reads");
    }
    // the box loses the writer's catalog: the second copy has it, with no
    // other device syncing
    let catalog = format!("index/{:016x}", ds[5].cat.device);
    let of = |n: &String, catalog: &str| n == catalog || n.starts_with(&format!("{catalog}."));
    for n in catalogs().into_iter().filter(|n| of(n, &catalog)) {
        store.delete(&n).unwrap();
    }
    let mut new = Client::recover(&t.path().join("new"), "new", &key).unwrap();
    attach(&mut new);
    new.sync().unwrap();
    assert_eq!(new.get("note").unwrap(), b"saved by 5");
}

// devices of one account on one box in memory, all having heard of each other
#[cfg(test)]
fn household(t: &std::path::Path, n: usize, boxes: &[std::sync::Arc<commonty_storage::boxes::MemStore>]) -> Vec<Client> {
    let mut ds: Vec<Client> = Vec::new();
    let mut key = String::new();
    for i in 0..n {
        let dir = t.join(i.to_string());
        let mut c = if i == 0 {
            let (c, k) = Client::init(&dir, "d0").unwrap();
            key = k;
            c
        } else {
            Client::recover(&dir, &format!("d{i}"), &key).unwrap()
        };
        for (k, b) in boxes.iter().enumerate() {
            c.attach(100 + k as u64, "claimed", &format!("home{k}"), &format!("box{k}"), b.clone());
        }
        c.sync().unwrap();
        ds.push(c);
    }
    for _ in 0..3 {
        for d in &mut ds {
            d.sync().unwrap();
        }
    }
    ds
}

#[cfg(test)]
fn mem_box() -> std::sync::Arc<commonty_storage::boxes::MemStore> {
    let store = std::sync::Arc::new(commonty_storage::boxes::MemStore::default());
    store.capacity.store(1 << 30, std::sync::atomic::Ordering::SeqCst);
    store
}

// A ratio set to fewer pieces: the old pieces go once every device's own
// catalog names the new ones, so none stays quiet over a move. Four devices:
// two that could each wait for the other
#[test]
fn a_ratio_set_to_fewer_pieces_drops_the_old_ones_with_several_devices() {
    use commonty_storage::boxes::PieceStore;
    let t = TempDir::new().unwrap();
    let boxes: Vec<_> = (0..6).map(|_| mem_box()).collect();
    let mut ds = household(t.path(), 4, &boxes);
    let pieces = || boxes.iter().flat_map(|b| b.list("pieces/").unwrap()).collect::<Vec<_>>();
    ds[0].set_ratio("/", 3, 2).unwrap();
    ds[0].put("f", &data(1_500_000, 41)).unwrap();
    ds[0].flush().unwrap();
    for _ in 0..3 {
        for d in &mut ds {
            d.sync().unwrap();
        }
    }
    assert!(pieces().iter().any(|n| n.contains(".3-2.")), "{:?}", pieces());
    ds[0].set_ratio("/", 2, 1).unwrap();
    for _ in 0..6 {
        for d in &mut ds {
            d.sync().unwrap();
        }
    }
    let left = pieces();
    assert!(left.iter().all(|n| n.contains(".2-1.")) && left.len() == 3, "old pieces stay: {left:?}");
}

// A box set back to an older state while the two that wrote the last change
// are off: a third that has it says it again at its next sync
#[test]
fn a_box_set_back_is_told_by_a_third_device_at_its_next_sync() {
    use commonty_storage::boxes::PieceStore;
    let t = TempDir::new().unwrap();
    let store = mem_box();
    let mut ds = household(t.path(), 4, std::slice::from_ref(&store));
    let index = || store.list("index/").unwrap().into_iter().map(|n| (n.clone(), store.get(&n).unwrap())).collect::<Vec<_>>();
    let before = index();
    ds[0].put("note", b"the change").unwrap();
    ds[0].flush().unwrap();
    ds[0].sync().unwrap();
    for _ in 0..2 {
        for d in ds.iter_mut().skip(1) {
            d.sync().unwrap();
        }
    }
    // one of the three that took it in wrote; `third` is one that did not
    let new: Vec<String> = index().into_iter().filter(|x| !before.contains(x)).map(|x| x.0).collect();
    let third = (1..4).find(|i| !new.iter().any(|n| n.contains(&format!("{:016x}", ds[*i].cat.device)))).unwrap();
    for n in store.list("index/").unwrap() {
        store.delete(&n).unwrap();
    }
    for (n, b) in &before {
        store.put(n, b).unwrap();
    }
    ds[third].sync().unwrap();
    let now = store.list("index/").unwrap();
    let mine = format!("index/{:016x}.", ds[third].cat.device);
    assert!(now.iter().any(|n| n.starts_with(&mine) && !before.iter().any(|b| &b.0 == n)), "not said again: {now:?}");
}

// Left to what two others say for a day at most: then it writes its own all the
// same
#[test]
fn a_device_quiet_over_what_others_say_writes_its_own_after_a_day() {
    use commonty_storage::boxes::PieceStore;
    let t = TempDir::new().unwrap();
    let store = mem_box();
    let mut ds = household(t.path(), 4, std::slice::from_ref(&store));
    let mut at = ds[0].now();
    for d in &mut ds {
        d.clock = Some(at);
    }
    let mark_of = |d: &Client| {
        let mine = format!("index/{:016x}.", d.cat.device);
        store.list("index/").unwrap().into_iter().find(|n| n.starts_with(&mine)).unwrap()
    };
    let before: Vec<String> = ds.iter().map(&mark_of).collect();
    ds[0].put("note", b"the change").unwrap();
    ds[0].flush().unwrap();
    for _ in 0..3 {
        for d in &mut ds {
            d.sync().unwrap();
        }
    }
    let quiet = (1..4).find(|i| mark_of(&ds[*i]) == before[*i]).expect("one that wrote nothing");
    at += 86_400 - 60;
    ds[quiet].clock = Some(at);
    ds[quiet].sync().unwrap();
    assert_eq!(mark_of(&ds[quiet]), before[quiet], "written inside the day");
    at += 120;
    ds[quiet].clock = Some(at);
    ds[quiet].sync().unwrap();
    assert_ne!(mark_of(&ds[quiet]), before[quiet], "nothing written after a day");
}

// Taking a file in step by step (take.rs). `bytes` of it are all different,
// so none of it dedups against itself.
fn film(bytes: usize) -> Vec<u8> {
    let mut out = vec![0u8; bytes];
    blake3::Hasher::new().update(b"film").finalize_xof().fill(&mut out);
    out
}

// Stopped part way, as a lock or a crash stops it: no file. Taken in again,
// what was stored or sent before is neither a second time; never taken in
// again, cleanup takes it all once its pins have run out
#[test]
fn a_file_stopped_part_way_leaves_no_file_and_is_not_sent_again() {
    use commonty_storage::boxes::{MemStore, PieceStore};
    use commonty_storage::client::{take_reader, TakeStep, STEP};
    use std::sync::{atomic::Ordering, Arc};
    let data = film(80 << 20);
    let t = tempfile::TempDir::new().unwrap();
    let store = Arc::new(MemStore::default());
    store.capacity.store(1 << 32, Ordering::SeqCst);
    let attach = |c: &mut Client| c.attach(100, "claimed", "claimed", "box0", store.clone());
    let sent = || -> u64 { store.list("pieces/").unwrap().iter().map(|n| store.get(n).unwrap().len() as u64).sum() };
    let dir = t.path().join("a");
    let (mut c, key) = Client::init(&dir, "a").unwrap();
    attach(&mut c);
    c.sync().unwrap();
    // eight steps, each entering no more than one step's bytes, then the end
    let mut steps = 0;
    let out = take_reader("film", &data[..], &mut |step: &mut TakeStep<'_>| {
        if steps == 8 {
            return Err(commonty_storage::Error::Refused("locked".into()));
        }
        steps += 1;
        let before = c.kept_bytes();
        step(&mut c)?;
        let entered = c.kept_bytes() - before;
        assert!(entered <= (STEP + (2 << 20)) as u64, "{entered} bytes in one step");
        Ok(())
    });
    assert!(out.is_err());
    assert!(c.get("film").is_err(), "half a file");
    let entered = c.kept_bytes();
    assert!(entered > STEP as u64, "{entered}");
    c.flush().unwrap();
    let first = sent();
    drop(c);
    let mut c = Client::open(&dir).unwrap();
    attach(&mut c);
    assert!(c.get("film").is_err(), "half a file after opening again");
    c.put_reader("film", &data[..]).unwrap();
    c.flush().unwrap();
    assert_eq!(c.get("film").unwrap(), data);
    // no chunk twice: what is kept and what was sent are one file's worth
    assert!(c.kept_bytes() < data.len() as u64 + (1 << 20), "{}", c.kept_bytes());
    assert!(sent() < data.len() as u64 + (2 << 20), "{} after {first}", sent());

    // another, stopped and never taken in again
    let other = {
        let mut d = data.clone();
        d.iter_mut().for_each(|b| *b ^= 0x5a);
        d
    };
    let before = c.kept_bytes();
    let mut steps = 0;
    assert!(take_reader("other", &other[..], &mut |step: &mut TakeStep<'_>| {
        steps += 1;
        if steps > 8 {
            return Err(commonty_storage::Error::Refused("locked".into()));
        }
        step(&mut c)
    })
    .is_err());
    assert!(c.kept_bytes() > before);
    c.flush().unwrap();
    c.clock = Some(std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 2 * commonty_storage::client::PIN_FOR);
    c.gc().unwrap();
    c.gc().unwrap();
    assert_eq!(c.kept_bytes(), before, "space of a file that is not there");
    drop(key);
}

// One that ends with an error keeps none of its chunks from cleanup, whether
// it is its reader, a step or the last save that fails
#[test]
fn a_file_that_fails_lets_go_of_its_pins() {
    use commonty_storage::client::{take_reader, TakeStep};
    struct Fails<'a>(&'a [u8]);
    impl std::io::Read for Fails<'_> {
        fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
            if self.0.is_empty() {
                return Err(std::io::Error::other("the stick was pulled out"));
            }
            self.0.read(out)
        }
    }
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("a"), "a").unwrap();
    // past one read ahead, so part of it is in when the reader fails
    let data = film(70 << 20);
    assert!(take_reader("film", Fails(&data), &mut |step: &mut TakeStep<'_>| step(&mut c)).is_err());
    assert_eq!(c.cat.pins.len(), 0, "the reader failed");
    // no room for a step, with a client lent and with one's own
    let data = &data[..12 << 20];
    c.limit = Some(1);
    let other: Vec<u8> = data.iter().map(|b| b ^ 0x5a).collect();
    assert!(take_reader("other", &other[..], &mut |step: &mut TakeStep<'_>| step(&mut c)).is_err());
    assert_eq!(c.cat.pins.len(), 0, "a step failed");
    assert!(c.put_reader("other", &other[..]).is_err());
    assert!(c.put("other", b"small, and no room for it").is_err());
    assert_eq!(c.cat.pins.len(), 0, "a save failed");
    // the client gone too (locked): the error is still the first one
    let mut left = 3;
    let out = take_reader("film 2", &other[..], &mut |step: &mut TakeStep<'_>| {
        if left == 0 {
            return Err(commonty_storage::Error::Refused("locked".into()));
        }
        left -= 1;
        step(&mut c)
    });
    assert!(out.is_err());
}

// Another device marks for cleanup what a file being taken in relies on:
// before the step that enters it, it is sealed again; after, the file is
// refused, and goes in when it is given again
#[test]
fn a_part_marked_for_cleanup_meanwhile_is_sealed_again_or_refused() {
    use commonty_storage::boxes::MemStore;
    use commonty_storage::client::{take_reader, TakeStep};
    use std::sync::{atomic::Ordering, Arc};
    for before_its_step in [true, false] {
        let t = tempfile::TempDir::new().unwrap();
        let store = Arc::new(MemStore::default());
        store.capacity.store(1 << 32, Ordering::SeqCst);
        let (mut c, _) = Client::init(&t.path().join("a"), "a").unwrap();
        c.attach(100, "claimed", "claimed", "box0", store);
        c.sync().unwrap();
        let data = film(12 << 20);
        c.put("known", &data).unwrap();
        c.flush().unwrap();
        // as the mark comes in with a sync between two steps
        let mark = |c: &mut Client| {
            let all: Vec<_> = c.cat.bundles.iter().map(|(id, _)| *id).collect();
            for id in all {
                c.cat.condemned.entry(id).or_default();
            }
        };
        let last = |c: &mut Client| {
            let mut n = 0;
            take_reader("steps", &data[..], &mut |step: &mut TakeStep<'_>| { n += 1; step(c) }).unwrap();
            n
        };
        let steps = last(&mut c);
        // asked what stood there, for its key and for what is known; then the parts
        let at = if before_its_step { 4 } else { steps };
        let mut n = 0;
        let out = take_reader("film", &data[..], &mut |step: &mut TakeStep<'_>| {
            n += 1;
            if n == at {
                mark(&mut c);
            }
            step(&mut c)
        });
        if before_its_step {
            out.unwrap();
        } else {
            assert!(out.unwrap_err().to_string().contains("cleaned up meanwhile"));
            assert!(c.get("film").is_err(), "a file with parts that go");
            take_reader("film", &data[..], &mut |step: &mut TakeStep<'_>| step(&mut c)).unwrap();
        }
        assert_eq!(c.get("film").unwrap(), data);
        let v = c.resolve("film").unwrap().content;
        for r in c.cat.manifests.get(&v).unwrap().iter() {
            assert!(!c.cat.condemned.contains_key(&c.cat.chunks.get(&r.id).unwrap().bundle), "it relies on what goes");
        }
    }
}

// A save of the same name made while a file is taken in stays beside it
#[test]
fn a_save_made_while_a_file_is_taken_in_is_not_written_over() {
    use commonty_storage::client::{take_reader, TakeStep};
    let t = tempfile::TempDir::new().unwrap();
    let (mut c, _) = Client::init(&t.path().join("a"), "a").unwrap();
    let data = film(12 << 20);
    let mut steps = 0;
    take_reader("notes", &data[..], &mut |step: &mut TakeStep<'_>| {
        steps += 1;
        if steps == 3 {
            c.put("notes", b"typed meanwhile").unwrap();
        }
        step(&mut c)
    })
    .unwrap();
    let all: Vec<_> = c.list().into_iter().filter(|l| l.name.starts_with("notes")).map(|l| c.get(&l.name).unwrap()).collect();
    assert!(all.contains(&data) && all.contains(&b"typed meanwhile".to_vec()), "{} of the two", all.len());
}

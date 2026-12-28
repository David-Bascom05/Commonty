// Storage for device backups (docs/design/device-backups.md, Threats and
// Tests): records listed only once stored, read-back from the boxes,
// cleanup that keeps every backup's chunks, "Recently deleted", no rollback,
// nothing a box can open or read names from, dedup inside a space only, and
// the adaptive compression levels.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::client::{BackupId, Check, Client, SessionId, RECENTLY_DELETED, SESSION_LAPSE};
use commonty_storage::crypto::{self, choose_level, Adaptive, Compression};
use commonty_storage::keys::Keys;
use commonty_storage::stripe::piece_name;
use proptest::prelude::*;
use std::sync::Arc;
use tempfile::TempDir;

const DAY: u64 = 86_400;

struct World {
    _dir: TempDir,
    c: Client,
    boxes: Vec<Arc<MemStore>>,
    master: [u8; 32],
}

fn noise(len: usize, seed: u64) -> Vec<u8> {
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

// text-like bytes that compress several times over
fn text(len: usize, seed: u64) -> Vec<u8> {
    let words = ["disk ", "block ", "sector ", "partition ", "\n", "C:\\Windows\\", "0000 ", "ntfs "];
    let mut s = seed | 1;
    let mut out = Vec::with_capacity(len + 16);
    while out.len() < len {
        s ^= s << 13;
        s ^= s >> 7;
        s ^= s << 17;
        out.extend_from_slice(words[(s % words.len() as u64) as usize].as_bytes());
    }
    out.truncate(len);
    out
}

fn attach(c: &mut Client, boxes: &[Arc<MemStore>]) {
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("region{}", i % 3), &format!("home{i}"), &format!("box{i}"), b.clone());
    }
}

fn world() -> World {
    let dir = TempDir::new().unwrap();
    let (mut c, rk) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let master = *Keys::from_recovery(&rk).unwrap().master();
    c.clock = Some(1_000_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    attach(&mut c, &boxes);
    World { _dir: dir, c, boxes, master }
}

fn other_device(w: &World, name: &str) -> (TempDir, Client) {
    let dir = TempDir::new().unwrap();
    let mut c = Client::create(&dir.path().join("dev"), name, Keys::from_master(w.master)).unwrap();
    c.clock = w.c.clock;
    attach(&mut c, &w.boxes);
    (dir, c)
}

fn reopen(c: Client, boxes: &[Arc<MemStore>]) -> Client {
    let dir = c.dir().to_path_buf();
    let clock = c.clock;
    drop(c);
    let mut c = Client::open(&dir).unwrap();
    c.clock = clock;
    attach(&mut c, boxes);
    c
}

fn tick(c: &mut Client, secs: u64) {
    c.clock = Some(c.clock.unwrap() + secs);
}

// one backup of `parts`, committed: its id and every chunk it names
fn backup(c: &mut Client, device: &str, parts: &[Vec<u8>]) -> (BackupId, Vec<commonty_storage::catalog::ChunkRef>) {
    let s = c.backup_begin().unwrap();
    let mut refs = Vec::new();
    for p in parts {
        refs.extend(c.backup_put(s, &p[..], &Compression::Fixed(3)).unwrap());
    }
    let id = BackupId::new(device, c.now()).unwrap();
    c.backup_commit(s, &id, b"a snapshot record", &refs).unwrap();
    (id, refs)
}

fn pieces(w: &World) -> usize {
    w.boxes.iter().map(|b| b.list("pieces/").unwrap().len()).sum()
}

#[test]
fn backup_not_listed_until_stored() {
    let mut w = world();
    w.c.upload_elsewhere = true;
    let s = w.c.backup_begin().unwrap();
    let refs = w.c.backup_put(s, &noise(900_000, 1)[..], &Compression::Fixed(3)).unwrap();
    let id = BackupId::new("laptop", w.c.now()).unwrap();
    // the bundles are sealed on the device, not on the boxes: no backup
    let e = w.c.backup_commit(s, &id, b"rec", &refs).unwrap_err();
    assert!(matches!(e, commonty_storage::Error::NotUploaded(_)), "{e}");
    assert!(w.c.backup_list().is_empty());
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert!(phone.backup_list().is_empty());
    // a box that will not store: still nothing
    w.c.upload_elsewhere = false;
    for b in &w.boxes {
        b.fail_puts.store(true, std::sync::atomic::Ordering::SeqCst);
    }
    assert!(w.c.backup_commit(s, &id, b"rec", &refs).is_err());
    assert!(w.c.backup_list().is_empty());
    for b in &w.boxes {
        b.fail_puts.store(false, std::sync::atomic::Ordering::SeqCst);
    }
    // uploaded: now it counts, here and on the phone
    let rec = w.c.backup_commit(s, &id, b"rec", &refs).unwrap();
    assert_eq!(rec.chunks as usize, refs.len());
    assert_eq!(w.c.backup_list().len(), 1);
    assert!(w.c.backup_sessions().unwrap().is_empty());
    w.c.sync().unwrap();
    phone.sync().unwrap();
    assert_eq!(phone.backup_list()[0].id, id);
    assert_eq!(phone.backup_get(&id).unwrap().body, b"rec");
    // a chunk the upload did not pin is refused
    let s2 = w.c.backup_begin().unwrap();
    let id2 = BackupId::new("laptop", w.c.now() + 1).unwrap();
    assert!(w.c.backup_commit(s2, &id2, b"rec", &refs).is_err());
}

#[test]
fn readback_detects_missing_piece() {
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(700_000, 2), text(500_000, 3)]);
    let r = w.c.backup_verify(&refs);
    assert!(r.all_ok() && r.bad_pieces.is_empty(), "{:?}", r.chunks);
    assert!(r.bytes_read > 0);
    let loc = w.c.cat.chunks[&refs[0].id];
    let st = w.c.cat.bundles[&loc.bundle].stripe.clone().unwrap();
    assert_eq!((st.k, st.m), (2, 1));
    let name = |i: u32| piece_name(&st.bundle, st.k, st.m, i);
    // one piece gone: every chunk still decodes, and the piece is named
    for b in &w.boxes {
        b.delete(&name(0)).unwrap();
    }
    let r = w.c.backup_verify(&refs);
    assert!(r.all_ok());
    assert_eq!(r.bad_pieces, vec![(st.bundle, 0)]);
    // a second piece altered: the bundle cannot be made whole, and the
    // device's own cached copy does not answer for the boxes
    for b in &w.boxes {
        b.tamper(&name(1), 200);
    }
    let r = w.c.backup_verify(&refs);
    assert!(!r.all_ok());
    assert!(r.bad_pieces.contains(&(st.bundle, 1)));
    assert!(r.chunks.iter().filter(|(c, _)| w.c.cat.chunks[&c.id].bundle == st.bundle).all(|(_, c)| matches!(c, Check::Failed(_))));
    assert!(w.c.backup_get(&id).is_ok(), "the device's cache still reads");
}

#[test]
fn deleted_backup_restorable_for_30_days() {
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(800_000, 4)]);
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.backup_list().len(), 1);
    assert!(w.c.backup_delete(&id, "laptop").is_err(), "needs the name typed again");
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    assert!(w.c.backup_list().is_empty());
    assert_eq!(w.c.backup_deleted()[0].id, id);
    // the deletion syncs: the phone does not bring it back
    w.c.sync().unwrap();
    phone.sync().unwrap();
    assert!(phone.backup_list().is_empty());
    w.c.sync().unwrap();
    assert!(w.c.backup_list().is_empty());
    let before = pieces(&w);
    tick(&mut w.c, 29 * DAY);
    tick(&mut phone, 29 * DAY);
    phone.sync().unwrap();
    w.c.gc().unwrap();
    assert_eq!(pieces(&w), before);
    assert!(w.c.backup_verify(&refs).all_ok());
    w.c.backup_undelete(&id).unwrap();
    assert_eq!(w.c.backup_list()[0].id, id);
    assert_eq!(w.c.backup_get(&id).unwrap().body, b"a snapshot record");
    // deleted again, and left past the 30 days: gone, its pieces freed
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    // a month in which this device never looked is not a month it saw go by
    tick(&mut w.c, RECENTLY_DELETED + 1);
    tick(&mut phone, RECENTLY_DELETED + 1);
    w.c.gc().unwrap();
    assert!(w.c.backup_verify(&refs).all_ok());
    for _ in 0..31 {
        tick(&mut w.c, DAY);
        w.c.sync().unwrap();
    }
    assert!(w.c.backup_undelete(&id).is_ok(), "there as long as it is listed");
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    for _ in 0..33 {
        tick(&mut w.c, DAY);
        w.c.sync().unwrap();
    }
    // the mark reaches the phone at the laptop's next sync, its answer at the one after
    for _ in 0..3 {
        phone.sync().unwrap();
        w.c.gc().unwrap();
    }
    assert!(w.c.backup_undelete(&id).is_err());
    assert!(w.c.backup_deleted().is_empty());
    assert!(pieces(&w) < before, "{} {before}", pieces(&w));
    assert!(!w.c.backup_verify(&refs).all_ok());
}

#[test]
fn backup_list_never_rolls_back() {
    let mut w = world();
    let (first, _) = backup(&mut w.c, "laptop", &[noise(400_000, 5)]);
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.backup_list().len(), 1);
    let old: Vec<Vec<(String, Vec<u8>)>> = w
        .boxes
        .iter()
        .map(|b| b.list("index/").unwrap().into_iter().map(|n| (n.clone(), b.get(&n).unwrap())).collect())
        .collect();
    tick(&mut w.c, 3600);
    let (second, _) = backup(&mut w.c, "laptop", &[noise(400_000, 6)]);
    w.c.backup_delete(&first, &first.to_string()).unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    let ids = |c: &Client| c.backup_list().into_iter().map(|e| e.id).collect::<Vec<_>>();
    assert_eq!(ids(&phone), vec![second.clone()]);
    // every box serves the laptop's catalog as it was before
    for (b, old) in w.boxes.iter().zip(&old) {
        for n in b.list("index/").unwrap() {
            b.delete(&n).unwrap();
        }
        for (n, bytes) in old {
            b.put(n, bytes).unwrap();
        }
    }
    phone.sync().unwrap();
    assert_eq!(ids(&phone), vec![second.clone()]);
    let phone = reopen(phone, &w.boxes);
    assert_eq!(ids(&phone), vec![second]);
    assert_eq!(phone.backup_deleted()[0].id, first);
}

// every byte string of `needles` absent from every object on every box
fn assert_no_needle(boxes: &[Arc<MemStore>], needles: &[&[u8]]) {
    for b in boxes {
        for name in b.list("").unwrap() {
            let blob = b.get(&name).unwrap();
            for n in needles {
                assert!(!name.as_bytes().windows(n.len()).any(|x| x == *n), "{name}");
                assert!(!blob.windows(n.len()).any(|x| x == *n), "{name} holds {:?}", String::from_utf8_lossy(n));
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 6, ..ProptestConfig::default() })]

    #[test]
    fn backup_objects_open_with_no_box_key(seed in any::<u64>(), len in 300_000usize..900_000) {
        let mut w = world();
        let data = text(len, seed);
        let body = format!("tree: Users/ann/secret-{seed}.txt").into_bytes();
        let s = w.c.backup_begin().unwrap();
        let refs = w.c.backup_put(s, &data[..], &Compression::Fixed(9)).unwrap();
        let id = BackupId::new("ann-laptop", w.c.now()).unwrap();
        w.c.backup_commit(s, &id, &body, &refs).unwrap();
        w.c.sync().unwrap();
        // the keys a box could hold: its own, and another member's whole ring
        let other = world();
        let gk = other.c.ring().current().1;
        let keys: Vec<[u8; 32]> = vec![crypto::random_bytes().unwrap(), gk.naming, gk.data, gk.index];
        for b in &w.boxes {
            for name in b.list("").unwrap() {
                let blob = b.get(&name).unwrap();
                for k in &keys {
                    prop_assert!(crypto::open(k, name.as_bytes(), &blob).is_err(), "{}", name);
                }
            }
        }
        // the sealed chunks inside the bundles open with none of them
        for r in &refs {
            let loc = w.c.cat.chunks[&r.id];
            let st = w.c.cat.bundles[&loc.bundle].stripe.clone().unwrap();
            let bundle = w.c.fetch_bundle(&st).unwrap();
            let sealed = &bundle[loc.offset as usize..(loc.offset + loc.sealed as u64) as usize];
            for k in &keys {
                for naming in &keys {
                    let mut out = vec![0u8; r.len as usize];
                    prop_assert!(crypto::open_chunk(k, naming, &r.id, &mut sealed.to_vec(), &mut out).is_err());
                }
            }
        }
        assert_no_needle(&w.boxes, &[&body[6..], &data[1000..1064], b"ann-laptop"]);
    }
}

#[test]
fn box_view_has_no_names() {
    let mut w = world();
    let names = ["Documents/taxes-2026.pdf", "Pictures/wedding/IMG_0042.JPG", "Davids-ThinkPad", "/home/david/.ssh"];
    let body = names.join("\n").into_bytes();
    let files = [noise(600_000, 7), text(300_000, 8)];
    let s = w.c.backup_begin().unwrap();
    let mut refs = Vec::new();
    for f in &files {
        refs.extend(w.c.backup_put(s, &f[..], &Compression::Fixed(3)).unwrap());
    }
    let id = BackupId::new("Davids-ThinkPad", w.c.now()).unwrap();
    w.c.backup_commit(s, &id, &body, &refs).unwrap();
    w.c.sync().unwrap();
    let needles: Vec<&[u8]> = names.iter().map(|n| n.as_bytes()).chain([&b".commonty/backups"[..], b"backups"]).collect();
    assert_no_needle(&w.boxes, &needles);
    // no object as long as a chunk, plain or sealed
    let mut sizes: Vec<usize> = Vec::new();
    for r in &refs {
        sizes.push(r.len as usize);
        sizes.push(w.c.cat.chunks[&r.id].sealed as usize);
    }
    for b in &w.boxes {
        for name in b.list("").unwrap() {
            let len = b.get(&name).unwrap().len();
            assert!(!sizes.contains(&len), "{name} is {len} bytes");
        }
    }
}

#[test]
fn dedup_never_crosses_spaces() {
    let mut ann = world();
    let mut bob = world();
    let file = noise(1_500_000, 9);
    let (_, a) = backup(&mut ann.c, "pc", std::slice::from_ref(&file));
    let (_, b) = backup(&mut bob.c, "pc", std::slice::from_ref(&file));
    ann.c.sync().unwrap();
    bob.c.sync().unwrap();
    // the same bytes, cut the same way, named apart
    assert_eq!(a.iter().map(|r| r.len).collect::<Vec<_>>(), b.iter().map(|r| r.len).collect::<Vec<_>>());
    assert!(a.iter().all(|r| !b.iter().any(|s| s.id == r.id)));
    assert!(ann.c.cat.chunks.keys().all(|k| !bob.c.cat.chunks.contains_key(k)));
    let objects = |w: &World| {
        let mut v = Vec::new();
        for s in &w.boxes {
            for n in s.list("").unwrap() {
                v.push((n.clone(), s.get(&n).unwrap()));
            }
        }
        v
    };
    let (oa, ob) = (objects(&ann), objects(&bob));
    for (n, x) in &oa {
        for (m, y) in &ob {
            // a catalog's mark is one fixed byte in every space
            assert!(x != y || x.len() < 32, "{n} and {m} are equal");
            if n.starts_with("pieces/") || n.starts_with("stripes/") {
                assert_ne!(n, m);
            }
        }
    }
    // and a second backup in the same space stores nothing new for the file
    let before = ann.c.cat.chunks.len();
    backup(&mut ann.c, "phone", &[file]);
    assert!(ann.c.cat.chunks.len() <= before + 2, "only the record and list are new");
}

// Random sequences of backups, deletions, thinning, uploads in flight,
// crashes, the clock moving and cleanup on either device: after every step,
// every chunk of every listed or recently deleted backup and of every upload
// in flight reads back from the boxes.
#[derive(Clone, Debug)]
enum Op {
    Backup(Vec<usize>),
    Start(Vec<usize>),
    Finish,
    Abort,
    Delete(usize),
    Thin,
    Undelete(usize),
    Crash,
    Days(u64),
    Gc,
    PhoneGc,
    Sync,
    PhoneDelete(usize),
    // the phone's clock set to so many days before or after the true time
    PhoneClock(i64),
}

fn op() -> impl Strategy<Value = Op> {
    let parts = proptest::collection::vec(0usize..6, 1..3);
    prop_oneof![
        3 => parts.clone().prop_map(Op::Backup),
        2 => parts.prop_map(Op::Start),
        1 => Just(Op::Finish),
        1 => Just(Op::Abort),
        2 => (0usize..8).prop_map(Op::Delete),
        1 => Just(Op::Thin),
        1 => (0usize..8).prop_map(Op::Undelete),
        1 => Just(Op::Crash),
        1 => (1u64..20).prop_map(Op::Days),
        3 => Just(Op::Gc),
        2 => Just(Op::PhoneGc),
        1 => Just(Op::Sync),
        2 => (0usize..8).prop_map(Op::PhoneDelete),
        1 => (-3000i64..60).prop_map(Op::PhoneClock),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    #[test]
    fn cleanup_keeps_chunks_of_every_backup(ops in proptest::collection::vec(op(), 4..14)) {
        let pool: Vec<Vec<u8>> = (0..6).map(|i| if i % 2 == 0 { noise(300_000, 100 + i) } else { text(300_000, 100 + i) }).collect();
        let mut w = world();
        let (_d, mut phone) = other_device(&w, "phone");
        phone.sync().unwrap();
        let mut c = w.c;
        let mut inflight: Option<(SessionId, Vec<commonty_storage::catalog::ChunkRef>)> = None;
        // when each backup was last deleted, by the laptop's clock, which is
        // right here; the phone's is put right once at most
        let mut deleted: std::collections::BTreeMap<BackupId, u64> = Default::default();
        let mut set = 0;
        for op in ops {
            match op {
                Op::Backup(parts) => {
                    let parts: Vec<Vec<u8>> = parts.iter().map(|i| pool[*i].clone()).collect();
                    tick(&mut c, 60);
                    backup(&mut c, "laptop", &parts);
                }
                Op::Start(parts) => {
                    if inflight.is_none() {
                        let s = c.backup_begin().unwrap();
                        let mut refs = Vec::new();
                        for i in parts {
                            refs.extend(c.backup_put(s, &pool[i][..], &Compression::Fixed(3)).unwrap());
                        }
                        // uploaded, not committed: only the session holds them
                        c.flush().unwrap();
                        inflight = Some((s, refs));
                    }
                }
                Op::Finish => {
                    if let Some((s, refs)) = inflight.take() {
                        tick(&mut c, 60);
                        let id = BackupId::new("laptop", c.now()).unwrap();
                        c.backup_resume(s).unwrap();
                        c.backup_commit(s, &id, b"r", &refs).unwrap();
                    }
                }
                Op::Abort => {
                    if let Some((s, _)) = inflight.take() {
                        c.backup_abort(s).unwrap();
                    }
                }
                Op::Delete(i) => {
                    let l = c.backup_list();
                    if !l.is_empty() {
                        let id = l[i % l.len()].id.clone();
                        c.backup_delete(&id, &id.to_string()).unwrap();
                        deleted.insert(id, c.now());
                    }
                }
                Op::PhoneDelete(i) => {
                    c.sync().unwrap();
                    phone.sync().unwrap();
                    let l = phone.backup_list();
                    if !l.is_empty() {
                        let id = l[i % l.len()].id.clone();
                        phone.backup_delete(&id, &id.to_string()).unwrap();
                        phone.sync().unwrap();
                        c.sync().unwrap();
                        deleted.insert(id, c.now());
                    }
                }
                Op::PhoneClock(days) => {
                    if set < 2 {
                        set += 1;
                        phone.clock = Some((c.now() as i64 + if set == 1 { days * DAY as i64 } else { 0 }) as u64);
                    }
                }
                Op::Thin => {
                    // retention removes the oldest but the newest
                    let l = c.backup_list();
                    if l.len() > 1 {
                        let id = l[l.len() - 1].id.clone();
                        c.backup_delete(&id, &id.to_string()).unwrap();
                        deleted.insert(id, c.now());
                    }
                }
                Op::Undelete(i) => {
                    let l = c.backup_deleted();
                    if !l.is_empty() {
                        let id = l[i % l.len()].id.clone();
                        c.backup_undelete(&id).unwrap();
                        deleted.remove(&id);
                    }
                }
                Op::Crash => {
                    c = reopen(c, &w.boxes);
                    if let Some((s, _)) = &inflight {
                        prop_assert!(c.backup_sessions().unwrap().iter().any(|x| x.id == *s));
                    }
                }
                Op::Days(n) => {
                    tick(&mut c, n * DAY);
                    tick(&mut phone, n * DAY);
                    // an upload in flight is touched as it goes
                    if let Some((s, _)) = &inflight {
                        if n * DAY < SESSION_LAPSE {
                            c.backup_resume(*s).unwrap();
                        }
                    }
                }
                Op::Gc => {
                    c.gc().unwrap();
                }
                Op::PhoneGc => {
                    phone.gc().unwrap();
                }
                Op::Sync => {
                    c.sync().unwrap();
                    phone.sync().unwrap();
                }
            }
            if let Some((s, refs)) = &inflight {
                if !c.backup_sessions().unwrap().iter().any(|x| x.id == *s && x.touched + SESSION_LAPSE > c.now()) {
                    inflight = None;
                } else {
                    let r = c.backup_verify(refs);
                    prop_assert!(r.all_ok(), "upload in flight lost {:?}", r.failed());
                }
            }
            let here: Vec<BackupId> = c.backup_list().into_iter().chain(c.backup_deleted()).map(|e| e.id).collect();
            for (id, at) in &deleted {
                prop_assert!(c.now() >= at + RECENTLY_DELETED || here.contains(id), "{id} let go after {} days", (c.now() - at) / DAY);
            }
            for e in c.backup_list().into_iter().chain(c.backup_deleted()) {
                let refs = c.backup_chunks(&e.id).unwrap();
                let r = c.backup_verify(&refs);
                prop_assert!(r.all_ok(), "{} lost {:?}", e.id, r.failed());
            }
        }
        w.c = c;
    }
}

#[test]
fn every_chunk_decodes_bit_exact_at_every_level() {
    let key = [3u8; 32];
    let naming = [9u8; 32];
    let mut mixed = noise(200_000, 11);
    mixed.extend(text(200_000, 12));
    mixed.extend(vec![0u8; 100_000]);
    for data in [text(256 * 1024, 10), mixed, vec![7u8; 300_000], noise(100_000, 13), Vec::new(), vec![1]] {
        let id = crypto::chunk_id(&naming, &data);
        for level in 1..=19 {
            let sealed = crypto::seal_chunk_with(&key, &id, &data, &Compression::Fixed(level)).unwrap();
            let mut out = vec![0u8; data.len()];
            crypto::open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut out).unwrap();
            assert_eq!(out, data, "level {level}");
        }
        // and today's default for files, unchanged
        let sealed = crypto::seal_chunk(&key, &id, &data).unwrap();
        let mut out = vec![0u8; data.len()];
        crypto::open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut out).unwrap();
        assert_eq!(out, data);
    }
}

#[test]
fn adaptive_level_never_changes_what_decodes() {
    let rates = Adaptive::new(1, 1).rates();
    // a slow upload gets the strongest level, a fast one the lightest
    assert_eq!(choose_level(&rates, 7, 2_000_000), 19);
    assert_eq!(choose_level(&rates, 7, 50_000_000_000), 3);
    let mid = choose_level(&rates, 8, 110_000_000);
    assert!((9..=17).contains(&mid), "{mid}");
    let a = Adaptive::new(5_000_000, 4);
    let key = [5u8; 32];
    let naming = [6u8; 32];
    let data = text(400_000, 14);
    let id = crypto::chunk_id(&naming, &data);
    let mut bodies = Vec::new();
    for rate in [1_000, 5_000_000, 200_000_000, u64::MAX] {
        a.set_upload_rate(rate);
        let how = Compression::Adaptive(a.clone());
        let sealed = crypto::seal_chunk_with(&key, &id, &data, &how).unwrap();
        let mut out = vec![0u8; data.len()];
        crypto::open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut out).unwrap();
        assert_eq!(out, data);
        bodies.push(sealed.len());
    }
    assert!(bodies[0] <= bodies[3], "{bodies:?}");
    // through the client: the same chunks, whatever the level
    let mut w = world();
    let s = w.c.backup_begin().unwrap();
    a.set_upload_rate(1_000);
    let slow = w.c.backup_put(s, &data[..], &Compression::Adaptive(a.clone())).unwrap();
    let id = BackupId::new("pc", w.c.now()).unwrap();
    w.c.backup_commit(s, &id, b"", &slow).unwrap();
    let mut back = Vec::new();
    for r in &slow {
        back.extend(w.c.read_chunk(r).unwrap());
    }
    assert_eq!(back, data);
    let s = w.c.backup_begin().unwrap();
    a.set_upload_rate(u64::MAX);
    let fast = w.c.backup_put(s, &data[..], &Compression::Adaptive(a)).unwrap();
    assert_eq!(slow, fast);
    w.c.backup_abort(s).unwrap();
}

#[test]
fn incompressible_chunks_stored_raw() {
    let key = [5u8; 32];
    let id = [8u8; 32];
    // random, and random with 1% zeros: under 2% saved either way
    let mut nearly = noise(500_000, 15);
    for i in (0..nearly.len()).step_by(100) {
        nearly[i] = 0;
    }
    for data in [noise(500_000, 16), nearly] {
        for how in [Compression::Fixed(19), Compression::Adaptive(Adaptive::new(1_000, 2))] {
            assert!(crypto::compressed(&data, &how).is_none());
            let sealed = crypto::seal_chunk_with(&key, &id, &data, &how).unwrap();
            assert_eq!(sealed.len(), crypto::padded_len(data.len()) + crypto::OVERHEAD);
        }
    }
    // and stored that way through a backup
    let mut w = world();
    let s = w.c.backup_begin().unwrap();
    let refs = w.c.backup_put(s, &noise(700_000, 17)[..], &Compression::Fixed(19)).unwrap();
    for r in &refs {
        assert_eq!(w.c.cat.chunks[&r.id].sealed as usize, crypto::padded_len(r.len as usize) + crypto::OVERHEAD);
    }
    let text = text(700_000, 18);
    let refs = w.c.backup_put(s, &text[..], &Compression::Fixed(19)).unwrap();
    for r in &refs {
        assert!((w.c.cat.chunks[&r.id].sealed as u64) < r.len / 2);
    }
}

#[test]
fn an_upload_survives_a_crash_and_another_devices_cleanup() {
    let mut w = world();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    let s = w.c.backup_begin().unwrap();
    let first = w.c.backup_put(s, &noise(900_000, 19)[..], &Compression::Fixed(3)).unwrap();
    w.c.flush().unwrap();
    w.c.sync().unwrap();
    // the phone's cleanup sees bundles nothing names and marks them; the
    // laptop never acknowledges while its upload holds them
    for _ in 0..3 {
        phone.sync().unwrap();
        phone.gc().unwrap();
        w.c.sync().unwrap();
    }
    assert!(w.c.backup_verify(&first).all_ok());
    // a crash, and hours later the upload goes on
    let mut c = reopen(w.c, &w.boxes);
    tick(&mut c, 5 * 3600);
    assert_eq!(c.backup_sessions().unwrap()[0].id, s);
    c.backup_resume(s).unwrap();
    let second = c.backup_put(s, &text(500_000, 20)[..], &Compression::Fixed(3)).unwrap();
    c.backup_checkpoint(s).unwrap();
    c.sync().unwrap();
    for _ in 0..2 {
        phone.sync().unwrap();
        phone.gc().unwrap();
        c.sync().unwrap();
    }
    let all: Vec<_> = first.iter().chain(&second).copied().collect();
    assert!(c.backup_verify(&all).all_ok());
    let id = BackupId::new("laptop", c.now()).unwrap();
    c.backup_commit(s, &id, b"r", &all).unwrap();
    c.sync().unwrap();
    phone.sync().unwrap();
    phone.gc().unwrap();
    assert!(c.backup_verify(&all).all_ok());
    // a session left alone past SESSION_LAPSE stops holding anything
    let s = c.backup_begin().unwrap();
    tick(&mut c, SESSION_LAPSE + 1);
    assert!(c.backup_resume(s).is_err());
    c.gc().unwrap();
    assert!(c.backup_sessions().unwrap().is_empty());
}

#[test]
fn backup_size_and_estimate() {
    let mut w = world();
    let shared = noise(600_000, 21);
    let (a, _) = backup(&mut w.c, "pc", &[shared.clone(), noise(600_000, 22)]);
    tick(&mut w.c, 10);
    let (b, _) = backup(&mut w.c, "pc", &[shared]);
    let sa = w.c.backup_size(&a).unwrap();
    let sb = w.c.backup_size(&b).unwrap();
    assert_eq!(sa.plain, 1_200_000);
    assert!(sa.on_boxes >= sa.sealed * 3 / 2 - 1);
    // what only `a` names is freed by deleting it; `b` shares all of its own
    assert!(sa.freed > 0 && sa.freed < sa.on_boxes);
    assert_eq!(sb.freed, 0);
    let e = w.c.backup_estimate(10_000_000, &noise(2_000_000, 23), &Compression::Fixed(3));
    assert!(e.stored >= 10_000_000 && e.on_boxes >= e.stored * 3 / 2);
    let e = w.c.backup_estimate(10_000_000, &text(2_000_000, 24), &Compression::Fixed(3));
    assert!(e.stored < 5_000_000);
}

// a commit that finds its last pieces in an open bundle closes the bundle and
// tells the sender, so a backup never waits for the clock sync to start it
#[test]
fn commit_hands_its_last_bundle_to_the_sender() {
    let mut w = world();
    w.c.upload_elsewhere = true;
    let before = w.c.writes().now().count;
    let s = w.c.backup_begin().unwrap();
    // small enough to sit in an open bundle
    let refs = w.c.backup_put(s, &noise(40_000, 9)[..], &Compression::Fixed(3)).unwrap();
    let id = BackupId::new("laptop", w.c.now()).unwrap();
    let e = w.c.backup_commit(s, &id, b"rec", &refs).unwrap_err();
    assert!(matches!(e, commonty_storage::Error::NotUploaded(_)), "{e}");
    assert!(w.c.writes().now().count > before, "the sender was not told");
    assert!(w.c.unsent());
    // what the sender does next (no sync called): it takes the sealed bundle up
    w.c.upload_elsewhere = false;
    w.c.backup_commit(s, &id, b"rec", &refs).unwrap();
    assert_eq!(w.c.backup_list().len(), 1);
}

// a shared file is written only over the version that was read
#[test]
fn a_file_is_written_only_over_the_version_that_was_read() {
    let mut w = world();
    assert!(matches!(w.c.get_versioned("shared/f"), Err(commonty_storage::Error::NotFound(_))));
    w.c.put_over("shared/f", b"one", None, &[]).unwrap();
    let (bytes, v1) = w.c.get_versioned("shared/f").unwrap();
    assert_eq!(bytes, b"one");
    // a new file cannot be written over nothing once it exists
    assert!(w.c.put_over("shared/f", b"x", None, &[]).is_err());
    w.c.put_over("shared/f", b"two", Some(v1), &[]).unwrap();
    // the version read first is out of date now
    assert!(w.c.put_over("shared/f", b"three", Some(v1), &[]).is_err());
    assert_eq!(w.c.get("shared/f").unwrap(), b"two");
}

// A session folder that cannot be read is an error, never "no sessions": cleanup
// would otherwise free the chunks of an upload that is still going.
#[test]
fn an_unreadable_session_folder_is_an_error_not_no_sessions() {
    let mut w = world();
    let s = w.c.backup_begin().unwrap();
    assert_eq!(w.c.backup_sessions().unwrap().len(), 1);
    // a folder that is not there yet is no sessions
    let dir = w._dir.path().join("dev").join("backup-sessions");
    let held = w._dir.path().join("held");
    std::fs::rename(&dir, &held).unwrap();
    assert!(w.c.backup_sessions().unwrap().is_empty());
    // something that is not a folder where it should be: the answer is an error
    std::fs::write(&dir, b"not a folder").unwrap();
    assert!(w.c.backup_sessions().is_err());
    assert!(w.c.gc().is_err(), "expiry must not go on without knowing the sessions");
    std::fs::remove_file(&dir).unwrap();
    std::fs::rename(&held, &dir).unwrap();
    assert_eq!(w.c.backup_sessions().unwrap()[0].id, s);
}

fn session_file(c: &Client) -> std::path::PathBuf {
    let dir = c.dir().join("backup-sessions");
    std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).find(|p| p.file_name().unwrap().len() == 32).unwrap()
}

// A crash part way through noting an upload's chunks leaves a torn note: the
// notes after it count all the same, at every length it can be torn to
#[test]
fn a_note_torn_by_a_crash_hides_none_after_it() {
    for torn in [1, 8, 39, 40, 47, 60] {
        let mut w = world();
        let s = w.c.backup_begin().unwrap();
        w.c.backup_put(s, &noise(600_000, 1)[..], &Compression::Fixed(3)).unwrap();
        let file = session_file(&w.c);
        let whole = std::fs::read(&file).unwrap();
        w.c.backup_put(s, &noise(300_000, 2)[..], &Compression::Fixed(3)).unwrap();
        let more = std::fs::read(&file).unwrap();
        std::fs::write(&file, &more[..whole.len() + torn]).unwrap();
        let mut c = reopen(w.c, &w.boxes);
        let before = c.backup_resume(s).unwrap().chunks;
        let refs = c.backup_put(s, &noise(3_000_000, 3)[..], &Compression::Fixed(3)).unwrap();
        assert_eq!(c.backup_sessions().unwrap()[0].chunks, before + refs.len());
        c.sync().unwrap();
        for _ in 0..2 {
            c.gc().unwrap();
        }
        assert!(c.backup_verify(&refs).all_ok(), "torn at {torn}: cleanup took what the upload holds");
        let id = BackupId::new("laptop", c.now()).unwrap();
        c.backup_commit(s, &id, b"r", &refs).unwrap();
    }
}

// Damage in the middle is not a torn end: what follows cannot be known, so
// cleanup frees nothing until the upload is given up
#[test]
fn a_damaged_note_stops_cleanup_and_can_be_given_up() {
    let mut w = world();
    let s = w.c.backup_begin().unwrap();
    for i in 0..3 {
        w.c.backup_put(s, &noise(600_000, i)[..], &Compression::Fixed(3)).unwrap();
    }
    w.c.flush().unwrap();
    let before = pieces(&w);
    let file = session_file(&w.c);
    let mut b = std::fs::read(&file).unwrap();
    b[16 + 45] ^= 1;
    std::fs::write(&file, &b).unwrap();
    assert!(w.c.gc().is_err());
    assert_eq!(pieces(&w), before);
    w.c.backup_abort(s).unwrap();
    w.c.gc().unwrap();
    assert!(pieces(&w) < before);
}

// The 30 days are those the cleaning device saw go by, not what the clock of
// the device that deleted makes of them
#[test]
fn a_clock_that_is_wrong_lets_no_deleted_backup_go_early() {
    // the phone's clock is 40 days behind when it deletes
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(900_000, 5)]);
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    phone.clock = Some(w.c.now() - 40 * DAY);
    phone.backup_delete(&id, &id.to_string()).unwrap();
    phone.sync().unwrap();
    // and it is put right after: one step, not 40 days
    phone.clock = w.c.clock;
    for day in 0..29 {
        for d in [&mut w.c, &mut phone] {
            d.gc().unwrap();
            tick(d, DAY);
        }
        assert_eq!(w.c.backup_deleted().len(), 1, "gone after {day} days");
    }
    assert!(w.c.backup_verify(&refs).all_ok());
    w.c.backup_undelete(&id).unwrap();
    w.c.sync().unwrap();
    phone.sync().unwrap();
    assert_eq!((w.c.backup_list().len(), phone.backup_list().len()), (1, 1));
    // deleted again, it is counted anew, and does go in the end
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    for _ in 0..37 {
        for d in [&mut w.c, &mut phone] {
            d.gc().unwrap();
            tick(d, DAY);
        }
    }
    assert!(w.c.backup_deleted().is_empty() && w.c.backup_verify(&refs).failed().len() == refs.len());
}

// Nor before 30 days past the date the deletion carries, when that lies ahead
#[test]
fn a_deletion_dated_ahead_stays_until_its_date_has_passed() {
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(900_000, 8)]);
    w.c.clock = Some(w.c.now() + 60 * DAY);
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    w.c.clock = Some(w.c.now() - 60 * DAY);
    for _ in 0..89 {
        w.c.gc().unwrap();
        tick(&mut w.c, DAY);
    }
    assert_eq!(w.c.backup_deleted().len(), 1);
    assert!(w.c.backup_verify(&refs).all_ok());
    for _ in 0..3 {
        tick(&mut w.c, DAY);
        w.c.gc().unwrap();
    }
    assert!(w.c.backup_deleted().is_empty());
}

// Nor while a box is away: it may be the one that holds the news that another
// device put the backup back
#[test]
fn a_deleted_backup_stays_until_every_box_was_heard() {
    let mut w = world();
    let (id, _) = backup(&mut w.c, "laptop", &[noise(900_000, 9)]);
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    let away = |w: &World, yes| w.boxes[0].offline.store(yes, std::sync::atomic::Ordering::SeqCst);
    away(&w, true);
    for _ in 0..40 {
        let _ = w.c.gc();
        tick(&mut w.c, DAY);
    }
    assert_eq!(w.c.backup_deleted().len(), 1);
    away(&w, false);
    w.c.gc().unwrap();
    assert!(w.c.backup_deleted().is_empty());
}

// A box that does not answer makes no backup damaged
#[test]
fn a_box_that_is_away_is_not_a_missing_piece() {
    use std::sync::atomic::Ordering::SeqCst;
    let mut w = world();
    let (_, refs) = backup(&mut w.c, "laptop", &[noise(700_000, 10)]);
    for b in &w.boxes {
        b.offline.store(true, SeqCst);
    }
    let r = w.c.backup_verify(&refs);
    assert!(!r.all_ok() && r.failed().is_empty() && r.bad_pieces.is_empty());
    assert_eq!(r.unknown().len(), refs.len());
    for b in &w.boxes {
        b.offline.store(false, SeqCst);
    }
    assert!(w.c.backup_verify(&refs).all_ok());
    // one that answers without it is
    for b in &w.boxes {
        b.wipe();
    }
    let r = w.c.backup_verify(&refs);
    assert!(r.unknown().is_empty());
    assert_eq!(r.failed().len(), refs.len());
}

// a box that lost its pieces, and says so
fn harm(b: &MemStore) {
    for n in b.list("pieces/").unwrap() {
        b.delete(&n).unwrap();
    }
}

// as after the cache made room
fn empty_cache(c: &Client) {
    for f in std::fs::read_dir(c.dir().join("cache")).unwrap() {
        std::fs::remove_file(f.unwrap().path()).unwrap();
    }
}

// A chunk no box has whole any more is sent again by whoever still has its
// bytes, and the backup that lost it is whole again, on every device
#[test]
fn a_lost_chunk_is_sent_again_with_the_next_backup() {
    let mut w = world();
    let part = noise(900_000, 11);
    let (_, refs) = backup(&mut w.c, "laptop", std::slice::from_ref(&part));
    w.c.sync().unwrap();
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    empty_cache(&w.c);
    // one box lost each piece it had: enough are left, so nothing is lost
    harm(&w.boxes[0]);
    assert_eq!(w.c.backup_lost(&refs).unwrap(), 0);
    // a second one, while the third is away: nothing is known, nothing is marked
    let away = |w: &World, yes| w.boxes[2].offline.store(yes, std::sync::atomic::Ordering::SeqCst);
    away(&w, true);
    assert_eq!(w.c.backup_lost(&refs).unwrap(), 0);
    away(&w, false);
    harm(&w.boxes[1]);
    assert!(w.c.backup_lost(&refs).unwrap() > 0);
    assert_eq!(w.c.backup_lost(&refs).unwrap(), 0, "once");

    // the next backup may not go by it, and sends the bytes again
    let s = w.c.backup_begin().unwrap();
    assert!(w.c.backup_pin(s, &refs).unwrap().iter().all(|k| !k));
    w.c.backup_abort(s).unwrap();
    tick(&mut w.c, 10);
    let (_, again) = backup(&mut w.c, "laptop", std::slice::from_ref(&part));
    assert_eq!(again, refs);
    // the other device goes by the new ones too, through cleanups on both
    for _ in 0..3 {
        w.c.gc().unwrap();
        phone.sync().unwrap();
        for c in [&w.c, &phone] {
            assert!(c.backup_verify(&refs).all_ok());
        }
    }
}

// The device that finds it out still has a copy: all that sat there goes up
// again, the backup's own list too, and cleanup takes the bad ones
#[test]
fn what_is_lost_on_the_boxes_and_still_here_goes_up_again() {
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(900_000, 13)]);
    w.c.sync().unwrap();
    let old: std::collections::BTreeSet<_> = w.c.cat.bundles.keys().copied().collect();
    harm(&w.boxes[0]);
    harm(&w.boxes[1]);
    assert!(w.c.backup_lost(&refs).unwrap() > 0);
    w.c.sync().unwrap();
    assert!(w.c.backup_verify(&refs).all_ok());
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    assert_eq!(phone.backup_chunks(&id).unwrap().len(), refs.len());
    let lost: Vec<_> = refs.iter().map(|r| w.c.cat.chunks[&r.id].bundle).collect();
    assert!(lost.iter().all(|b| !old.contains(b)));
    for _ in 0..3 {
        w.c.gc().unwrap();
        phone.sync().unwrap();
    }
    assert!(phone.backup_verify(&refs).all_ok());
}

// The bytes are gone from the disk too: what is left stays where it is, also
// the good chunks that share the bundle, through any number of cleanups
#[test]
fn a_lost_bundle_stays_while_anything_names_it() {
    let mut w = world();
    let (_, refs) = backup(&mut w.c, "laptop", &[noise(900_000, 12)]);
    let bundle = w.c.cat.chunks[&refs[0].id].bundle;
    // its list and record are read from here, the rest is nowhere
    harm(&w.boxes[0]);
    harm(&w.boxes[1]);
    let before = pieces(&w);
    let cached = w.c.dir().join("cache").join(commonty_storage::stripe::hex(&bundle));
    let held = std::fs::read(&cached).unwrap();
    std::fs::remove_file(&cached).unwrap();
    assert!(w.c.backup_lost(&refs).unwrap() > 0);
    std::fs::write(&cached, held).unwrap();
    for _ in 0..4 {
        w.c.gc().unwrap();
    }
    assert!(w.c.cat.bundles.contains_key(&bundle));
    assert_eq!(pieces(&w), before);
}

// Whoever asks what is still used gets the backups too: re-encrypting moves
// their chunks with everything else
#[test]
fn re_encrypting_takes_the_backups_along() {
    let mut w = world();
    let (id, refs) = backup(&mut w.c, "laptop", &[noise(900_000, 6)]);
    let (_d, mut phone) = other_device(&w, "phone");
    phone.sync().unwrap();
    w.c.sync().unwrap();
    let gen = w.c.ring().current().0;
    w.c.revoke("phone").unwrap();
    assert!(w.c.ring().current().0 > gen);
    w.c.reencrypt().unwrap();
    for r in &refs {
        let bundle = w.c.cat.chunks[&r.id].bundle;
        assert!(w.c.cat.bundles[&bundle].gen > gen, "a chunk of the backup was left behind");
    }
    for _ in 0..2 {
        w.c.gc().unwrap();
    }
    assert!(w.c.backup_verify(&refs).all_ok());
    assert_eq!(w.c.backup_list()[0].id, id);
}

// A bundle marked lost is not left under the old keys while anything in it can
// still be read; what cannot be read keeps nothing else from moving
#[test]
fn re_encrypting_takes_what_can_be_read_of_a_lost_bundle() {
    for here in [true, false] {
        let mut w = world();
        let (_, refs) = backup(&mut w.c, "laptop", &[noise(3_000_000, 14)]);
        let (_d, mut phone) = other_device(&w, "phone");
        phone.sync().unwrap();
        w.c.sync().unwrap();
        let bundle = w.c.cat.chunks[&refs[0].id].bundle;
        harm(&w.boxes[0]);
        harm(&w.boxes[1]);
        // its own copy is away when it is marked, and back afterwards
        let cached = w.c.dir().join("cache").join(commonty_storage::stripe::hex(&bundle));
        let mut held = std::fs::read(&cached).unwrap();
        std::fs::remove_file(&cached).unwrap();
        assert!(w.c.backup_lost(&refs).unwrap() > 0);
        assert!(refs.iter().all(|r| w.c.cat.chunks[&r.id].bundle == bundle));
        if !here {
            // but for one chunk
            held[w.c.cat.chunks[&refs[0].id].offset as usize + 20] ^= 1;
        }
        std::fs::write(&cached, held).unwrap();
        // and something whole beside it
        tick(&mut w.c, 10);
        let (_, whole) = backup(&mut w.c, "laptop", &[noise(400_000, 15)]);
        w.c.sync().unwrap();
        let gen = w.c.ring().current().0;
        w.c.revoke("phone").unwrap();
        w.c.reencrypt().unwrap();
        let new = |w: &World, id: &[u8; 32]| w.c.cat.bundles[&w.c.cat.chunks[id].bundle].gen > gen;
        assert!(whole.iter().all(|r| new(&w, &r.id)), "what is whole moves in any case");
        assert!(refs.len() > 1 && refs[1..].iter().all(|r| new(&w, &r.id)), "what still opens");
        assert_eq!(new(&w, &refs[0].id), here);
        // what boxes that are away may still have is not passed over
        if !here {
            for b in &w.boxes[1..] {
                b.offline.store(true, std::sync::atomic::Ordering::SeqCst);
            }
            assert!(w.c.reencrypt().is_err());
        }
    }
}

// A save told as failed is not there: a backup, a deletion and an undeletion
#[test]
fn what_is_told_as_failed_did_not_happen() {
    let mut w = world();
    let (id, _) = backup(&mut w.c, "laptop", &[noise(300_000, 7)]);
    let full = |c: &mut Client| {
        let f = Arc::new(commonty_storage::boxes::Faults::default());
        f.full_after(0);
        c.faults = Some(f);
    };
    full(&mut w.c);
    assert!(w.c.backup_delete(&id, &id.to_string()).is_err());
    assert_eq!((w.c.backup_list().len(), w.c.backup_deleted().len()), (1, 0));
    w.c.faults = None;
    w.c.backup_delete(&id, &id.to_string()).unwrap();
    full(&mut w.c);
    assert!(w.c.backup_undelete(&id).is_err());
    assert_eq!((w.c.backup_list().len(), w.c.backup_deleted().len()), (0, 1));
}

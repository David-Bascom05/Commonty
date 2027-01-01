// Joining and retiring devices, repacking, stray pieces, the history alert,
// repair's budget and nearest-first reads.
use commonty_storage::boxes::{MemStore, PieceStore};
use commonty_storage::catalog::BoxRec;
use commonty_storage::client::{
    finish_join, request_join, Client, Ranker, HISTORY_ALERT_BYTES, HISTORY_ALERT_PERCENT,
};
use commonty_storage::keys::Keys;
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

fn boxes(n: usize) -> Vec<Arc<MemStore>> {
    (0..n).map(|_| Arc::new(MemStore::new(1 << 40))).collect()
}

// Imported writers require isolated retention authorities for new admission.
fn retaining_boxes(n: usize) -> Vec<Arc<MemStore>> {
    (0..n).map(|_| Arc::new(MemStore::retaining(1 << 40))).collect()
}

fn rec(i: usize) -> BoxRec {
    BoxRec {
        place: i as u64 + 1,
        path: format!("mem:{}", i + 1),
        region: format!("r{i}"),
        home: format!("h{i}"),
        name: format!("b{i}"),
    }
}

fn attach(c: &mut Client, bs: &[Arc<MemStore>]) {
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        c.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
}

fn laptop(dir: &TempDir, bs: &[Arc<MemStore>]) -> Client {
    let (mut c, _) = init_client(&dir.path().join("laptop"), "laptop");
    c.clock = Some(1_000_000);
    attach(&mut c, bs);
    c
}

fn reader(dir: &TempDir, keys: &Keys, bs: &[Arc<MemStore>], name: &str) -> Client {
    let mut r = Client::create(&dir.path().join(name), name, keys.clone()).unwrap();
    attach(&mut r, bs);
    r.sync().unwrap();
    r
}

fn pieces(bs: &[Arc<MemStore>]) -> usize {
    bs.iter().map(|b| b.list("pieces/").unwrap().len()).sum()
}

// 1: a new device joins without the master key ever typed on it
#[test]
fn a_new_device_is_approved_by_one_already_set_up() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let f = data(400_000, 1);
    a.put("doc", &f).unwrap();
    a.sync().unwrap();
    let phone_dir = dir.path().join("phone");
    let code = request_join(&phone_dir, "phone", bs[0].clone(), &rec(0)).unwrap();
    assert!(
        finish_join(&phone_dir, bs[0].clone()).is_err(),
        "joined before approval"
    );
    assert!(a.approve("000000-000000").is_err());
    let (name, fp_a) = a.approve(&code.to_lowercase()).unwrap();
    assert_eq!(name, "phone");
    let (mut phone, fp_b) = finish_join(&phone_dir, bs[0].clone()).unwrap();
    assert_eq!(fp_a, fp_b);
    attach(&mut phone, &bs);
    phone.sync().unwrap();
    assert_eq!(phone.get("doc").unwrap(), f);
    assert_eq!(phone.owner(), a.owner());
    // the join files are gone from the box
    assert!(bs[0].list("join/").unwrap().is_empty());
    // each device has a key of its own, the account lists both, and no
    // device keeps the master key
    let phone_key = std::fs::read(phone_dir.join("device-key")).unwrap();
    let laptop_key = std::fs::read(dir.path().join("laptop/device-key")).unwrap();
    assert_ne!(phone_key, laptop_key);
    assert_eq!(a.account().devices().len(), 2);
    for d in [&phone_dir, &dir.path().join("laptop")] {
        assert!(!d.join("key").exists() && !d.join("recovery-pending").exists());
    }
    a.sync().unwrap();
    let rescued = Client::recover(
        &dir.path().join("rescue"),
        "rescue",
        &root(&a).recovery_key(),
    )
    .unwrap();
    let mut rescued = rescued;
    attach(&mut rescued, &bs);
    rescued.sync().unwrap();
    // the recovery key added its device to the account and reads everything
    assert_eq!(rescued.get("doc").unwrap(), f);
    assert_eq!(rescued.account().devices().len(), 3);
    assert!(!dir.path().join("rescue/recovery-pending").exists());
}

#[test]
fn an_approval_swapped_by_a_box_is_refused() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let phone_dir = dir.path().join("phone");
    let code = request_join(&phone_dir, "phone", bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let answer = bs[0]
        .list("join/")
        .unwrap()
        .into_iter()
        .find(|n| n.ends_with(".answer"))
        .unwrap();
    bs[0].put(&answer, &data(120, 9)).unwrap();
    assert!(finish_join(&phone_dir, bs[0].clone()).is_err());
    assert!(!phone_dir.join("key").exists());
}

// The attack the review found: the box reads the new device's public key from
// the request and seals a master key of its own to it. The answer opens with
// the device's key, but its MAC needs the code's secret, which the box never saw.
#[test]
fn a_box_cannot_answer_with_its_own_master_key() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let phone_dir = dir.path().join("phone");
    let _code = request_join(&phone_dir, "phone", bs[0].clone(), &rec(0)).unwrap();
    let req_name = bs[0].list("join/").unwrap().pop().unwrap();
    let req = bs[0].get(&req_name).unwrap();
    // the request's layout is public: magic, device id, name, then the key
    let device = u64::from_le_bytes(req[8..16].try_into().unwrap());
    let name_len = u64::from_le_bytes(req[16..24].try_into().unwrap()) as usize;
    let public: [u8; 32] = req[24 + name_len..56 + name_len].try_into().unwrap();
    let evil = Keys::generate().unwrap();
    let mut payload = evil.master().to_vec();
    payload.extend_from_slice(&device.to_le_bytes());
    let sealed = crypto_box::PublicKey::from_bytes(public)
        .seal(&mut crypto_box::aead::OsRng, &payload)
        .unwrap();
    for mac in [[0u8; 32], *blake3::hash(&sealed).as_bytes()] {
        let mut answer = mac.to_vec();
        answer.extend_from_slice(&evil.fingerprint_bytes());
        answer.extend_from_slice(&sealed);
        bs[0].put(&format!("{req_name}.answer"), &answer).unwrap();
        let err = finish_join(&phone_dir, bs[0].clone())
            .err()
            .expect("an attacker's master key was taken");
        assert!(err.to_string().contains("refused"), "{err}");
        assert!(!phone_dir.join("key").exists());
    }
}

// a box that swaps the request's key for its own gets nothing sealed to it
#[test]
fn a_request_changed_by_a_box_is_not_approved() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let phone_dir = dir.path().join("phone");
    let code = request_join(&phone_dir, "phone", bs[0].clone(), &rec(0)).unwrap();
    let req_name = bs[0].list("join/").unwrap().pop().unwrap();
    let mut req = bs[0].get(&req_name).unwrap();
    let name_len = u64::from_le_bytes(req[16..24].try_into().unwrap()) as usize;
    req[24 + name_len] ^= 1;
    bs[0].put(&req_name, &req).unwrap();
    assert!(a.approve(&code).is_err());
    assert!(!bs[0]
        .list("join/")
        .unwrap()
        .iter()
        .any(|n| n.ends_with(".answer")));
}

#[test]
fn a_mistyped_code_approves_nothing() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let phone_dir = dir.path().join("phone");
    let code = request_join(&phone_dir, "phone", bs[0].clone(), &rec(0)).unwrap();
    // at least 128 bits: 17 bytes of base32 with the dashes
    assert!(
        code.chars().filter(|c| c.is_ascii_alphanumeric()).count() >= 26,
        "{code}"
    );
    let mut typo: Vec<char> = code.chars().collect();
    let at = typo.iter().position(|c| c.is_ascii_alphanumeric()).unwrap() + 2;
    typo[at] = if typo[at] == 'A' { 'B' } else { 'A' };
    let typo: String = typo.into_iter().collect();
    assert!(a.approve(&typo).is_err());
    let short: String = code.chars().take(code.len() - 5).collect();
    assert!(a.approve(&short).is_err());
    assert!(!bs[0]
        .list("join/")
        .unwrap()
        .iter()
        .any(|n| n.ends_with(".answer")));
    // the fingerprint both sides compare is at least 128 bits too
    let fp = a.fingerprint();
    assert!(
        fp.chars().filter(|c| c.is_ascii_alphanumeric()).count() >= 26,
        "{fp}"
    );
    a.approve(&code).unwrap();
    assert!(finish_join(&phone_dir, bs[0].clone()).is_ok());
}

// 2: retiring a device that is gone lets cleanup go on
#[test]
fn retiring_a_device_lets_cleanup_finish() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(300_000, 2)).unwrap();
    a.sync().unwrap();
    let phone = reader(&dir, &root(&a), &bs, "phone");
    let phone_id = phone.cat.device;
    drop(phone);
    a.purge("a", "a").unwrap();
    let g = a.gc().unwrap();
    assert_eq!((g.deleted, g.waiting_for_devices), (0, 1));
    assert!(a.retire("laptop").is_err(), "a device cannot retire itself");
    assert_eq!(a.retire("phone").unwrap(), phone_id);
    assert_eq!(a.gc().unwrap().deleted, 1);
    assert_eq!(pieces(&bs), 0);
    assert!(a.devices().iter().any(|d| d.0 == phone_id && d.2));
}

// 3: a mostly-unused bundle is repacked, then the old one goes
#[test]
fn mostly_unused_bundles_are_repacked() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    let files: Vec<Vec<u8>> = (0..10).map(|i| data(200_000, 10 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        a.put(&format!("f{i}"), f).unwrap();
    }
    a.sync().unwrap();
    let phone = reader(&dir, &root(&a), &bs, "phone");
    drop(phone);
    for i in 2..10 {
        a.purge(&format!("f{i}"), &format!("f{i}")).unwrap();
    }
    let old: Vec<[u8; 32]> = a.cat.bundles.keys().copied().collect();
    assert_eq!(old.len(), 1);
    let g = a.gc().unwrap();
    assert_eq!(g.repacked, 1);
    // the phone has not seen the mark yet: the old bundle waits
    assert_eq!((g.deleted, g.waiting_for_devices), (0, 1));
    let mut phone = Client::open(&dir.path().join("phone")).unwrap();
    attach(&mut phone, &bs);
    phone.sync().unwrap();
    assert_eq!(phone.get("f1").unwrap(), files[1]);
    let g = a.gc().unwrap();
    assert_eq!(
        g.deleted,
        1,
        "{g:?} condemned {:?} devices {:?}",
        a.cat.condemned,
        a.devices()
    );
    assert!(!a.cat.bundles.contains_key(&old[0]));
    // two small files in a new 2+1 bundle: three pieces, nothing of the old one
    assert_eq!(pieces(&bs), 3);
    let r = reader(&dir, &root(&a), &bs, "after");
    assert_eq!(r.get("f0").unwrap(), files[0]);
    assert_eq!(r.get("f1").unwrap(), files[1]);
    phone.sync().unwrap();
    assert_eq!(phone.get("f0").unwrap(), files[0]);
}

// 5: pieces a failed upload left behind are cleaned once the retry is done
#[test]
fn a_retried_upload_leaves_no_stray_pieces() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(4);
    let mut a = laptop(&dir, &bs);
    bs[3].offline.store(true, Ordering::SeqCst);
    bs[0].fail_puts.store(true, Ordering::SeqCst);
    let f = data(500_000, 3);
    a.put("f", &f).unwrap();
    assert!(a.flush().is_err());
    assert!(!a.cat.strays.is_empty());
    // the retry goes elsewhere while box 0 is away
    bs[0].fail_puts.store(false, Ordering::SeqCst);
    bs[0].offline.store(true, Ordering::SeqCst);
    bs[3].offline.store(false, Ordering::SeqCst);
    a.flush().unwrap();
    bs[0].offline.store(false, Ordering::SeqCst);
    a.flush().unwrap();
    // a recovery commit told of the bundle while box 0 was away: the note of
    // its piece stays with the bundle. Without one no box was told yet
    let noted: Vec<u64> = a.cat.strays.iter().map(|x| x.place).collect();
    assert_eq!(noted, if commonty_storage::protection::ON { vec![1] } else { vec![] });
    let st = a
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    for (i, b) in bs.iter().enumerate() {
        for name in b.list("pieces/").unwrap() {
            let piece: u64 = name.rsplit('.').next().unwrap().parse().unwrap();
            assert!(
                st.holders
                    .iter()
                    .any(|h| h.place == i as u64 + 1 && h.piece == piece),
                "stray {name} on box {i}"
            );
        }
    }
    a.sync().unwrap();
    assert_eq!(reader(&dir, &root(&a), &bs, "r").get("f").unwrap(), f);
}

// 6: history that takes much of the room is reported
#[test]
fn history_room_is_reported() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("big", &data(2_000_000, 4)).unwrap();
    a.put("big", &data(2_000_000, 5)).unwrap();
    a.put("big", &data(2_000_000, 6)).unwrap();
    a.put("small", b"x").unwrap();
    let h = a.history_use();
    assert_eq!(h.old_versions, 2);
    assert_eq!(h.current_bytes, 2_000_001);
    assert_eq!(h.history_bytes, 4_000_000);
    assert!(Client::history_alert(&h, 1_000_000, 50).is_some());
    assert!(Client::history_alert(&h, HISTORY_ALERT_BYTES, HISTORY_ALERT_PERCENT).is_none());
    assert!(Client::history_alert(&h, 0, 70).is_none());
    // a deleted file's versions are history too
    a.delete("small").unwrap();
    assert_eq!(a.history_use().current_bytes, 2_000_000);
}

// 7: repair keeps to its budget and still finishes
#[test]
fn repair_keeps_to_its_bytes_per_second() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(4);
    let mut a = laptop(&dir, &bs);
    for i in 0..3 {
        a.put(&format!("f{i}"), &data(1_000_000, 20 + i)).unwrap();
        a.flush().unwrap();
    }
    assert_eq!(a.cat.bundles.len(), 3);
    // a rebuild here reads 2 pieces and writes 1, about 1.5 MB: a minute at 30 KB/s
    a.set_repair_rate(30_000).unwrap();
    let full = bs
        .iter()
        .position(|b| b.list("pieces/").unwrap().len() == 3)
        .unwrap();
    bs[full].wipe();
    let r = a.repair(false).unwrap();
    assert_eq!(r.rebuilt, 1, "{r:?}");
    assert!(r.throttled >= 1);
    let mut rebuilt = r.rebuilt;
    for minute in 1..10 {
        a.clock = Some(1_000_000 + minute * 60);
        rebuilt += a.repair(false).unwrap().rebuilt;
    }
    assert_eq!(rebuilt, 3);
}

struct Far(u64);

impl Ranker for Far {
    fn distance(&self, place: u64) -> u64 {
        if place == self.0 {
            1000
        } else {
            1
        }
    }
}

// 7: reads take the nearest pieces
#[test]
fn whole_bundles_are_read_from_the_nearest_pieces() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("f", &data(900_000, 30)).unwrap();
    a.sync().unwrap();
    let mut r = reader(&dir, &root(&a), &bs, "r");
    let st = r
        .cat
        .bundles
        .values()
        .next()
        .unwrap()
        .stripe
        .clone()
        .unwrap();
    // the box with data piece 0 is far away: parity is read instead
    let far = st.holders.iter().find(|h| h.piece == 0).unwrap().place;
    r.ranker = Arc::new(Far(far));
    for b in &bs {
        b.reads.store(0, Ordering::SeqCst);
    }
    let bundle = r.fetch_bundle(&st).unwrap();
    assert_eq!(bundle.len() as u64, st.len);
    assert_eq!(bs[(far - 1) as usize].reads.load(Ordering::SeqCst), 0);
    // when everything is as near, the data pieces are read and nothing is decoded
    r.ranker = Arc::new(Far(0));
    for b in &bs {
        b.reads.store(0, Ordering::SeqCst);
    }
    r.fetch_bundle(&st).unwrap();
    let parity = st.holders.iter().find(|h| h.piece == 2).unwrap().place;
    assert_eq!(bs[(parity - 1) as usize].reads.load(Ordering::SeqCst), 0);
}

fn join(dir: &TempDir, a: &mut Client, bs: &[Arc<MemStore>], name: &str) -> Client {
    let d = dir.path().join(name);
    let code = request_join(&d, name, bs[0].clone(), &rec(0)).unwrap();
    a.approve(&code).unwrap();
    let (mut c, _) = finish_join(&d, bs[0].clone()).unwrap();
    c.clock = a.clock;
    attach(&mut c, bs);
    c.sync().unwrap();
    c
}

// A stolen phone, revoked from the laptop: a new generation it never had,
// and nothing re-encrypted (storage.md, Key hierarchy, Revoking). What the
// phone held it may keep; what is written after opens under no key it holds
// and reaches it through no catalog; the boxes refuse it; the laptop and the
// recovery key read everything, through the generation chain.
#[test]
fn a_revoked_device_opens_nothing_written_after() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    let files: Vec<Vec<u8>> = (0..4).map(|i| data(300_000, 40 + i)).collect();
    for (i, f) in files.iter().enumerate() {
        a.put(&format!("f{i}"), f).unwrap();
        a.flush().unwrap();
    }
    a.sync().unwrap();
    let mut phone = join(&dir, &mut a, &bs, "phone");
    assert_eq!(phone.get("f2").unwrap(), files[2]);
    phone.put("from-phone", b"written on the phone").unwrap();
    phone.sync().unwrap();
    a.sync().unwrap();
    // everything the phone holds: every generation it opens, and its catalog
    let stolen = phone.ring().clone();
    assert_eq!(stolen.gens.keys().copied().collect::<Vec<_>>(), vec![0]);
    let bundles_before: std::collections::BTreeSet<_> = a.cat.bundles.keys().copied().collect();
    let r = a.revoke("phone").unwrap();
    assert_eq!(r.gen, 1);
    assert_eq!(r.rewritten, 0, "a revoke re-encrypts nothing");
    assert_eq!(a.account().devices().len(), 1);
    assert_eq!(a.account().gen(), 1);
    a.sync().unwrap();
    assert!(bundles_before.iter().all(|b| a.cat.bundles.contains_key(b)), "no bundle rewritten");
    // new writes: their chunks' keys are in no catalog the phone can open,
    // and no generation the phone holds opens them
    a.put("after", &data(50_000, 50)).unwrap();
    a.flush().unwrap();
    a.sync().unwrap();
    let id = a.manifest(&a.resolve("after").unwrap().clone()).unwrap()[0].id;
    let loc = a.cat.chunks[&id];
    assert_eq!(a.cat.bundles[&loc.bundle].gen, 1);
    assert!(loc.key.is_some());
    assert!(!phone.cat.chunks.contains_key(&id));
    assert!(phone.sync().is_err(), "the boxes refuse the phone");
    assert!(!phone.cat.chunks.contains_key(&id));
    let bundle = a.fetch_bundle(a.cat.bundles[&loc.bundle].stripe.as_ref().unwrap()).unwrap();
    let sealed = bundle[loc.offset as usize..(loc.offset + loc.sealed as u64) as usize].to_vec();
    for k in stolen.gens.values() {
        let mut out = vec![0u8; loc.plain as usize];
        assert!(commonty_storage::crypto::open_chunk(&k.data, &k.naming, &id, &mut sealed.clone(), &mut out).is_err());
    }
    // the stripe and keep records are the laptop's now
    for b in a.cat.bundles.values() {
        let st = a.freshest_stripe(b.stripe.as_ref().unwrap());
        assert!(st.valid(&a.signers()));
        assert_ne!(st.signer, phone.device_key().public());
    }
    assert!(phone.put("more", b"x").is_ok(), "local saves still work");
    assert!(phone.flush().is_err());
    // the laptop reads everything
    for (i, f) in files.iter().enumerate() {
        assert_eq!(a.get(&format!("f{i}")).unwrap(), *f);
    }
    assert_eq!(a.get("from-phone").unwrap(), b"written on the phone");
    // a device from the recovery key reaches the newest generation and reads all
    let rescued = reader(&dir, &root(&a), &bs, "rescue");
    assert_eq!(rescued.ring().current().0, 1);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(rescued.get(&format!("f{i}")).unwrap(), *f);
    }
    assert_eq!(rescued.get("after").unwrap(), data(50_000, 50));
    // and the optional re-encryption still works, and keeps everything readable
    assert!(a.reencrypt().unwrap() >= 1);
    for (i, f) in files.iter().enumerate() {
        assert_eq!(a.get(&format!("f{i}")).unwrap(), *f);
    }
    assert!(a.revoke("laptop").is_err(), "a device cannot revoke itself");
}

// Bundles written anew are marked for cleanup once the new ones are stored
#[test]
fn a_bundle_written_anew_is_marked_once_the_new_one_is_stored() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(100_000, 60)).unwrap();
    a.sync().unwrap();
    drop(join(&dir, &mut a, &bs, "phone"));
    a.sync().unwrap();
    a.revoke("phone").unwrap();
    a.sync().unwrap();
    for b in &bs {
        b.fail_puts.store(true, Ordering::SeqCst);
    }
    assert!(a.reencrypt().is_err());
    assert!(a.cat.condemned.is_empty());
    assert_eq!(a.get("a").unwrap(), data(100_000, 60));
    for b in &bs {
        b.fail_puts.store(false, Ordering::SeqCst);
    }
    assert!(a.reencrypt().unwrap() >= 1);
    assert!(!a.cat.condemned.is_empty());
    for b in &bs {
        b.offline.store(true, Ordering::SeqCst);
    }
    assert_eq!(a.get("a").unwrap(), data(100_000, 60), "from this device");
}

// A file from before chunk keys that fills two bundles, moved until the first
// is stored: the next flush commits recovery, in a client opened again too
#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (src/protection.rs)")]
#[test]
fn a_move_that_ends_early_is_committed_by_the_next_flush() {
    use commonty_storage::{crypto, stripe::hex};
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    let body = data(20_000_000, 62);
    a.put("film", &body).unwrap();
    a.seal_open().unwrap();
    let (gen, naming) = (a.ring().current().1.data, *a.ring().naming());
    for (&b, rec) in &a.cat.bundles.clone() {
        let file = dir.path().join("laptop/cache").join(hex(&b));
        let (old, mut new) = (std::fs::read(&file).unwrap(), Vec::new());
        for (n, r) in rec.chunks.iter().enumerate() {
            let mut loc = a.cat.chunks[&r.id];
            let mut plain = vec![0; loc.plain as usize];
            crypto::open_chunk(&loc.key.unwrap(), &naming, &r.id, &mut old[loc.offset as usize..][..loc.sealed as usize].to_vec(), &mut plain).unwrap();
            let sealed = crypto::seal_chunk(&gen, &r.id, &plain).unwrap();
            (loc.key, loc.offset, loc.sealed) = (None, new.len() as u64, sealed.len() as u32);
            new.extend_from_slice(&sealed);
            a.cat.chunks.insert(r.id, loc);
            a.cat.bundles.get_mut(&b).unwrap().chunks[n].len = sealed.len() as u64;
        }
        std::fs::write(&file, &new).unwrap();
        a.cat.bundles.get_mut(&b).unwrap().len = new.len() as u64;
    }
    a.save().unwrap();
    a.sync().unwrap();
    assert!(a.protection_status().current_protected);
    let up = a.own_keys("film", &mut Default::default()).unwrap().unwrap().prepare().unwrap();
    a.start_upload(&up).unwrap();
    up.send().unwrap();
    a.finish_upload(up).unwrap();
    assert!(a.own_keys("film", &mut Default::default()).unwrap().is_some(), "more to move");
    assert!(!a.protection_status().current_protected);
    drop(a);
    let mut a = Client::open(&dir.path().join("laptop")).unwrap();
    a.clock = Some(1_000_000);
    attach(&mut a, &bs);
    a.sync().unwrap();
    assert!(a.protection_status().current_protected && a.holds_safely());
    a.shared_chunks("film").unwrap();
    a.sync().unwrap();
    assert!(a.protection_status().current_protected && a.holds_safely());
    assert!(a.get("film").unwrap() == body);
}

// A device that wrote under the old generation before it heard of a revoke:
// its bundles stay as they are and keep opening, through the chain.
#[test]
fn bundles_written_before_a_revoke_arrived_stay_readable() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(100_000, 60)).unwrap();
    a.sync().unwrap();
    let mut phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    tablet.put("t", &data(120_000, 61)).unwrap();
    // the laptop revokes the phone while the tablet is away
    a.sync().unwrap();
    a.revoke("phone").unwrap();
    tablet.sync().unwrap();
    assert_eq!(tablet.ring().current().0, 1);
    a.sync().unwrap();
    assert!(a.cat.bundles.values().any(|b| b.gen == 0), "nothing rewritten");
    assert_eq!(a.get("t").unwrap(), data(120_000, 61));
    assert_eq!(tablet.get("a").unwrap(), data(100_000, 60));
    assert!(phone.sync().is_err());
}

// A revoke a box missed is not done there: the revoke says so, status says
// so, and every sync pushes it again until the box has it.
#[test]
fn a_revoke_a_box_missed_is_pushed_until_it_has_it() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(100_000, 70)).unwrap();
    a.sync().unwrap();
    let _phone = join(&dir, &mut a, &bs, "phone");
    a.sync().unwrap();
    bs[2].offline.store(true, Ordering::SeqCst);
    let r = a.revoke("phone").unwrap();
    assert_eq!(r.pending, vec![3], "{r:?}");
    assert!(a
        .status()
        .warnings
        .iter()
        .any(|w| w.contains("ACCOUNT NOT EVERYWHERE")));
    bs[2].offline.store(false, Ordering::SeqCst);
    a.sync().unwrap();
    assert!(a.account_pending().is_empty());
    assert!(!a
        .status()
        .warnings
        .iter()
        .any(|w| w.contains("ACCOUNT NOT EVERYWHERE")));
}

// A device still listed that signs a branch of its own on one box: taking
// the account back with the recovery key revokes it at a new generation, and
// every box ends on the owner's branch.
#[test]
fn taking_the_account_back_revokes_who_signed_a_branch() {
    use commonty_storage::account::{Account, ACCOUNT};
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(200_000, 80)).unwrap();
    a.sync().unwrap();
    let phone = join(&dir, &mut a, &bs, "phone");
    a.sync().unwrap();
    // the phone drops the laptop on box 2, at the same generation (a removal
    // needs a new one, which it makes up)
    let mut fork = phone.account().clone();
    let keep = vec![fork.member(&phone.device_key().public()).unwrap().clone()];
    let (g, keys) = phone.ring().current();
    let made_up = commonty_storage::keys::GenKeys::from_secret(keys.naming, &[9; 32]);
    let recovery = fork.last().unwrap().recovery;
    fork.append(
        phone.device_key().as_ref(),
        g + 1,
        recovery,
        keep,
        &made_up,
        Some(keys),
        &[],
    )
    .unwrap();
    bs[2].put(ACCOUNT, &fork.encode()).unwrap();
    let plan = a.plan_take_back().unwrap();
    assert_eq!(plan.removed.len(), 1);
    let t = a.take_back(&root(&a), &plan).unwrap();
    assert_eq!((t.forks, t.removed.clone()), (1, vec![phone.cat.device]));
    assert!(t.pending.is_empty());
    // above the generation the branch made up: no two keys share a number
    assert_eq!(a.account().gen(), g + 2);
    assert!(a.account().member(&phone.device_key().public()).is_none());
    for b in &bs {
        let held = Account::decode(&b.get(ACCOUNT).unwrap()).unwrap();
        assert_eq!(held, *a.account());
        assert!(!fork.replaces(&held));
    }
    // nothing re-encrypted: older bundles stay, and open through the chain
    assert!(a.cat.bundles.values().any(|b| b.gen < g + 2));
    assert_eq!(a.get("a").unwrap(), data(200_000, 80));
}

// The security review's case: a listed device extends the account on a box
// with a device of its own, still listing this one. Taking the account back
// does not adopt that extension: the device that signed it is removed and
// the device it added never appears. Two different extensions: refused.
#[test]
fn taking_back_never_endorses_a_box_served_extension() {
    use commonty_storage::account::{Account, Member, ACCOUNT};
    use commonty_storage::keys::{DeviceKey, FileDeviceKey, KeySigner};
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.sync().unwrap();
    let phone = join(&dir, &mut a, &bs, "phone");
    a.sync().unwrap();
    let extra = FileDeviceKey::from_secret([77; 32]);
    let add = |n: u8, k: &FileDeviceKey| {
        let mut fork = phone.account().clone();
        let mut devices = fork.devices().to_vec();
        devices.push(Member {
            id: n as u64,
            name: "extra".into(),
            sign: k.public(),
            seal: k.seal_public(),
        });
        let (g, keys) = phone.ring().current();
        let recovery = fork.last().unwrap().recovery;
        fork.append(
            phone.device_key().as_ref(),
            g,
            recovery,
            devices,
            keys,
            None,
            &[k.seal_public()],
        )
        .unwrap();
        fork
    };
    let one = add(77, &extra);
    bs[1].put(ACCOUNT, &one.encode()).unwrap();
    let plan = a.plan_take_back().unwrap();
    assert_eq!(plan.forks, 1);
    assert!(plan
        .keep
        .iter()
        .all(|m| m.sign != extra.public() && m.sign != phone.device_key().public()));
    assert_eq!(plan.removed.len(), 1);
    // a second, different extension elsewhere: which is the owner's is not
    // for the device to guess
    let other = add(78, &FileDeviceKey::from_secret([78; 32]));
    bs[2].put(ACCOUNT, &other.encode()).unwrap();
    assert!(a.plan_take_back().is_err());
    bs[2].put(ACCOUNT, &one.encode()).unwrap();
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    for b in &bs {
        let held = Account::decode(&b.get(ACCOUNT).unwrap()).unwrap();
        assert!(held.member(&extra.public()).is_none());
        assert!(held.member(&phone.device_key().public()).is_none());
        assert!(held.member(&a.device_key().public()).is_some());
    }
    // nothing left to take back, and an old plan is refused
    assert_eq!(a.plan_take_back().unwrap().forks, 0);
    assert!(a.take_back(&root(&a), &plan).is_err());
}

// After a take-back, a device still on the account learns it from the new
// chain at its next sync: it takes the new generation, signs its records
// again, rewrites what it holds under the new generation, and reads all.
#[test]
fn devices_still_on_the_account_resync_after_a_take_back() {
    use commonty_storage::account::ACCOUNT;
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(150_000, 90)).unwrap();
    a.sync().unwrap();
    let mut phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    tablet.put("t", &data(120_000, 91)).unwrap();
    tablet.sync().unwrap();
    a.sync().unwrap();
    assert!(!tablet.sync().unwrap().resynced);
    // the chain every box holds (a box takes no branch of a device off an
    // older one)
    phone.sync().unwrap();
    // the phone signs a branch on box 2 that drops the other two
    let mut fork = phone.account().clone();
    let keep = vec![fork.member(&phone.device_key().public()).unwrap().clone()];
    let (g, keys) = phone.ring().current();
    let made_up = commonty_storage::keys::GenKeys::from_secret(keys.naming, &[9; 32]);
    let recovery = fork.last().unwrap().recovery;
    fork.append(
        phone.device_key().as_ref(),
        g + 1,
        recovery,
        keep,
        &made_up,
        Some(keys),
        &[],
    )
    .unwrap();
    bs[2].put(ACCOUNT, &fork.encode()).unwrap();
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    let gen = a.account().gen();
    // the tablet hears of it from the chain alone
    let r = tablet.sync().unwrap();
    assert!(r.resynced, "{r:?}");
    assert_eq!(tablet.ring().current().0, gen);
    assert!(!dir.path().join("tablet/resync").exists());
    assert!(!tablet.sync().unwrap().resynced, "once");
    // nothing re-encrypted: older bundles stay as they were
    assert!(tablet.cat.bundles.values().any(|b| b.gen < gen));
    for b in tablet.cat.bundles.values() {
        if let Some(st) = &b.stripe {
            assert!(tablet.freshest_stripe(st).valid(&tablet.signers()));
        }
    }
    assert_eq!(tablet.get("a").unwrap(), data(150_000, 90));
    assert_eq!(tablet.get("t").unwrap(), data(120_000, 91));
    a.sync().unwrap();
    assert_eq!(a.get("t").unwrap(), data(120_000, 91));
}

// A box that serves another owner's account, valid as it is, to a device
// set up from a recovery key and to one already set up: neither takes it.
#[test]
fn another_owners_account_is_never_taken() {
    use commonty_storage::account::{Account, ACCOUNT};
    let dir = TempDir::new().unwrap();
    let theirs_boxes = boxes(1);
    let mut other = laptop(&dir, &theirs_boxes);
    other.sync().unwrap();
    let foreign = theirs_boxes[0].get(ACCOUNT).unwrap();
    assert!(Account::decode(&foreign).unwrap().valid());
    // a device from a recovery key, on boxes that hold only the other's account
    let bs = boxes(3);
    for b in &bs {
        b.put(ACCOUNT, &foreign).unwrap();
    }
    let keys = Keys::generate().unwrap();
    let mut fresh = Client::create(&dir.path().join("fresh"), "fresh", keys.clone()).unwrap();
    attach(&mut fresh, &bs);
    fresh.sync().unwrap();
    assert_eq!(fresh.owner(), keys.owner());
    assert_eq!(fresh.account().owner, keys.owner());
    assert!(fresh
        .account()
        .member(&fresh.device_key().public())
        .is_some());
    assert_ne!(fresh.account().encode(), foreign);
    // a device already set up: the other's account, even made longer, is not taken
    let a_dir = TempDir::new().unwrap();
    let a_bs = boxes(2);
    let mut a = laptop(&a_dir, &a_bs);
    a.sync().unwrap();
    let mine = a.account().clone();
    for b in &a_bs {
        b.put(ACCOUNT, &foreign).unwrap();
    }
    a.sync().unwrap();
    assert_eq!(*a.account(), mine);
    assert!(!commonty_storage::account::newer(
        &mine,
        &Account::decode(&foreign).unwrap()
    ));
}

// A store that counts what is asked of it, by kind, for catalogs
#[derive(Default)]
struct Counted {
    inner: Arc<MemStore>,
    index_puts: std::sync::atomic::AtomicU64,
    index_gets: std::sync::atomic::AtomicU64,
}

impl PieceStore for Counted {
    fn retention_capability(&self)->std::io::Result<bool>{self.inner.retention_capability()}
    fn authority_key(&self)->std::io::Result<[u8;32]>{self.inner.authority_key()}
    fn retention_protected(&self,n:&str)->std::io::Result<bool>{self.inner.retention_protected(n)}
    fn latch_protection(&self,n:&str)->std::io::Result<()>{self.inner.latch_protection(n)}
    fn protection_receipt(&self,n:&str)->std::io::Result<Vec<u8>>{self.inner.protection_receipt(n)}
    fn commit_recovery(&self,n:&str,b:&[u8],d:&[(String,[u8;32])])->std::io::Result<()>{self.inner.commit_recovery(n,b,d)}
    fn commit_recovery_listed(&self,n:&str,b:&[u8],l:&commonty_storage::recovery_list::ListRef)->std::io::Result<()>{self.inner.commit_recovery_listed(n,b,l)}
    fn recovery_receipt(&self,n:&str,e:u64)->std::io::Result<Vec<u8>>{self.inner.recovery_receipt(n,e)}
    fn admit_recovery_certificate(&self,n:&str,b:&[u8])->std::io::Result<()>{self.inner.admit_recovery_certificate(n,b)}
    fn reserve_capacity(&self,n:&str,b:u64)->std::io::Result<u64>{self.inner.reserve_capacity(n,b)}
    fn capacity_grant(&self,n:&str)->std::io::Result<u64>{self.inner.capacity_grant(n)}
    fn charged_usage(&self,n:&str)->std::io::Result<u64>{self.inner.charged_usage(n)}
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        if name.starts_with("index/") {
            self.index_puts.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        if name.starts_with("index/") {
            self.index_gets.fetch_add(1, Ordering::SeqCst);
        }
        self.inner.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.inner.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.inner.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.inner.delete(name)
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        self.inner.list(prefix)
    }
    fn free(&self) -> std::io::Result<u64> {
        self.inner.free()
    }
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
    fn shared_challenge(&self, _: &str) -> std::io::Result<[u8; 32]> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn authorize_shared(&self, _: &str, _: [u8; 32], _: &[u8]) -> std::io::Result<()> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
    fn retirement_proof(&self, _: &str) -> std::io::Result<Vec<u8>> {
        Err(std::io::ErrorKind::Unsupported.into())
    }
}

// A sync with nothing new writes and reads no catalog: a device's own is
// sent again only when it changed (or an hour on), another's read only when
// its mark changed, so a sync costs a list, not the library's size
#[test]
fn a_sync_with_nothing_new_moves_no_catalog() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(2);
    let mut a = laptop(&dir, &bs);
    a.put("doc", &data(50_000, 3)).unwrap();
    a.sync().unwrap();
    let mut phone = reader(&dir, &root(&a), &bs, "phone");
    // the laptop's view through counting stores, the phone's catalog taken in once
    let counted: Vec<Arc<Counted>> = bs.iter().map(|b| Arc::new(Counted { inner: b.clone(), ..Default::default() })).collect();
    for (i, c) in counted.iter().enumerate() {
        let r = rec(i);
        a.attach(r.place, &r.region, &r.home, &r.name, c.clone());
    }
    a.sync().unwrap();
    let total = |f: &dyn Fn(&Counted) -> u64| counted.iter().map(|c| f(c)).sum::<u64>();
    let gets = |c: &Counted| c.index_gets.load(Ordering::SeqCst);
    let puts = |c: &Counted| c.index_puts.load(Ordering::SeqCst);
    let (g0, p0) = (total(&gets), total(&puts));
    for _ in 0..3 {
        a.sync().unwrap();
    }
    assert_eq!((total(&gets), total(&puts)), (g0, p0), "nothing new: no catalog moved");
    // one mark a device a place: the older ones were taken away
    for b in &bs {
        let names = b.list("index/").unwrap();
        let marks = names.iter().filter(|n| n.contains('.')).count();
        assert_eq!(marks, names.len() - marks, "{names:?}");
    }
    // the phone writes: its catalog is read again, once a place
    phone.put("note", &data(10_000, 4)).unwrap();
    phone.sync().unwrap();
    a.sync().unwrap();
    assert!(total(&gets) > g0 && total(&gets) <= g0 + 2, "{} {g0}", total(&gets));
    assert_eq!(a.get("note").unwrap(), data(10_000, 4));
    // the laptop writes: its own is sent, once a place
    a.put("more", &data(10_000, 5)).unwrap();
    a.sync().unwrap();
    assert!(total(&puts) > p0);
    let p1 = total(&puts);
    a.sync().unwrap();
    assert_eq!(total(&puts), p1);
}

// A box whose list of index/ carries names of its own making
struct Hostile(Arc<MemStore>);

impl PieceStore for Hostile {
    fn put(&self, name: &str, bytes: &[u8]) -> std::io::Result<()> {
        self.0.put(name, bytes)
    }
    fn get(&self, name: &str) -> std::io::Result<Vec<u8>> {
        self.0.get(name)
    }
    fn get_range(&self, name: &str, offset: u64, len: u64) -> std::io::Result<Vec<u8>> {
        self.0.get_range(name, offset, len)
    }
    fn exists(&self, name: &str) -> std::io::Result<bool> {
        self.0.exists(name)
    }
    fn delete(&self, name: &str) -> std::io::Result<()> {
        self.0.delete(name)
    }
    fn list(&self, prefix: &str) -> std::io::Result<Vec<String>> {
        let mut names = self.0.list(prefix)?;
        if prefix == "index/" {
            for n in ["ix", "index", "index/", "index/é", "index/ZZZZZZZZZZZZZZZZ", "index/0123.x", "index/../x", "pieces/a"] {
                names.push(n.to_string());
            }
        }
        Ok(names)
    }
    fn free(&self) -> std::io::Result<u64> {
        self.0.free()
    }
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

// What a box lists is not trusted: names that are no device's catalog are
// passed over, never sliced into
#[test]
fn a_box_s_made_up_index_names_are_passed_over() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(1);
    let mut a = laptop(&dir, &bs);
    a.put("doc", &data(20_000, 6)).unwrap();
    a.sync().unwrap();
    let r = rec(0);
    a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(Hostile(bs[0].clone())));
    a.sync().unwrap();
    assert_eq!(a.get("doc").unwrap(), data(20_000, 6));
}

// Nothing is taken in unless this device's own catalog is on some place:
// a box that lost it gets it again, and while none will take it, the other
// devices' catalogs wait
#[test]
fn nothing_is_taken_in_before_this_device_is_known() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(2);
    let mut a = laptop(&dir, &bs);
    a.put("doc", &data(20_000, 7)).unwrap();
    a.sync().unwrap();
    let mut phone = reader(&dir, &root(&a), &bs, "phone");
    a.sync().unwrap();
    phone.put("note", &data(9_000, 8)).unwrap();
    phone.sync().unwrap();
    // the boxes lose the laptop's catalog and take nothing new
    let mine = format!("index/{:016x}", a.cat.device);
    for b in &bs {
        b.delete(&mine).unwrap();
        b.fail_puts.store(true, Ordering::SeqCst);
    }
    a.sync().unwrap();
    assert!(a.get("note").is_err(), "taken in while no place knows this device");
    for b in &bs {
        b.fail_puts.store(false, Ordering::SeqCst);
    }
    a.sync().unwrap();
    assert!(bs.iter().all(|b| b.exists(&mine).unwrap()), "told again where it was lost");
    assert_eq!(a.get("note").unwrap(), data(9_000, 8));
}

// A sync's two halves (Client::sync_take, sync_finish): what was taken in
// is readable at once, on the disk only at the finish, and told to the
// boxes only after that. A crash in between loses nothing this device made,
// and takes in again what it had taken
#[test]
fn a_crash_between_taking_in_and_saving_loses_nothing_local() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("first", &data(1000, 1)).unwrap();
    a.sync().unwrap();
    let mut phone = reader(&dir, &root(&a), &bs, "phone");
    phone.put("mine", &data(500, 2)).unwrap();
    phone.sync().unwrap();
    a.put("theirs", &data(800, 3)).unwrap();
    a.sync().unwrap();
    let catalog = dir.path().join("phone/catalog");
    let on_disk = std::fs::read(&catalog).unwrap();
    let me = format!("index/{:016x}", phone.cat.device);
    let told: Vec<_> = bs.iter().map(|b| b.get(&me).ok()).collect();
    let t = phone.sync_take().unwrap();
    assert_eq!(phone.get("theirs").unwrap(), data(800, 3), "readable once taken in");
    assert!(std::fs::read(&catalog).unwrap() == on_disk, "not on the disk yet");
    assert!(bs.iter().map(|b| b.get(&me).ok()).collect::<Vec<_>>() == told, "nothing told yet");
    // a crash: the take never finished
    drop(t);
    drop(phone);
    let mut phone = Client::open(&dir.path().join("phone")).unwrap();
    attach(&mut phone, &bs);
    assert_eq!(phone.get("mine").unwrap(), data(500, 2), "this device's own file");
    phone.sync().unwrap();
    assert_eq!(phone.get("theirs").unwrap(), data(800, 3), "taken in again");

    // a commit between the halves saves the whole catalog, flushed: what was
    // taken in and the new file are both there after a crash
    a.put("later", &data(700, 4)).unwrap();
    a.sync().unwrap();
    let t = phone.sync_take().unwrap();
    let before = std::fs::read(&catalog).unwrap();
    phone.put("gap", &data(300, 5)).unwrap();
    assert!(std::fs::read(&catalog).unwrap() != before, "the commit saved the catalog whole");
    drop(t);
    drop(phone);
    let phone = Client::open(&dir.path().join("phone")).unwrap();
    assert_eq!(phone.get("gap").unwrap(), data(300, 5));
    assert!(phone.cat.index.versions.iter().any(|v| v.path == b"later"), "what was taken in, saved with it");
}

// The box of this number takes everything but catalogs while fewer than it take them
struct NoCatalogs(Arc<MemStore>, usize, Arc<std::sync::atomic::AtomicUsize>);

impl PieceStore for NoCatalogs {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        if n.starts_with("index/") && self.1 >= self.2.load(Ordering::SeqCst) {
            return Err(std::io::Error::other("no room"));
        }
        self.0.put(n, b)
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

// Cleanup deletes nothing while a box has no catalog that needs none of it:
// with the laptop lost right after, a new device still reads the file. `move_it`
// leaves the file in a new bundle, before the cleanup or by the cleanup itself
fn cleanup_with_a_box_untold(move_it: impl Fn(&mut Client, &dyn Fn())) {
    for told in 0..3 {
        cleanup_with_boxes_told(told, &move_it);
    }
}

fn cleanup_with_boxes_told(told: usize, move_it: &impl Fn(&mut Client, &dyn Fn())) {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let open = Arc::new(std::sync::atomic::AtomicUsize::new(3));
    let (mut a, _) = init_client(&dir.path().join("laptop"), "laptop");
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(NoCatalogs(b.clone(), i, open.clone())));
    }
    a.sync().unwrap();
    drop(reader(&dir, &root(&a), &bs, "old"));
    a.put("f", &data(200_000, 1)).unwrap();
    move_it(&mut a, &|| open.store(told, Ordering::SeqCst));
    assert!(a.gc().is_err());
    let r = reader(&dir, &root(&a), &bs, "new");
    assert_eq!(r.get("f").unwrap(), data(200_000, 1));
    drop(r);
    // told again, the old bundle goes and the file stays
    open.store(3, Ordering::SeqCst);
    a.sync().unwrap();
    a.retire("new").unwrap();
    assert_eq!(a.gc().unwrap().deleted, 1);
    assert_eq!(pieces(&bs), 3);
    assert_eq!(reader(&dir, &root(&a), &bs, "after").get("f").unwrap(), data(200_000, 1));
}

#[test]
fn cleanup_after_a_reencryption_waits_for_every_box() {
    cleanup_with_a_box_untold(|a, shut| {
        a.sync().unwrap();
        a.revoke("old").unwrap();
        a.sync().unwrap();
        assert_eq!(a.reencrypt().unwrap(), 1);
        shut();
    });
}

#[test]
fn cleanup_that_repacks_waits_for_every_box() {
    cleanup_with_a_box_untold(|a, shut| {
        a.revoke("old").unwrap();
        for i in 0..9 {
            a.put(&format!("g{i}"), &data(200_000, 10 + i)).unwrap();
        }
        a.sync().unwrap();
        for i in 0..9 {
            a.purge(&format!("g{i}"), &format!("g{i}")).unwrap();
        }
        a.sync().unwrap();
        shut();
    });
}

// What another device may delete: a bundle condemned elsewhere is deleted
// only once every device has published a catalog that saw the mark. A
// device that took the mark in but crashed before saving never published
// it, so nothing it may still reuse is deleted
#[test]
fn a_condemnation_taken_in_counts_only_once_saved_and_told() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(300_000, 2)).unwrap();
    a.sync().unwrap();
    let mut phone = reader(&dir, &root(&a), &bs, "phone");
    a.purge("a", "a").unwrap();
    let g = a.gc().unwrap();
    assert_eq!((g.deleted, g.waiting_for_devices), (0, 1));
    a.sync().unwrap();
    // the phone takes the mark in, and crashes before saving
    let t = phone.sync_take().unwrap();
    drop(t);
    drop(phone);
    a.sync().unwrap();
    assert_eq!(a.gc().unwrap().deleted, 0, "the phone never said it saw the mark");
    // started again, its sync saves, then tells: now it may go
    let mut phone = Client::open(&dir.path().join("phone")).unwrap();
    attach(&mut phone, &bs);
    phone.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(a.gc().unwrap().deleted, 1);
    // and the halves apart do the same: told only at the finish
    a.put("b", &data(300_000, 9)).unwrap();
    a.sync().unwrap();
    phone.sync().unwrap();
    a.purge("b", "b").unwrap();
    assert_eq!(a.gc().unwrap().waiting_for_devices, 1);
    a.sync().unwrap();
    let t = phone.sync_take().unwrap();
    a.sync().unwrap();
    assert_eq!(a.gc().unwrap().deleted, 0, "taken in, not yet told");
    phone.sync_finish(t).unwrap();
    a.sync().unwrap();
    assert_eq!(a.gc().unwrap().deleted, 1, "saved, then told");
}

// The security review's case: a device taken out by a take-back had pinned
// the boxes' homes. A third device the take-back kept syncs after it: it
// does not sign those pins again (that would launder a hostile signer's
// pins); it sets them aside for the owner to pin again.
#[test]
fn a_kept_device_never_signs_a_taken_out_devices_pins_again() {
    use commonty_storage::account::ACCOUNT;
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(20_000, 81)).unwrap();
    a.sync().unwrap();
    let mut phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    a.sync().unwrap();
    phone.sync().unwrap();
    for c in [&mut a, &mut phone, &mut tablet] {
        c.set_worker_key([5; 32]).unwrap();
    }
    // the phone pins the homes; the tablet takes them
    phone.pin_recovery_home("b0", "r0", "h0").unwrap();
    tablet.sync().unwrap();
    assert_eq!(tablet.pinned_recovery_locations().unwrap().len(), 1);
    // the phone forks the account on a box; the laptop takes it back
    let mut fork = phone.account().clone();
    let keep = vec![fork.member(&phone.device_key().public()).unwrap().clone()];
    let (g, keys) = phone.ring().current();
    let made_up = commonty_storage::keys::GenKeys::from_secret(keys.naming, &[9; 32]);
    let recovery = fork.last().unwrap().recovery;
    fork.append(phone.device_key().as_ref(), g + 1, recovery, keep, &made_up, Some(keys), &[]).unwrap();
    bs[2].put(ACCOUNT, &fork.encode()).unwrap();
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    // the tablet, kept, syncs after it: the phone's pins are set aside, and
    // no box holds them signed by the tablet
    let _ = tablet.sync();
    let tdir = dir.path().join("tablet");
    assert!(!tdir.join("recovery-homes").exists());
    assert!(tdir.join("recovery-homes.unconfirmed").exists());
    let tablet_key = hex::encode(tablet.device_key().public());
    for b in &bs {
        if let Ok(bytes) = b.get("recovery/homes") {
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_ne!(v["signer"], serde_json::json!(tablet_key));
        }
    }
}

// Home pins and hostile devices (#271 security review, second round)

// the phone signs a branch on box 2 keeping everyone and adding `extra`
fn fork_adding(phone: &Client, bs: &[Arc<MemStore>], extra: Option<&Client>) {
    use commonty_storage::account::{Member, ACCOUNT};
    use commonty_storage::keys::DeviceKey;
    let mut fork = phone.account().clone();
    let mut devices = fork.devices().to_vec();
    if let Some(x) = extra {
        let k = x.device_key();
        devices.push(Member { id: 0xd2, name: "d2".into(), sign: k.public(), seal: DeviceKey::seal_public(k.as_ref()) });
    }
    let (g, keys) = phone.ring().current();
    let made_up = commonty_storage::keys::GenKeys::from_secret(keys.naming, &[9; 32]);
    let recovery = fork.last().unwrap().recovery;
    fork.append(phone.device_key().as_ref(), g + 1, recovery, devices, &made_up, Some(keys), &[]).unwrap();
    bs[2].put(ACCOUNT, &fork.encode()).unwrap();
}

// no box and not the device itself holds pins `c` signed naming `home`
fn never_resigned(c: &Client, bs: &[Arc<MemStore>], home: &str) {
    let me = serde_json::json!(hex::encode(c.device_key().public()));
    let named = |v: &serde_json::Value| v["homes"].as_object().is_some_and(|m| m.values().any(|h| h[1] == home));
    for b in bs {
        if let Ok(bytes) = b.get("recovery/homes") {
            let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert!(!(v["signer"] == me && named(&v)), "a box holds {home} signed again by the kept device");
        }
    }
    if let Ok(bytes) = std::fs::read(c.dir().join("recovery-homes")) {
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(!(v["signer"] == me && named(&v)), "the kept device signed {home} again");
    }
}

// the phone forks the account adding a second device of its own, which
// pins the homes; the tablet follows the branch and takes those pins. The
// laptop takes the account back (with a checkpoint: every box takes one).
// Returns (laptop, tablet, watch): the tablet has not synced since.
fn forker_with_a_second_device(dir: &TempDir, bs: &[Arc<MemStore>]) -> (Client, Client, Client) {
    let mut a = laptop(dir, bs);
    a.put("a", &data(20_000, 82)).unwrap();
    a.sync().unwrap();
    let mut phone = join(dir, &mut a, bs, "phone");
    let mut tablet = join(dir, &mut a, bs, "tablet");
    let mut watch = join(dir, &mut a, bs, "watch");
    a.sync().unwrap();
    phone.sync().unwrap();
    tablet.sync().unwrap();
    for c in [&mut a, &mut phone, &mut tablet, &mut watch] {
        c.set_worker_key([5; 32]).unwrap();
    }
    phone.pin_recovery_home("b0", "r0", "h0").unwrap();
    tablet.sync().unwrap();
    // the phone's second device, its own catalog on the same boxes
    let mut d2 = Client::create(&dir.path().join("d2"), "d2", Keys::generate().unwrap()).unwrap();
    attach(&mut d2, bs);
    fork_adding(&phone, bs, Some(&d2));
    tablet.sync().unwrap();
    assert!(tablet.account().member(&d2.device_key().public()).is_some(), "the tablet follows the branch");
    for _ in 0..3 {
        d2.pin_recovery_home("b0", "r0", "evil").unwrap();
    }
    tablet.sync().unwrap();
    let held = std::fs::read_to_string(tablet.dir().join("recovery-homes")).unwrap();
    assert!(held.contains("evil"), "the tablet took the second device's pins");
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    assert!(a.account().start > 0, "a checkpointed take-back");
    assert!(a.account().member(&tablet.device_key().public()).is_some());
    (a, tablet, watch)
}

#[test]
fn a_revoke_first_after_a_take_back_never_signs_the_forkers_second_devices_pins() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let (_a, mut tablet, _watch) = forker_with_a_second_device(&dir, &bs);
    let _ = tablet.revoke("watch");
    never_resigned(&tablet, &bs, "evil");
}

#[test]
fn a_hand_over_first_after_a_take_back_never_signs_the_forkers_second_devices_pins() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let (a, mut tablet, _watch) = forker_with_a_second_device(&dir, &bs);
    let _ = tablet.hand_over(&root(&a), &Keys::generate().unwrap(), false);
    never_resigned(&tablet, &bs, "evil");
    // the take-back's own resync is still owed, and done at the next sync
    let marker = std::fs::read_to_string(tablet.dir().join("resync")).unwrap_or_default();
    assert!(marker.starts_with("take-back"), "the hand-over kept the take-back's marker: {marker:?}");
    assert!(tablet.sync().unwrap().resynced);
    never_resigned(&tablet, &bs, "evil");
}

// a box too old for checkpoints: forwards everything else, says no
struct NoCheckpoints(Arc<MemStore>);

impl PieceStore for NoCheckpoints {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> { self.0.put(n, b) }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(false) }
    fn list_page(&self, prefix: &str, after: &str, limit: usize) -> std::io::Result<Vec<String>> {
        commonty_storage::boxes::page_of(self.list(prefix)?, after, limit)
    }
    fn space(&self) -> std::io::Result<(u64, u64)> {
        self.free().map(|f| (f, 0))
    }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> {
        Ok(vec![])
    }
    commonty_storage::no_retention!();
}

// A take-back with no checkpoint (a box refuses them) extends the chain a
// kept device that missed the branch holds: the device learns who the root
// took out from the root's own link, and never signs their pins again,
// whatever it does first.
#[test]
fn devices_the_root_took_out_are_hostile_when_the_chain_extends() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    // box 0 refuses checkpoints, for the laptop
    a.attach(rec(0).place, "r0", "h0", "b0", Arc::new(NoCheckpoints(bs[0].clone())));
    a.put("a", &data(20_000, 83)).unwrap();
    a.sync().unwrap();
    let mut phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    let _watch = join(&dir, &mut a, &bs, "watch");
    a.sync().unwrap();
    phone.sync().unwrap();
    tablet.sync().unwrap();
    for c in [&mut a, &mut phone, &mut tablet] {
        c.set_worker_key([5; 32]).unwrap();
    }
    phone.pin_recovery_home("b0", "r0", "evil").unwrap();
    tablet.sync().unwrap();
    // the tablet misses the branch; the laptop takes the account back
    fork_adding(&phone, &bs, None);
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    assert_eq!(a.account().start, 0, "no checkpoint");
    let before = tablet.account().clone();
    tablet.sync().unwrap();
    assert!(tablet.account().extends(&before), "the take-back extends the tablet's chain");
    assert!(tablet.account().member(&phone.device_key().public()).is_none());
    let _ = tablet.revoke("watch");
    never_resigned(&tablet, &bs, "evil");
}

// Two take-backs before a kept device's sync: the devices both took out
// are kept, not only the second's.
#[test]
fn a_second_take_back_adds_to_the_devices_taken_out() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let mut a = laptop(&dir, &bs);
    a.put("a", &data(20_000, 84)).unwrap();
    a.sync().unwrap();
    let phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    let mut watch = join(&dir, &mut a, &bs, "watch");
    a.sync().unwrap();
    tablet.sync().unwrap();
    watch.sync().unwrap();
    fork_adding(&phone, &bs, None);
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    tablet.refresh_account().unwrap();
    // the watch, kept, forks next; taken back too
    watch.sync().unwrap();
    fork_adding(&watch, &bs, None);
    let plan = a.plan_take_back().unwrap();
    a.take_back(&root(&a), &plan).unwrap();
    tablet.refresh_account().unwrap();
    let marker = std::fs::read_to_string(tablet.dir().join("resync")).unwrap();
    for gone in [&phone, &watch] {
        assert!(marker.contains(&hex::encode(gone.device_key().public())), "{marker}");
    }
}

// Two boxes with two catalogs of one device that saved nothing in between: a
// new device goes by the newer one, whichever box it hears first
#[test]
fn of_two_catalogs_with_the_same_last_save_the_newer_counts() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(2);
    let mut a = laptop(&dir, &bs);
    drop(reader(&dir, &root(&a), &bs, "old"));
    a.put("f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    a.revoke("old").unwrap();
    a.sync().unwrap();
    let mine = format!("index/{:016x}", a.cat.device);
    let (before, seq) = (bs[0].get(&mine).unwrap(), a.cat.seq);
    assert_eq!(a.reencrypt().unwrap(), 1);
    assert_eq!(a.gc().unwrap().deleted, 1);
    assert_eq!(a.cat.seq, seq);
    let after = bs[0].get(&mine).unwrap();
    for i in 0..16 {
        bs[i % 2].put(&mine, &before).unwrap();
        bs[1 - i % 2].put(&mine, &after).unwrap();
        let mut r = reader(&dir, &root(&a), &bs, &format!("new{i}"));
        assert_eq!(r.get("f").unwrap(), data(200_000, 1), "device {i}");
        r.sync().unwrap();
        assert_eq!(r.get("f").unwrap(), data(200_000, 1), "device {i}, a sync later");
    }
}

// Two boxes with one catalog, its mark on one of them: a sync with nothing new
// reads it from the box that names no mark, never from the other
#[test]
fn a_catalog_known_by_its_mark_is_not_read_again_for_a_box_without_one() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(2);
    let mut a = laptop(&dir, &bs);
    a.put("f", &data(1_000, 1)).unwrap();
    a.sync().unwrap();
    for n in bs[0].list("index/").unwrap().iter().filter(|n| n.contains('.')) {
        bs[0].delete(n).unwrap();
    }
    let counted: Vec<Arc<Counted>> = bs.iter().map(|b| Arc::new(Counted { inner: b.clone(), ..Default::default() })).collect();
    let mut phone = Client::create(&dir.path().join("phone"), "phone", root(&a)).unwrap();
    for (i, b) in counted.iter().enumerate() {
        let r = rec(i);
        phone.attach(r.place, &r.region, &r.home, &r.name, b.clone());
    }
    phone.sync().unwrap();
    assert_eq!(phone.get("f").unwrap(), data(1_000, 1));
    let before = counted[1].index_gets.load(Ordering::SeqCst);
    for _ in 0..4 {
        phone.sync().unwrap();
    }
    assert_eq!(counted[1].index_gets.load(Ordering::SeqCst), before);
}

fn copy_folder(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap() {
        let e = e.unwrap();
        if e.path().is_dir() {
            copy_folder(&e.path(), &to.join(e.file_name()));
        } else {
            std::fs::copy(e.path(), to.join(e.file_name())).unwrap();
        }
    }
}

// A box that keeps the device's folder as it is when the first piece of this
// bundle goes, or (`true`) when the first catalog comes, which it does not take.
// Of this bundle: a sync deletes pieces of its own that it only tried the boxes with
struct Stops(Arc<MemStore>, std::path::PathBuf, String, bool);

impl Stops {
    fn stop(&self) {
        let stopped = self.1.join("stopped");
        if !stopped.exists() {
            copy_folder(&self.1.join("laptop"), &stopped);
        }
    }
}

impl PieceStore for Stops {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        if self.3 && n.starts_with("index/") {
            self.stop();
            return Err(std::io::Error::other("gone"));
        }
        self.0.put(n, b)
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> { self.0.get(n) }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> {
        if !self.3 && n.starts_with("pieces/") && n.contains(&self.2) {
            self.stop();
        }
        self.0.delete(n)
    }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

// A crash in the middle of a cleanup, and what it deleted saved again: the
// bundle that went is not counted on
#[test]
fn a_cleanup_cut_short_leaves_nothing_to_count_on_what_it_deleted() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let (mut a, _) = init_client(&dir.path().join("laptop"), "laptop");
    attach(&mut a, &bs);
    a.put("f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    let bundle = commonty_storage::stripe::hex(a.cat.bundles.keys().next().unwrap());
    for (i, b) in bs.iter().enumerate() {
        let r = rec(i);
        a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(Stops(b.clone(), dir.path().into(), bundle.clone(), false)));
    }
    a.purge("f", "f").unwrap();
    a.sync().unwrap();
    assert_eq!(a.gc().unwrap().deleted, 1);
    let keys = root(&a);
    drop(a);
    let mut a = Client::open(&dir.path().join("stopped")).unwrap();
    assert_eq!(a.cat.condemned.len(), 1, "stopped with the bundle marked");
    attach(&mut a, &bs);
    a.put("f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    assert_eq!(reader(&dir, &keys, &bs, "new").get("f").unwrap(), data(200_000, 1));
}

// The other devices are told of what is saved here, before any of it is uploaded
fn tell_before_uploading(c: &mut Client) {
    let n = c.writes().now().count;
    c.send_catalog(n).unwrap();
}

fn shows(c: &Client) -> Vec<Vec<u8>> {
    let mut all: Vec<_> = c.list().iter().filter(|l| l.path == "f").map(|l| c.get(&l.name).unwrap()).collect();
    all.sort();
    all
}

// "one", then "two" at f, on three devices and the boxes
fn three_devices(dir: &TempDir, bs: &[Arc<MemStore>]) -> (Client, Client, Client) {
    let mut a = laptop(dir, bs);
    a.put("f", b"one").unwrap();
    a.sync().unwrap();
    a.put("f", b"two").unwrap();
    a.sync().unwrap();
    let (desktop, phone) = (reader(dir, &root(&a), bs, "desktop"), reader(dir, &root(&a), bs, "phone"));
    a.sync().unwrap();
    assert!(shows(&desktop) == [b"two"] && shows(&phone) == [b"two"]);
    (a, desktop, phone)
}

// A path whose newest told state is deleted shows nothing on any device,
// however many saves before the delete are still on their way, and also when
// they never come: the laptop is lost
#[test]
fn a_deleted_file_shows_nothing_while_saves_before_it_are_on_their_way() {
    for saves in [&["three"][..], &["three", "four"], &["three", "", "four"], &["three", "", "", "four", "five"]] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(3);
        let (mut a, mut desktop, mut phone) = three_devices(&dir, &bs);
        for s in saves {
            match *s {
                "" if a.list().is_empty() => {}
                "" => a.delete("f").unwrap(),
                s => drop(a.put("f", s.as_bytes()).unwrap()),
            }
        }
        a.delete("f").unwrap();
        tell_before_uploading(&mut a);
        let keys = root(&a);
        drop(a);
        desktop.sync().unwrap();
        phone.sync().unwrap();
        let new = reader(&dir, &keys, &bs, "new");
        for c in [&desktop, &phone, &new] {
            assert!(c.list().is_empty(), "{saves:?}: {:?}", shows(c));
            assert!(c.get("f").is_err() && !c.on_its_way("f"));
        }
        // the name is free for a new file
        desktop.put("f", b"new").unwrap();
        desktop.sync().unwrap();
        phone.sync().unwrap();
        assert!(shows(&desktop) == [b"new"] && shows(&phone) == [b"new"]);
    }
}

// A path whose newest versions are on their way shows the newest that can be
// read, and one save made on that, which stands beside the newer one later
#[test]
fn a_save_on_the_last_readable_version_is_shown_alone_until_the_newer_one_is_there() {
    for lost in [false, true] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(3);
        let (mut a, mut desktop, mut phone) = three_devices(&dir, &bs);
        a.put("f", b"three").unwrap();
        a.put("f", b"four").unwrap();
        tell_before_uploading(&mut a);
        desktop.sync().unwrap();
        phone.sync().unwrap();
        let new = reader(&dir, &root(&a), &bs, "new");
        for c in [&desktop, &phone, &new] {
            assert_eq!(shows(c), [b"two"]);
            assert!(c.read("f").unwrap().newer_coming);
        }
        desktop.put("f", b"mine").unwrap();
        assert_eq!(shows(&desktop), [b"mine"]);
        desktop.sync().unwrap();
        phone.sync().unwrap();
        assert!(shows(&desktop) == [b"mine"] && shows(&phone) == [b"mine"]);
        if !lost {
            a.sync().unwrap();
            desktop.sync().unwrap();
            phone.sync().unwrap();
            assert!([&a, &desktop, &phone].iter().all(|c| shows(c) == [&b"four"[..], b"mine"]));
        }
    }
}

// A delete never takes a save another device made meanwhile with it, neither
// one that is there already nor one still on its way
#[test]
fn a_delete_keeps_the_save_another_device_made_meanwhile() {
    for first in ["delete", "save"] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(3);
        let (mut a, mut desktop, mut phone) = three_devices(&dir, &bs);
        a.put("f", b"three").unwrap();
        a.delete("f").unwrap();
        desktop.put("f", b"mine").unwrap();
        if first == "delete" {
            tell_before_uploading(&mut a);
            tell_before_uploading(&mut desktop);
            phone.sync().unwrap();
            assert!(phone.list().is_empty() && phone.on_its_way("f"), "{:?}", shows(&phone));
            desktop.sync().unwrap();
        } else {
            desktop.sync().unwrap();
            phone.sync().unwrap();
            assert_eq!(shows(&phone), [b"mine"]);
            tell_before_uploading(&mut a);
        }
        let keys = root(&a);
        drop(a);
        desktop.sync().unwrap();
        phone.sync().unwrap();
        let new = reader(&dir, &keys, &bs, "new");
        for c in [&desktop, &phone, &new] {
            assert_eq!(shows(c), [b"mine"], "{first} first");
        }
    }
}

// The very version still on its way deleted here: what it replaced stays replaced
#[test]
fn a_version_on_its_way_deleted_here_brings_nothing_older_back() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let (mut a, mut desktop, mut phone) = three_devices(&dir, &bs);
    let three = a.put("f", b"three").unwrap();
    tell_before_uploading(&mut a);
    desktop.sync().unwrap();
    assert!(desktop.delete_version("f", three).unwrap());
    assert!(desktop.list().is_empty(), "{:?}", shows(&desktop));
    desktop.sync().unwrap();
    phone.sync().unwrap();
    a.sync().unwrap();
    assert!([&a, &desktop, &phone].iter().all(|c| c.list().is_empty()));
}

// A folder's new ratio, cut anew in a flush before any box was told of it, and
// the laptop lost: a new device still reads the file
#[test]
fn a_ratio_no_box_was_told_of_leaves_the_file_readable() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(6);
    let mut a = laptop(&dir, &bs);
    a.put("x/f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    a.set_ratio("x", 4, 2).unwrap();
    a.flush().unwrap();
    assert_eq!(a.cat.bundles.values().filter_map(|b| b.stripe.as_ref()).map(|s| (s.k, s.m)).collect::<Vec<_>>(), [(4, 2)]);
    let r = reader(&dir, &root(&a), &bs, "new");
    assert_eq!(r.get("x/f").unwrap(), data(200_000, 1));
}

// The laptop opened again after a folder's ratio changed, with the boxes all
// back: the next flush takes the old pieces away, and a new device reads the file
fn old_pieces_go_after_a_restart(folder: &str, dir: &TempDir, bs: &[Arc<MemStore>]) {
    let mut a = Client::open(&dir.path().join(folder)).unwrap();
    attach(&mut a, bs);
    let b = a.cat.bundles.values().next().unwrap();
    assert!(b.old.is_some() && b.stripe.as_ref().is_some_and(|s| (s.k, s.m) == (4, 2)), "still on record");
    a.flush().unwrap();
    assert!(a.cat.bundles.values().all(|b| b.old.is_none()));
    assert_eq!(pieces(bs), 6, "only the new ones are left");
    let keys = root(&a);
    drop(a);
    assert_eq!(reader(dir, &keys, bs, "new").get("x/f").unwrap(), data(200_000, 1));
}

// A box away when the new pieces are told of, and the laptop closed: nothing
// has gone yet, and the old pieces go once the box is back
#[test]
fn old_pieces_a_box_was_not_told_of_go_after_a_restart() {
    for told in [0, 5] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(6);
        let mut a = laptop(&dir, &bs);
        a.put("x/f", &data(200_000, 1)).unwrap();
        a.sync().unwrap();
        let before = pieces(&bs);
        let open = Arc::new(std::sync::atomic::AtomicUsize::new(told));
        for (i, b) in bs.iter().enumerate() {
            let r = rec(i);
            a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(NoCatalogs(b.clone(), i, open.clone())));
        }
        a.set_ratio("x", 4, 2).unwrap();
        a.flush().unwrap();
        assert_eq!(pieces(&bs), before + 6, "{told} told: the old ones stay");
        drop(a);
        old_pieces_go_after_a_restart("laptop", &dir, &bs);
    }
}

// The laptop stops between the save and the first box told (`true`), or
// between the boxes told and the first old piece gone
#[test]
fn old_pieces_go_after_a_stop_on_either_side_of_the_telling() {
    for untold in [true, false] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(6);
        let mut a = laptop(&dir, &bs);
        a.put("x/f", &data(200_000, 1)).unwrap();
        a.sync().unwrap();
        let bundle = commonty_storage::stripe::hex(a.cat.bundles.keys().next().unwrap());
        for (i, b) in bs.iter().enumerate() {
            let r = rec(i);
            a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(Stops(b.clone(), dir.path().into(), bundle.clone(), untold)));
        }
        a.set_ratio("x", 4, 2).unwrap();
        a.flush().unwrap();
        drop(a);
        old_pieces_go_after_a_restart("stopped", &dir, &bs);
    }
}

// The pieces in a ratio no catalog on the boxes names, nor any rule a new
// device knows: the boxes' own lists say it
#[test]
fn a_ratio_only_the_boxes_know_is_found_in_their_lists() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(6);
    let mut a = laptop(&dir, &bs);
    a.put("x/f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    let mine = format!("index/{:016x}", a.cat.device);
    let before = bs[0].get(&mine).unwrap();
    a.set_ratio("x", 4, 2).unwrap();
    a.sync().unwrap();
    a.sync().unwrap();
    assert_eq!(pieces(&bs), 6, "only the new ones are left");
    for b in &bs {
        b.put(&mine, &before).unwrap();
    }
    let r = reader(&dir, &root(&a), &bs, "new");
    assert_eq!(r.get("x/f").unwrap(), data(200_000, 1));
}

// Does `do_it` once the catalog told is the one of this number, counted over all boxes
type Once = std::sync::Mutex<Option<Box<dyn FnOnce() + Send>>>;
// (`true`: a box that gives no catalog out)
struct AtCatalog(Arc<MemStore>, Arc<(std::sync::atomic::AtomicUsize, Once)>, bool);

impl PieceStore for AtCatalog {
    fn put(&self, n: &str, b: &[u8]) -> std::io::Result<()> {
        self.0.put(n, b)?;
        if n.starts_with("index/") && !n.contains('.') && self.1 .0.fetch_sub(1, Ordering::SeqCst) == 1 {
            let do_it = self.1 .1.lock().unwrap().take();
            if let Some(f) = do_it {
                f();
            }
        }
        Ok(())
    }
    fn get(&self, n: &str) -> std::io::Result<Vec<u8>> {
        if self.2 && n.starts_with("index/") { Err(std::io::Error::other("away")) } else { self.0.get(n) }
    }
    fn get_range(&self, n: &str, o: u64, l: u64) -> std::io::Result<Vec<u8>> { self.0.get_range(n, o, l) }
    fn exists(&self, n: &str) -> std::io::Result<bool> { self.0.exists(n) }
    fn delete(&self, n: &str) -> std::io::Result<()> { self.0.delete(n) }
    fn list(&self, p: &str) -> std::io::Result<Vec<String>> { self.0.list(p) }
    fn list_page(&self, p: &str, a: &str, l: usize) -> std::io::Result<Vec<String>> { self.0.list_page(p, a, l) }
    fn free(&self) -> std::io::Result<u64> { self.0.free() }
    fn space(&self) -> std::io::Result<(u64, u64)> { self.0.space() }
    fn disks(&self) -> std::io::Result<Vec<(u64, u64, u64, bool)>> { self.0.disks() }
    fn takes_checkpoints(&self) -> std::io::Result<bool> { Ok(true) }
    commonty_storage::no_retention!();
}

fn cuts(c: &Client) -> Vec<((u32, u32), bool)> {
    c.cat.bundles.values().map(|b| b.stripe.as_ref().map(|s| ((s.k, s.m), b.old.is_some())).unwrap()).collect()
}

// A folder with a file of an earlier ratio, on two devices
fn two_with_a_file(dir: &TempDir, bs: &[Arc<MemStore>]) -> (Client, Client, (u32, u32)) {
    let mut a = laptop(dir, bs);
    a.put("x/f", &data(200_000, 1)).unwrap();
    a.sync().unwrap();
    let b = join(dir, &mut a, bs, "phone");
    a.sync().unwrap();
    let first = cuts(&a)[0].0;
    (a, b, first)
}

// The same at 4+2, and the laptop's clock past the time that was set
fn two_at_six(dir: &TempDir, bs: &[Arc<MemStore>]) -> (Client, Client, (u32, u32)) {
    let (mut a, mut b, first) = two_with_a_file(dir, bs);
    a.set_ratio("x", 4, 2).unwrap();
    for _ in 0..2 {
        a.sync().unwrap();
        b.sync().unwrap();
    }
    assert_eq!((cuts(&a), cuts(&b), pieces(bs)), (vec![((4, 2), false)], vec![((4, 2), false)], 6));
    a.clock = Some(1_000_001);
    (a, b, first)
}

// The laptop sets a ratio of more pieces, or of fewer, and the phone sets it
// back at each catalog the laptop tells: every device reads the file after, by
// one set
#[test]
fn a_ratio_set_back_by_another_device_meanwhile_leaves_the_file_readable() {
    for fewer in [false, true] {
        for at in 1.. {
            let dir = TempDir::new().unwrap();
            let bs = boxes(6);
            let (mut a, b, (to, (k, m))) = if fewer {
                let (a, b, first) = two_at_six(&dir, &bs);
                (a, b, (first, (4, 2)))
            } else {
                let (a, b, first) = two_with_a_file(&dir, &bs);
                (a, b, ((4, 2), first))
            };
            a.set_ratio("x", to.0 as u64, to.1 as u64).unwrap();
            let b = Arc::new(std::sync::Mutex::new(b));
            let phone = b.clone();
            let back = move || {
                let mut b = phone.lock().unwrap();
                b.sync().unwrap();
                b.clock = Some(1_000_002);
                b.set_ratio("x", k as u64, m as u64).unwrap();
                b.sync().unwrap();
            };
            let hook = Arc::new((std::sync::atomic::AtomicUsize::new(at), Once::new(Some(Box::new(back)))));
            for (i, s) in bs.iter().enumerate() {
                let r = rec(i);
                a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(AtCatalog(s.clone(), hook.clone(), false)));
            }
            a.sync().unwrap();
            if hook.1.lock().unwrap().is_some() {
                assert!(at > 1);
                break;
            }
            for _ in 0..6 {
                b.lock().unwrap().sync().unwrap();
                a.sync().unwrap();
            }
            let want = data(200_000, 1);
            assert_eq!(b.lock().unwrap().get("x/f").unwrap(), want, "catalog {at}, the phone");
            assert_eq!(a.get("x/f").unwrap(), want, "catalog {at}, the laptop");
            assert_eq!(reader(&dir, &root(&a), &bs, "new").get("x/f").unwrap(), want, "catalog {at}, a new device");
            assert_eq!(cuts(&a), cuts(&b.lock().unwrap()), "catalog {at}");
            assert_eq!(cuts(&a), [((k, m), false)], "catalog {at}");
            // How many pieces there are is not counted: where both cut a set
            // at once each picks its own boxes, so a piece can be on two, and
            // the one record names one of them. It takes room and nothing
            // reads it
        }
    }
}

// A ratio of fewer pieces: a device that has not told a catalog with the new
// set keeps the old pieces on the boxes, and in what the account is said to
// take; a retired one does not
#[test]
fn old_pieces_wait_for_every_device_that_is_not_retired() {
    for retire in [false, true] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(6);
        let (mut a, mut b, (k, m)) = two_at_six(&dir, &bs);
        let before = a.stored_bytes();
        a.set_ratio("x", k as u64, m as u64).unwrap();
        a.sync().unwrap();
        a.sync().unwrap();
        let n = (k + m) as usize;
        assert_eq!(pieces(&bs), 6 + n);
        let both = a.stored_bytes();
        assert!(both > before);
        if retire {
            a.retire("phone").unwrap();
        } else {
            b.sync().unwrap();
            assert_eq!(pieces(&bs), n, "the laptop's catalog names it already");
        }
        a.sync().unwrap();
        assert_eq!((pieces(&bs), cuts(&a)), (n, vec![((k, m), false)]));
        assert!(a.stored_bytes() < both);
    }
}

// A folder's setting made twice in one second, or by a device whose clock is
// behind: the last one made is the one each device has
#[test]
fn the_last_setting_made_reaches_the_other_devices() {
    use commonty_storage_core::history::Policy;
    let dir = TempDir::new().unwrap();
    let bs = boxes(3);
    let (mut a, mut b, _) = two_with_a_file(&dir, &bs);
    a.clock = Some(1_000_000);
    b.clock = Some(900_000);
    let has = |c: &Client| (c.cat.ratios.iter().map(|s| s.value).collect::<Vec<_>>(), c.cat.keep.iter().map(|s| s.value).collect::<Vec<_>>());
    let mut wrong = Vec::new();
    for (by_a, ratio, secs) in [(true, (1, 1), 10), (true, (2, 1), 20), (false, (1, 1), 30), (true, (2, 1), 40)] {
        let (from, to) = if by_a { (&mut a, &mut b) } else { (&mut b, &mut a) };
        from.set_ratio("x", ratio.0, ratio.1).unwrap();
        from.set_keep("x", Policy::KeepFor { secs }).unwrap();
        from.sync().unwrap();
        to.sync().unwrap();
        from.sync().unwrap();
        let want = (vec![ratio], vec![Policy::KeepFor { secs }]);
        if has(&a) != want || has(&b) != want {
            wrong.push((want, has(&a), has(&b)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

// A ratio of more pieces waits for no device to come back, only while one
// tells that it is dropping that very set
#[test]
fn a_wider_set_waits_only_for_a_device_that_is_dropping_it() {
    for dropping in [false, true] {
        let dir = TempDir::new().unwrap();
        let bs = boxes(6);
        let (mut a, mut b, _) = two_with_a_file(&dir, &bs);
        let before = pieces(&bs);
        let mut say = |old: bool| {
            let first = *b.cat.bundles.keys().next().unwrap();
            let r = b.cat.bundles.get_mut(&first).unwrap();
            r.old = old.then(|| commonty_storage::stripe::Stripe { k: 4, m: 2, ..r.stripe.clone().unwrap() });
            b.cat.snapshot += 1;
            let n = b.writes().now().count;
            assert!(b.send_catalog(n).unwrap());
        };
        say(dropping);
        a.set_ratio("x", 4, 2).unwrap();
        a.sync().unwrap();
        a.sync().unwrap();
        assert_eq!((pieces(&bs), cuts(&a)), if dropping { (before + 6, vec![((4, 2), true)]) } else { (6, vec![((4, 2), false)]) });
        say(false);
        a.sync().unwrap();
        a.sync().unwrap();
        assert_eq!((pieces(&bs), cuts(&a)), (6, vec![((4, 2), false)]));
        assert_eq!(reader(&dir, &root(&a), &bs, "new").get("x/f").unwrap(), data(200_000, 1));
    }
}

// A box whose catalogs cannot be read: nothing goes
#[test]
fn old_pieces_wait_for_every_box_to_answer() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(6);
    let (mut a, mut b, (k, m)) = two_at_six(&dir, &bs);
    let n = (k + m) as usize;
    a.set_ratio("x", k as u64, m as u64).unwrap();
    a.sync().unwrap();
    let r = rec(5);
    b.attach(r.place, &r.region, &r.home, &r.name, Arc::new(AtCatalog(bs[5].clone(), Default::default(), true)));
    b.sync().unwrap();
    assert_eq!(pieces(&bs), 6 + n);
    attach(&mut b, &bs);
    b.sync().unwrap();
    b.sync().unwrap();
    assert_eq!(pieces(&bs), n);
}

// A device whose catalog names a set that is no longer on the boxes reads the
// file by the other, and goes back to it
#[test]
fn a_set_gone_from_the_boxes_gives_way_to_the_one_kept() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(6);
    let (mut a, _, (k, m)) = two_at_six(&dir, &bs);
    a.set_ratio("x", k as u64, m as u64).unwrap();
    a.sync().unwrap();
    assert_eq!(cuts(&a), [((k, m), true)]);
    for b in &bs {
        for n in b.list("pieces/").unwrap() {
            if n.contains(&format!(".{k}-{m}.")) {
                b.delete(&n).unwrap();
            }
        }
    }
    assert_eq!(a.get("x/f").unwrap(), data(200_000, 1));
    a.clock = Some(1_000_002);
    a.set_ratio("x", 4, 2).unwrap();
    drop(a);
    let mut a = Client::open(&dir.path().join("laptop")).unwrap();
    attach(&mut a, &bs);
    a.sync().unwrap();
    assert_eq!(cuts(&a), [((4, 2), false)]);
    assert_eq!(a.get("x/f").unwrap(), data(200_000, 1));
}

// With no ratio set a device that never comes back holds nothing up: boxes
// added one after another, and every bundle ends spread over them, in one set
#[test]
fn bundles_spread_over_new_boxes_with_a_device_away() {
    let dir = TempDir::new().unwrap();
    let bs = boxes(4);
    let mut a = laptop(&dir, &bs[..1]);
    for i in 0..4u32 {
        a.put(&format!("f{i}"), &data(200_000, i as u64 + 1)).unwrap();
    }
    a.sync().unwrap();
    let away = join(&dir, &mut a, &bs[..1], "phone");
    a.sync().unwrap();
    assert!(a.devices().iter().any(|d| d.0 == away.cat.device && !d.2));
    drop(away);
    for (i, want) in [(1usize, (1, 1)), (2, (2, 1)), (3, (2, 1))] {
        let r = rec(i);
        a.attach(r.place, &r.region, &r.home, &r.name, bs[i].clone());
        a.sync().unwrap();
        a.sync().unwrap();
        let all = cuts(&a);
        assert!(all.iter().all(|c| *c == (want, false)), "{} boxes: {all:?}", i + 1);
        // (three pieces are all the default has)
        assert_eq!(pieces(&bs), all.len() * (i + 1).min(3));
    }
    let new = reader(&dir, &root(&a), &bs, "new");
    for i in 0..4u32 {
        assert_eq!(new.get(&format!("f{i}")).unwrap(), data(200_000, i as u64 + 1));
    }
}

// Two devices widen the same bundle at once, one with a box fewer in reach, at
// each catalog the other tells: the file stays readable, and ends in one set
#[test]
fn bundles_two_devices_widen_at_once_stay_readable() {
    for at in 1.. {
        let dir = TempDir::new().unwrap();
        let bs = boxes(3);
        let mut a = laptop(&dir, &bs[..1]);
        let want = data(200_000, 1);
        a.put("x/f", &want).unwrap();
        a.sync().unwrap();
        let b = Arc::new(std::sync::Mutex::new(join(&dir, &mut a, &bs[..1], "phone")));
        a.sync().unwrap();
        let (phone, two) = (b.clone(), bs[..2].to_vec());
        let widen = move || {
            let mut b = phone.lock().unwrap();
            attach(&mut b, &two);
            b.sync().unwrap();
            b.sync().unwrap();
        };
        let hook = Arc::new((std::sync::atomic::AtomicUsize::new(at), Once::new(Some(Box::new(widen)))));
        for (i, s) in bs.iter().enumerate() {
            let r = rec(i);
            a.attach(r.place, &r.region, &r.home, &r.name, Arc::new(AtCatalog(s.clone(), hook.clone(), false)));
        }
        a.sync().unwrap();
        if hook.1.lock().unwrap().is_some() {
            assert!(at > 3);
            break;
        }
        let new = reader(&dir, &root(&a), &bs, "new");
        assert_eq!(new.get("x/f").unwrap(), want, "catalog {at}, a new device at once");
        attach(&mut b.lock().unwrap(), &bs);
        for _ in 0..4 {
            b.lock().unwrap().sync().unwrap();
            a.sync().unwrap();
        }
        assert_eq!(b.lock().unwrap().get("x/f").unwrap(), want, "catalog {at}, the phone");
        assert_eq!(a.get("x/f").unwrap(), want, "catalog {at}, the laptop");
        assert_eq!((cuts(&a), cuts(&b.lock().unwrap())), (vec![((2, 1), false)], vec![((2, 1), false)]), "catalog {at}");
    }
}

// Records signed again go to every box that takes them, whichever does not
#[test]
fn records_signed_again_go_on_past_a_box_that_takes_none() {
    let dir = TempDir::new().unwrap();
    let bs: Vec<_> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    let (mut c, _) = init_client(&dir.path().join("dev"), "laptop");
    for (i, b) in bs.iter().enumerate() {
        c.attach(i as u64 + 1, "r", &format!("h{i}"), &format!("box{i}"), b.clone());
    }
    c.put("f", &data(200_000, 3)).unwrap();
    c.sync().unwrap();
    let name = bs[0].list("stripes/").unwrap().remove(0);
    let record = |b: &MemStore| b.get(&name).is_ok_and(|r| commonty_storage::stripe::Stripe::decode(&r).is_ok());
    for refusing in 0..3 {
        for b in &bs {
            b.put(&name, b"none").unwrap();
        }
        bs[refusing].fail_puts.store(true, Ordering::SeqCst);
        assert_eq!(c.resign_records(), 0, "not on every box");
        for (i, b) in bs.iter().enumerate() {
            assert_eq!(record(b), i != refusing, "box {i}, box {refusing} takes none");
        }
        bs[refusing].fail_puts.store(false, Ordering::SeqCst);
        assert_eq!(c.resign_records(), 1);
        assert!(bs.iter().all(|b| record(b)));
    }
}

// What a device that left had signed (storage.md): the line another writes is
// read by every device, one that joined since too, and goes on once the one
// that wrote it leaves; until an app is through, it is told of the device
#[test]
fn what_a_device_that_left_had_signed_is_written_down() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    let mut phone = join(&dir, &mut a, &bs, "phone");
    let gone = phone.device_key().public();
    phone.put("notes/one", b"one").unwrap();
    phone.put("notes/two", b"two").unwrap();
    phone.sync().unwrap();
    a.sync().unwrap();
    let hash = |b: &[u8]| *blake3::hash(b).as_bytes();
    let (files, whole) = a.left_files(&|p| p == "notes/one");
    assert!(whole && files == [hash(b"one")].into());
    assert!(a.keep_left(gone, &files).is_err(), "it has not left");
    assert!(a.left_waiting("notes").unwrap().is_empty());
    a.revoke("phone").unwrap();
    assert_eq!(a.left_waiting("notes").unwrap().iter().map(|w| w.device).collect::<Vec<_>>(), [gone]);
    assert!(!a.left_counts(&gone, &hash(b"one")));
    assert_eq!((a.keep_left(gone, &files).unwrap(), a.left_lines()), (1, 1));
    assert_eq!((a.keep_left(gone, &files).unwrap(), a.left_lines()), (0, 1), "nothing is said twice");
    // found later: one more line
    a.keep_left(gone, &[hash(b"two")].into()).unwrap();
    assert!(a.left_done(&a.left_waiting("notes").unwrap()[0], "notes").unwrap());
    assert!(a.left_waiting("notes").unwrap().is_empty());
    assert_eq!(a.left_waiting("letters").unwrap().len(), 1, "each app for itself");
    a.sync().unwrap();
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    tablet.sync().unwrap();
    let both = |c: &Client| (c.left_counts(&gone, &hash(b"one")), c.left_counts(&gone, &hash(b"two")));
    assert_eq!(both(&tablet), (true, true));
    assert!(tablet.signers_and_left().counts(&gone, || hash(b"one")));
    assert!(!tablet.left_counts(&gone, &hash(b"three")) && !tablet.signers().accepts(&gone));
    // the one that wrote it leaves. Its word is no word: what it said of the
    // phone is looked at again, and what it said of itself is nothing
    for w in tablet.left_waiting("notes").unwrap() {
        assert!(tablet.left_done(&w, "notes").unwrap());
    }
    assert!(tablet.left_waiting("notes").unwrap().is_empty());
    let first = a.device_key().public();
    let held_back = hash(b"never shown");
    for (of, records) in [(first, [held_back].into()), (gone, [hash(b"one"), hash(b"two"), held_back].into())] {
        let line = commonty_storage::left::Line::sign(a.owner(), of, 9, &records, a.device_key().as_ref()).unwrap().encode();
        a.put(&format!(".commonty/left/{}/{}", hex::encode(of), hex::encode(hash(&line))), &line).unwrap();
    }
    a.sync().unwrap();
    tablet.sync().unwrap();
    tablet.revoke("laptop").unwrap();
    assert_eq!(both(&tablet), (false, false), "lines by listed devices only");
    let mut waiting = tablet.left_waiting("notes").unwrap();
    waiting.sort_by_key(|w| w.device != gone);
    assert_eq!(waiting.iter().map(|w| w.device).collect::<Vec<_>>(), [gone, first]);
    assert!(waiting.iter().all(|w| !w.named.contains(&held_back)));
    for w in &waiting {
        tablet.keep_left(w.device, &if w.device == gone { files.clone() } else { Default::default() }).unwrap();
        assert!(tablet.left_done(w, "notes").unwrap());
    }
    assert!(tablet.left_waiting("notes").unwrap().is_empty());
    assert_eq!(both(&tablet), (true, false), "only what was found there");
    assert!(!tablet.left_counts(&first, &held_back) && !tablet.left_counts(&gone, &held_back));
}

// A line this device cannot read just now: it is through with that device
// only once it has read it
#[test]
fn a_line_that_cannot_be_read_keeps_the_look_open() {
    let dir = TempDir::new().unwrap();
    let bs = retaining_boxes(3);
    let mut a = laptop(&dir, &bs);
    let phone = join(&dir, &mut a, &bs, "phone");
    let mut tablet = join(&dir, &mut a, &bs, "tablet");
    let gone = phone.device_key().public();
    a.revoke("phone").unwrap();
    a.keep_left(gone, &[[7; 32]].into()).unwrap();
    a.sync().unwrap();
    tablet.sync().unwrap();
    let away = |on: bool| bs.iter().for_each(|b| b.offline.store(on, Ordering::SeqCst));
    away(true);
    assert_eq!((tablet.left_lines(), tablet.left_counts(&gone, &[7; 32])), (1, false), "listed, and not here");
    let w = tablet.left_waiting("notes").unwrap();
    assert!(!tablet.left_done(&w[0], "notes").unwrap());
    away(false);
    let w = tablet.left_waiting("notes").unwrap();
    assert_eq!(w.len(), 1);
    assert!(tablet.left_done(&w[0], "notes").unwrap());
    assert!(tablet.left_waiting("notes").unwrap().is_empty() && tablet.left_counts(&gone, &[7; 32]));
}

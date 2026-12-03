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
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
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
    assert_eq!(phone.keys().owner(), a.keys().owner());
    // the join files are gone from the box
    assert!(bs[0].list("join/").unwrap().is_empty());
    // each device has a key of its own, and the recovery key recovers both
    let phone_key = std::fs::read(phone_dir.join("device-key")).unwrap();
    let laptop_key = std::fs::read(dir.path().join("laptop/device-key")).unwrap();
    assert_ne!(phone_key, laptop_key);
    a.sync().unwrap();
    let rescued = Client::recover(
        &dir.path().join("rescue"),
        "rescue",
        &a.keys().recovery_key(),
    )
    .unwrap();
    let mut rescued = rescued;
    attach(&mut rescued, &bs);
    rescued.sync().unwrap();
    assert_eq!(
        rescued
            .recover_device_key(phone.cat.device)
            .unwrap()
            .to_vec(),
        phone_key
    );
    assert_eq!(
        rescued.recover_device_key(a.cat.device).unwrap().to_vec(),
        laptop_key
    );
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
    let fp = a.keys().fingerprint();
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
    let phone = reader(&dir, a.keys(), &bs, "phone");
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
    let phone = reader(&dir, a.keys(), &bs, "phone");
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
    let r = reader(&dir, a.keys(), &bs, "after");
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
    assert!(a.cat.strays.is_empty());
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
    assert_eq!(reader(&dir, a.keys(), &bs, "r").get("f").unwrap(), f);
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
    let mut r = reader(&dir, a.keys(), &bs, "r");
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

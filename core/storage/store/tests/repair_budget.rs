use commonty_storage::boxes::{MemStore,PieceStore};
use commonty_storage::client::Client;
use commonty_storage::repair::{run_box,FullCheck,Helpers,LocalArbiter,Throttle};
use commonty_storage::stripe::{piece_name,stripe_name,Stripe};
use commonty_storage::{erasure,piece};
use commonty_storage_core::durable::Holder;
use std::sync::{Arc,atomic::Ordering};
use tempfile::TempDir;
const STRIPES:u64=1;
const PIECE:usize=1<<20;
fn bytes(len: usize, seed: u64) -> Vec<u8> {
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

#[test]
fn throttled_repair_does_not_fetch_or_decode_piece_payloads() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    // three boxes holding a piece of every stripe, and a fourth with room
    let raw:Vec<_>=(0..4).map(|_|Arc::new(MemStore::new(1<<40))).collect();
    let stores:Vec<Arc<dyn PieceStore>>=raw.iter().map(|s|s.clone() as Arc<dyn PieceStore>).collect();
    for (i, s) in stores.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone());
    }
    let signer = c.device_key();
    for n in 0..STRIPES {
        let data = bytes(2 * PIECE, n);
        let bundle = *blake3::hash(&data).as_bytes();
        let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
        let mut st = Stripe {
            bundle,
            k: 2,
            m: 1,
            piece_len: len as u64,
            len: data.len() as u64,
            fingerprints: vec![],
            roots: vec![],
            signer: [0; 32],
            signature: [0; 64],
            rev: 1,
            holders: vec![],
        };
        for (j, p) in pieces.iter().enumerate() {
            let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
            st.fingerprints.push(fp);
            st.roots.push(fp);
            st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
            // piece 0 is lost from the first box: the others rebuild it
            if j != 0 {
                stores[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
            }
        }
        st.sign(signer.as_ref());
        for s in &stores[..3] {
            s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
        }
    }
    let fleet = c.fleet();
    let owner = c.signers();
    let arbiter = LocalArbiter::from_seed([5; 32]);
    let throttle = Throttle::new(1);
    let helpers = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: 2_000_000, full: FullCheck { since: 2_000_000, every: 604800 }, quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered };
    for round in 0..2 {
        for s in &raw { s.read_bytes.store(0,Ordering::SeqCst); }
        let r = run_box(&fleet, 1, &owner, &|_| 0, &helpers);
        let read:u64=raw.iter().map(|s|s.read_bytes.load(Ordering::SeqCst)).sum();
        println!("AUDIT round={round} rate=1 burst={} read_bytes={read} rebuilt={} throttled={}",throttle.burst,r.rebuilt,r.throttled);
        assert_eq!(r.rebuilt,0); assert!(read<16*1024, "only headers and bounded metadata may be read: {read}");
    }
}

#[test]
fn full_stripe_padding_cannot_amplify_a_one_byte_bundle() {
    let mut stripe=Stripe{bundle:[0;32],k:255,m:0,piece_len:64<<20,len:1,
        fingerprints:vec![[0;32];255],roots:vec![[0;32];255],signer:[0;32],signature:[0;64],rev:1,holders:vec![]};
    assert!(commonty_storage::shared::check_stripe(&stripe).is_err());
    stripe.piece_len=64;
    assert!(commonty_storage::shared::check_stripe(&stripe).is_ok(),"canonical minimum padding remains valid");
}

#[test]
fn malformed_signed_ratio_cannot_overflow_a_worker(){
    let dir=TempDir::new().unwrap();let (client,_)=Client::init(dir.path(),"owner").unwrap();
    let mut stripe=Stripe{bundle:[0;32],k:u32::MAX,m:1,piece_len:64,len:1,fingerprints:vec![],roots:vec![],signer:[0;32],signature:[0;64],rev:1,holders:vec![]};
    stripe.sign(client.device_key().as_ref());
    assert_eq!(stripe.n(),0);assert!(!stripe.valid(&client.signers()));
}

// A holder that does not answer (a timeout on a slow link) is silent, not
// lost: no copy is rebuilt while it might still hold the piece, which made a
// duplicate of a piece an upload was still writing (storage-boxes VM). One
// that answers without the piece has lost it, and the piece is rebuilt.
#[test]
fn a_holder_that_does_not_answer_is_silent_not_lost() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let raw:Vec<_>=(0..4).map(|_|Arc::new(MemStore::new(1<<40))).collect();
    for (i, s) in raw.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone() as Arc<dyn PieceStore>);
    }
    let signer = c.device_key();
    let data = bytes(2 * 4096, 7);
    let bundle = *blake3::hash(&data).as_bytes();
    let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
    let mut st = Stripe { bundle, k: 2, m: 1, piece_len: len as u64, len: data.len() as u64,
        fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![] };
    for (j, p) in pieces.iter().enumerate() {
        let (file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
        st.fingerprints.push(fp);
        st.roots.push(fp);
        st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
        raw[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
    }
    st.sign(signer.as_ref());
    for s in &raw[..3] {
        s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
    }
    let fleet = c.fleet();
    let owner = c.signers();
    let arbiter = LocalArbiter::from_seed([5; 32]);
    let throttle = Throttle::new(0);
    let helpers = Helpers { spots: 0, arbiter: &arbiter, throttle: &throttle, now: 2_000_000, full: FullCheck { since: 2_000_000, every: 604800 }, quiet: &commonty_storage::repair::Quiet::default(), frames: &commonty_storage::repair::Unmetered };
    let copies = || raw.iter().map(|s| s.list("pieces/").unwrap_or_default().len()).sum::<usize>();
    // the first box does not answer: its piece is not rebuilt
    raw[0].offline.store(true, Ordering::SeqCst);
    let r = run_box(&fleet, 1, &owner, &|_| 0, &helpers);
    assert_eq!(r.rebuilt, 0, "{r:?}");
    assert_eq!(copies(), 2);
    // it answers without the piece: now it is lost, and rebuilt
    raw[0].offline.store(false, Ordering::SeqCst);
    raw[0].delete(&piece_name(&bundle, 2, 1, 0)).unwrap();
    let r = run_box(&fleet, 1, &owner, &|_| 0, &helpers);
    assert_eq!(r.rebuilt, 1, "{r:?}");
}

// A box whose copy has a good header and a changed block is found by its
// siblings' spot check, the boxes' own (the storage Worker sees no stripe),
// and the piece is rebuilt; a round that reads headers alone does not see it.
#[test]
fn a_changed_block_behind_a_good_header_is_found_by_the_spot_check() {
    let dir = TempDir::new().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("laptop"), "laptop").unwrap();
    let raw: Vec<_> = (0..4).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, s) in raw.iter().enumerate() {
        c.attach(i as u64 + 1, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), s.clone() as Arc<dyn PieceStore>);
    }
    let signer = c.device_key();
    let data = bytes(2 * 4096, 7);
    let bundle = *blake3::hash(&data).as_bytes();
    let (len, pieces) = erasure::split(&data, 2, 1).unwrap();
    let mut st = Stripe { bundle, k: 2, m: 1, piece_len: len as u64, len: data.len() as u64,
        fingerprints: vec![], roots: vec![], signer: [0; 32], signature: [0; 64], rev: 1, holders: vec![] };
    for (j, p) in pieces.iter().enumerate() {
        let (mut file, fp) = piece::make(&bundle, j as u32, 2, 1, p);
        st.fingerprints.push(fp);
        st.roots.push(fp);
        st.holders.push(Holder { piece: j as u64, place: j as u64 + 1, gen: 0 });
        if j == 0 {
            // its one block, changed; the header stands
            *file.last_mut().unwrap() ^= 1;
        }
        raw[j].put(&piece_name(&bundle, 2, 1, j as u32), &file).unwrap();
    }
    st.sign(signer.as_ref());
    for s in &raw[..3] {
        s.put(&stripe_name(&bundle, 2, 1), &st.encode()).unwrap();
    }
    let fleet = c.fleet();
    let owner = c.signers();
    let arbiter = LocalArbiter::from_seed([5; 32]);
    let throttle = Throttle::new(0);
    let quiet = commonty_storage::repair::Quiet::default();
    let round = |spots: u32| {
        let h = Helpers { spots, arbiter: &arbiter, throttle: &throttle, now: 2_000_000, full: FullCheck { since: 2_000_000, every: 604800 }, quiet: &quiet, frames: &commonty_storage::repair::Unmetered };
        (1..3).map(|me| run_box(&fleet, me, &owner, &|_| 0, &h).rebuilt).sum::<usize>()
    };
    assert_eq!(round(0), 0);
    assert_eq!(round(1), 1);
}

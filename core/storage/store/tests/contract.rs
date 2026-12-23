//! What commonty-storage promises its dependents: keys that come back from
//! the recovery key alone, sealed things that open only with their key and
//! their name, pieces and stripe records that refuse any changed byte, any k
//! pieces rebuild a bundle, and boxes that hold nothing readable.

use commonty_storage::boxes::{DirStore, MemStore, PieceStore, Scoped};
use commonty_storage::client::Client;
use commonty_storage::crypto::{chunk_id, open, open_chunk, seal, seal_chunk};
use commonty_storage::keys::{
    box_seal_public, box_unseal, seal_to, verify, DeviceKey, FileDeviceKey, KeySigner, Keys,
    Signers,
};
use commonty_storage::stripe::{hex, parse_stripe_name, piece_name, stripe_name, unhex, Stripe};
use commonty_storage::{erasure, piece, Error};
use commonty_storage_core::durable::Holder;
use std::sync::Arc;

// deterministic bytes that do not compress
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

#[test]
fn the_recovery_key_gives_back_the_same_owner_and_refuses_a_typo() {
    let keys = Keys::from_master([7; 32]);
    let text = keys.recovery_key();
    let back = Keys::from_recovery(&text).unwrap();
    assert_eq!(back.owner(), keys.owner());
    assert_eq!(back.master(), keys.master());
    assert_eq!(back.fingerprint(), keys.fingerprint());
    // spaces around it do not matter, a changed letter does
    assert!(Keys::from_recovery(&format!("  {text}  ")).is_ok());
    let mut typo: Vec<char> = text.chars().collect();
    let at = typo.len() - 3;
    typo[at] = if typo[at] == 'A' { 'B' } else { 'A' };
    let typo: String = typo.into_iter().collect();
    assert!(matches!(Keys::from_recovery(&typo), Err(Error::BadRecoveryKey)));
    for junk in ["", "hello", &text[..text.len() / 2]] {
        assert!(matches!(Keys::from_recovery(junk), Err(Error::BadRecoveryKey)));
    }
}

#[test]
fn an_owner_signature_verifies_for_that_message_and_key_only() {
    let keys = Keys::from_master([1; 32]);
    let other = Keys::from_master([2; 32]);
    let sig = keys.sign(b"message");
    assert!(verify(&keys.owner(), b"message", &sig));
    assert!(!verify(&keys.owner(), b"messagf", &sig));
    assert!(!verify(&other.owner(), b"message", &sig));
    let mut bent = sig;
    bent[40] ^= 1;
    assert!(!verify(&keys.owner(), b"message", &bent));
    // a key that is not a point, or all ones, never verifies
    assert!(!verify(&[0xff; 32], b"message", &sig));
}

#[test]
fn sealed_data_opens_only_with_its_key_and_its_associated_data() {
    let key = [3; 32];
    let sealed = seal(&key, b"aad", b"secret").unwrap();
    assert_eq!(open(&key, b"aad", &sealed).unwrap(), b"secret");
    assert!(open(&[4; 32], b"aad", &sealed).is_err());
    assert!(open(&key, b"other", &sealed).is_err());
    let mut bent = sealed.clone();
    bent[30] ^= 1;
    assert!(open(&key, b"aad", &bent).is_err());
    for n in 0..sealed.len() {
        assert!(open(&key, b"aad", &sealed[..n]).is_err());
    }
    // a fresh nonce each time: the same plaintext never seals the same
    assert_ne!(sealed, seal(&key, b"aad", b"secret").unwrap());
}

#[test]
fn a_chunk_opens_bit_for_bit_and_only_under_its_own_name() {
    let (key, naming) = ([5; 32], [6; 32]);
    for plain in [data(100_000, 1), vec![b'a'; 200_000], vec![]] {
        let id = chunk_id(&naming, &plain);
        let sealed = seal_chunk(&key, &id, &plain).unwrap();
        let mut out = vec![0; plain.len()];
        open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut out).unwrap();
        assert_eq!(out, plain);
        // another name, or the wrong key
        let other = chunk_id(&naming, b"something else");
        assert!(open_chunk(&key, &naming, &other, &mut sealed.clone(), &mut out).is_err());
        assert!(open_chunk(&[9; 32], &naming, &id, &mut sealed.clone(), &mut out).is_err());
    }
    // sealed honestly under a name that is not its content's: refused on open
    let plain = data(5_000, 2);
    let lie = chunk_id(&naming, b"the chunk the manifest meant");
    let sealed = seal_chunk(&key, &lie, &plain).unwrap();
    let mut out = vec![0; plain.len()];
    assert!(matches!(
        open_chunk(&key, &naming, &lie, &mut sealed.clone(), &mut out),
        Err(Error::Tampered(_))
    ));
    assert!(out.iter().all(|&b| b == 0));
    // a chunk that grows past its recorded size is refused, not written out
    let big = vec![0u8; 500_000];
    let id = chunk_id(&naming, &big);
    let sealed = seal_chunk(&key, &id, &big).unwrap();
    let mut small = vec![0; 1_000];
    assert!(open_chunk(&key, &naming, &id, &mut sealed.clone(), &mut small).is_err());
}

#[test]
fn what_is_sealed_to_a_device_or_a_box_opens_there_alone() {
    let dev = FileDeviceKey::from_secret([11; 32]);
    let stranger = FileDeviceKey::from_secret([12; 32]);
    let sealed = seal_to(&dev.seal_public(), b"generation keys").unwrap();
    assert_eq!(dev.unseal(&sealed).unwrap(), b"generation keys");
    assert!(stranger.unseal(&sealed).is_err());
    assert!(dev.unseal(&sealed[..sealed.len() - 1]).is_err());

    // a box knowing only its public signing key can be sealed to
    let box_key = dev.signing_key();
    let to = box_seal_public(&KeySigner::public(&dev)).unwrap();
    let sealed = seal_to(&to, b"for the box").unwrap();
    assert_eq!(box_unseal(&box_key, &sealed).unwrap(), b"for the box");
    assert!(box_unseal(&stranger.signing_key(), &sealed).is_err());
}

#[test]
fn any_k_pieces_rebuild_the_bundle_and_fewer_are_refused() {
    let bundle = data(100_003, 3);
    let (k, m) = (3, 2);
    let (len, pieces) = erasure::split(&bundle, k, m).unwrap();
    assert_eq!(pieces.len(), k + m);
    for a in 0..k + m {
        for b in a + 1..k + m {
            let have: Vec<Option<Vec<u8>>> = pieces
                .iter()
                .enumerate()
                .map(|(i, p)| (i != a && i != b).then(|| p.clone()))
                .collect();
            let restored = erasure::restore_data(&have, k, m, len).unwrap();
            assert_eq!(erasure::join(&restored, k, bundle.len()), bundle);
            assert_eq!(erasure::restore(&have, k, m, len).unwrap(), pieces);
        }
    }
    let two: Vec<Option<Vec<u8>>> = pieces
        .iter()
        .enumerate()
        .map(|(i, p)| (i < 2).then(|| p.clone()))
        .collect();
    assert!(matches!(
        erasure::restore_data(&two, k, m, len),
        Err(Error::NotEnoughPieces { have: 2, need: 3 })
    ));
    assert!(matches!(erasure::split(&bundle, 0, 1), Err(Error::BadRatio)));
    assert!(matches!(erasure::split(&bundle, 200, 100), Err(Error::BadRatio)));
}

#[test]
fn a_piece_reads_back_only_whole_and_unchanged() {
    let body = data(200_000, 4);
    let (file, fp) = piece::make(&[8; 32], 1, 2, 1, &body);
    let (h, got) = piece::verify(&file, &fp).unwrap();
    assert_eq!(got, &body[..]);
    assert_eq!((h.bundle, h.index, h.k, h.m), ([8; 32], 1, 2, 1));
    assert_eq!(file.len(), piece::header_size_for(body.len() as u64) + body.len());
    for at in [0, 100, h.size() + 10, file.len() - 1] {
        let mut bent = file.clone();
        bent[at] ^= 1;
        assert!(piece::verify(&bent, &fp).is_err(), "byte {at}");
    }
    assert!(piece::verify(&file, &[0; 32]).is_err());
    for n in [0, 10, piece::fixed_size(), h.size(), file.len() - 1] {
        assert!(piece::verify(&file[..n], &fp).is_err(), "{n} bytes");
    }
}

fn stripe(keys: &Keys) -> Stripe {
    let mut s = Stripe {
        bundle: [9; 32],
        k: 2,
        m: 1,
        piece_len: 64,
        len: 100,
        fingerprints: vec![[1; 32], [2; 32], [3; 32]],
        roots: vec![[4; 32], [5; 32], [6; 32]],
        signer: [0; 32],
        signature: [0; 64],
        rev: 1,
        holders: vec![Holder { piece: 0, place: 10, gen: 1 }],
    };
    s.sign(keys.signer());
    s
}

#[test]
fn a_stripe_record_holds_its_signature_through_encoding_and_moves_of_its_holders() {
    let keys = Keys::from_master([21; 32]);
    let signers = Signers::root(keys.owner());
    let s = stripe(&keys);
    assert!(s.valid(&signers));
    let back = Stripe::decode(&s.encode()).unwrap();
    assert_eq!(back, s);
    assert!(back.valid(&signers));
    // where the pieces are is not signed: repair can move them
    let mut moved = back.clone();
    moved.holders.push(Holder { piece: 1, place: 11, gen: 1 });
    moved.rev = 2;
    assert!(moved.valid(&signers));
    assert_eq!(moved.content_commitment(), s.content_commitment());
    // what the owner signed is
    let mut bent = s.clone();
    bent.fingerprints[1] = [7; 32];
    assert!(!bent.valid(&signers));
    let mut bent = s.clone();
    bent.len += 1;
    assert!(!bent.valid(&signers));
    // nor does another owner's key count
    let stranger = stripe(&Keys::from_master([22; 32]));
    assert!(!stranger.valid(&signers));
}

#[test]
fn a_damaged_stripe_record_is_refused_never_a_panic() {
    let enc = stripe(&Keys::from_master([23; 32])).encode();
    for n in 0..enc.len() {
        assert!(Stripe::decode(&enc[..n]).is_err(), "{n} bytes");
    }
    let mut huge = enc.clone();
    // the fingerprint count, made enormous
    huge[18 + 32 + 4 + 4 + 8 + 8..18 + 32 + 4 + 4 + 8 + 8 + 8].copy_from_slice(&u64::MAX.to_le_bytes());
    assert!(Stripe::decode(&huge).is_err());
    assert!(Stripe::decode(&data(500, 5)).is_err());
}

#[test]
fn blob_names_are_stable_and_parse_back() {
    let bundle = [0xab; 32];
    let h = hex(&bundle);
    assert_eq!(unhex(&h), Some(bundle));
    assert_eq!(piece_name(&bundle, 2, 1, 0), format!("pieces/ab/{h}.2-1.0"));
    assert_eq!(stripe_name(&bundle, 2, 1), format!("stripes/{h}.2-1"));
    assert_eq!(parse_stripe_name(&stripe_name(&bundle, 4, 2)), Some((bundle, 4, 2)));
    for bad in ["stripes/zz.2-1", "pieces/ab", "stripes/", &format!("stripes/{h}.2"), &format!("stripes/{h}.x-1")] {
        assert_eq!(parse_stripe_name(bad), None, "{bad}");
    }
    assert_eq!(unhex(&h[..62]), None);
    assert_eq!(unhex(&"g".repeat(64)), None);
}

#[test]
fn stores_refuse_names_that_leave_them() {
    let dir = tempfile::tempdir().unwrap();
    let disk = DirStore::create(&dir.path().join("box")).unwrap();
    let mem = MemStore::new(1 << 20);
    let stores: [&dyn PieceStore; 2] = [&disk, &mem];
    for s in stores {
        for name in ["../x", "/etc/passwd", "a//b", "a/./b", "a\\b", "a\0b", "", "a/"] {
            assert!(s.put(name, b"x").is_err(), "{name:?}");
        }
        s.put("pieces/ab/c", b"hello world").unwrap();
        assert_eq!(s.get("pieces/ab/c").unwrap(), b"hello world");
        assert_eq!(s.get_range("pieces/ab/c", 6, 100).unwrap(), b"world");
        assert_eq!(s.list("pieces/").unwrap(), vec!["pieces/ab/c".to_string()]);
        s.delete("pieces/ab/c").unwrap();
        assert!(!s.exists("pieces/ab/c").unwrap());
    }
    assert!(!dir.path().join("x").exists());
}

#[test]
fn owners_on_one_box_never_see_each_others_blobs() {
    let disk: Arc<dyn PieceStore> = Arc::new(MemStore::new(1 << 20));
    let a = Scoped::new(disk.clone(), &[1; 32]);
    let b = Scoped::new(disk.clone(), &[2; 32]);
    a.put("index/x", b"a's").unwrap();
    b.put("index/x", b"b's").unwrap();
    assert_eq!(a.get("index/x").unwrap(), b"a's");
    assert_eq!(b.get("index/x").unwrap(), b"b's");
    assert_eq!(a.list("index/").unwrap(), vec!["index/x".to_string()]);
    b.delete("index/x").unwrap();
    assert_eq!(a.get("index/x").unwrap(), b"a's");
}

#[test]
fn boxes_hold_neither_file_names_nor_bytes_and_the_recovery_key_reads_them_back() {
    let dir = tempfile::tempdir().unwrap();
    let (mut c, recovery) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    c.clock = Some(1_000_000);
    let boxes: Vec<Arc<MemStore>> = (0..3).map(|_| Arc::new(MemStore::new(1 << 40))).collect();
    for (i, b) in boxes.iter().enumerate() {
        c.attach(100 + i as u64, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
    }
    let name = "plans/zebra-giraffe-secret.txt";
    let body = data(300_000, 6);
    c.put(name, &body).unwrap();
    c.sync().unwrap();
    let window = &body[1000..1032];
    for b in &boxes {
        for n in b.list("").unwrap() {
            assert!(!n.contains("zebra"), "{n}");
            let blob = b.get(&n).unwrap();
            assert!(!blob.windows(5).any(|w| w == b"zebra"), "{n}");
            assert!(!blob.windows(window.len()).any(|w| w == window), "{n}");
        }
    }
    drop(c);
    let mut r = Client::recover(&dir.path().join("new"), "phone", &recovery).unwrap();
    for (i, b) in boxes.iter().enumerate() {
        r.attach(100 + i as u64, &format!("r{i}"), &format!("h{i}"), &format!("b{i}"), b.clone());
    }
    r.sync().unwrap();
    assert_eq!(r.get(name).unwrap(), body);
}

#[test]
fn a_write_over_read_copies_lands_whole_or_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let (mut c, _) = Client::init(&dir.path().join("dev"), "laptop").unwrap();
    let first = c.put("f", b"one").unwrap();
    let second = c.put_over("f", b"two", Some(first), &[]).unwrap();
    assert_eq!(c.heads_of("f").iter().map(|v| v.id).collect::<Vec<_>>(), [second]);
    assert!(c.put_over("f", b"stale", Some(first), &[]).is_err(), "made from a version since replaced");
    assert_eq!(c.get("f").unwrap(), b"two");
}

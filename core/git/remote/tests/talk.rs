// Collaboration batches as stored (talk.rs): sealed, opened only as signed,
// compressed without becoming a bomb, numbered by the counter's ticket and
// stamped for one batch alone.

use commonty_git::talk::{self, Counter};
use commonty_git_core::collab::*;
use commonty_git_core::wire::Out;
use commonty_storage::keys::{KeySigner, Signers};
use ed25519_dalek::{Signer, SigningKey};

const RID: [u8; 16] = [3; 16];

fn sk(n: u8) -> SigningKey {
    SigningKey::from_bytes(&[n; 32])
}

fn pk(n: u8) -> Key {
    sk(n).verifying_key().to_bytes()
}

// account `owner` (its root) with device `dev`
fn account(owner: u8, dev: u8) -> impl Fn(&Key) -> Signers {
    move |k: &Key| {
        if *k == pk(owner) {
            Signers { owner: pk(owner), root: Some(pk(owner)), devices: vec![pk(dev)], left: Default::default() }
        } else {
            Signers { owner: *k, root: None, devices: vec![], left: Default::default() }
        }
    }
}

fn comment(text: &str) -> Body {
    Body::Comment { thread: 7, text: text.as_bytes().to_vec() }
}

#[test]
fn a_batch_opens_only_as_signed() {
    let b = talk::seal(&RID, &pk(1), true, &sk(2), 100, None, &[comment("Me too")]).unwrap();
    let o = talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap();
    assert_eq!(o.author, pk(1));
    assert_eq!(o.records, vec![comment("Me too")]);
    // another repository, another space, a device the account does not list
    assert!(talk::open(&b, &[4; 16], &pk(1), &account(1, 2)).is_err());
    assert!(talk::open(&b, &RID, &pk(9), &account(1, 2)).is_err());
    assert!(talk::open(&b, &RID, &pk(1), &account(1, 5)).is_err());
    for i in 0..b.len() {
        let mut bad = b.clone();
        bad[i] ^= 1;
        assert!(talk::open(&bad, &RID, &pk(1), &account(1, 2)).is_err(), "byte {i}");
    }
    // written into someone else's space, it names its author
    let b = talk::seal(&RID, &pk(1), false, &sk(2), 100, None, &[comment("hi")]).unwrap();
    assert_eq!(talk::open(&b, &RID, &pk(8), &account(1, 2)).unwrap().author, pk(1));
}

#[test]
fn long_text_is_compressed_and_short_is_not() {
    let long = "This crashes on start when the config file is missing. ".repeat(20);
    let b = talk::seal(&RID, &pk(1), true, &sk(2), 100, None, &[comment(&long)]).unwrap();
    let o = talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap();
    assert!(o.header.compressed && b.len() < long.len() / 4);
    let b = talk::seal(&RID, &pk(1), true, &sk(2), 100, None, &[comment("ok")]).unwrap();
    assert!(!talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap().header.compressed);
}

// a batch with these bytes as its records, signed as its device would
fn signed_raw(compressed: bool, stored: &[u8]) -> Vec<u8> {
    let mut o = Out::default();
    let d = pk(2);
    write_header(&Header { compressed, author: None, device: [d[0], d[1], d[2], d[3]], time: 1, stamp: None }, &mut o);
    o.raw(stored);
    let sig = Signer::sign(&sk(2), &signed_message(&RID, &pk(1), &o.buf)).to_bytes();
    o.raw(&sig);
    o.buf
}

#[test]
fn a_bomb_never_expands() {
    // 64 MB of comments squeezed into a few kilobytes, as a signed batch
    let mut plain = Vec::new();
    while plain.len() < 64 << 20 {
        plain.extend_from_slice(&encode_records(&[comment(&"a".repeat(60000))]));
    }
    let packed = zstd::bulk::compress(&plain, 19).unwrap();
    assert!(packed.len() < 1 << 20);
    let b = signed_raw(true, &packed);
    let e = talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap_err();
    assert!(e.contains("decompress"), "{e}");
    assert!(talk::decompress(&packed).is_none());
    // and a frame that does not say its size is refused too
    let mut c = zstd::stream::Encoder::new(Vec::new(), 3).unwrap();
    c.include_contentsize(false).unwrap();
    std::io::Write::write_all(&mut c, &encode_records(&[comment("hi")])).unwrap();
    let unsized_ = c.finish().unwrap();
    assert!(talk::decompress(&unsized_).is_none());
}

struct Fake(SigningKey, std::cell::Cell<u64>);

impl Counter for Fake {
    fn number(&self, rid: &[u8; 16], subject: &[u8; 32]) -> Result<(u64, [u8; 64]), String> {
        let n = self.1.get() + 1;
        self.1.set(n);
        Ok((n, Signer::sign(&self.0, &number_message(rid, n, subject)).to_bytes()))
    }
}

#[test]
fn an_issue_counts_only_with_the_counters_ticket() {
    let names = sk(50);
    let counter = Fake(names.clone(), std::cell::Cell::new(41));
    let op = talk::numbered(&counter, &RID, &pk(1), Kind::Issue, "Crash on start", "It crashes.", None).unwrap();
    assert_eq!(op.number, 42);
    assert!(talk::ticket_ok(&pk(50), &RID, &pk(1), &op));
    // a ticket for one author, repository or number fits no other
    assert!(!talk::ticket_ok(&pk(50), &RID, &pk(9), &op));
    assert!(!talk::ticket_ok(&pk(50), &[5; 16], &pk(1), &op));
    let mut moved = op.clone();
    moved.number = 43;
    assert!(!talk::ticket_ok(&pk(50), &RID, &pk(1), &moved));
    let b = talk::seal(&RID, &pk(1), true, &sk(2), 100, None, &[Body::Open(op.clone()), Body::Open(moved), comment("first")]).unwrap();
    let o = talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap();
    let recs = talk::recs(&o, &RID, &b, Some(&pk(50)), None);
    assert_eq!(recs.len(), 2);
    assert!(matches!(&recs[0].body, Body::Open(x) if x.number == 42));
    assert!(talk::numbered(&counter, &RID, &pk(1), Kind::Issue, "two\nlines", "", None).is_err());
}

#[test]
fn a_stamp_is_for_its_own_batch_alone() {
    let names = sk(50);
    let record = [6u8; 32];
    let recs = [Body::Set(Set { thread: 0, field: Field::Block, key: vec![9; 32], seq: 1, value: vec![1] })];
    // the batch the Worker stamped: its header (stamp aside) and records
    let stamped = |time: u64, author: u8, dev: u8, stamp: Option<(u64, [u8; 64])>| {
        talk::seal(&RID, &pk(author), true, &sk(dev), time, stamp, &recs).unwrap()
    };
    let bare = stamped(100, 1, 2, None);
    let (h, stored, _) = split_batch(&bare).unwrap();
    let hash = talk::stamp_hash(&RID, &pk(1), &h, stored);
    let sig = Signer::sign(&names, &stamp_message(&record, 4, &hash)).to_bytes();
    let b = stamped(100, 1, 2, Some((4, sig)));
    let o = talk::open(&b, &RID, &pk(1), &account(1, 2)).unwrap();
    assert_eq!(talk::recs(&o, &RID, &b, Some(&pk(50)), Some(&record))[0].stamp, Some(4));
    // the same stamp on another time, author, device or index: not stamped
    for (b, space, acct) in [
        (stamped(101, 1, 2, Some((4, sig))), pk(1), account(1, 2)),
        (stamped(100, 3, 4, Some((4, sig))), pk(3), account(3, 4)),
        (stamped(100, 1, 2, Some((5, sig))), pk(1), account(1, 2)),
    ] {
        let o = talk::open(&b, &RID, &space, &acct).unwrap();
        assert_eq!(talk::recs(&o, &RID, &b, Some(&pk(50)), Some(&record))[0].stamp, None);
    }
    // nor for another access record or repository
    assert_eq!(talk::recs(&o, &RID, &b, Some(&pk(50)), Some(&[7; 32]))[0].stamp, None);
    assert_eq!(talk::recs(&o, &[8; 16], &b, Some(&pk(50)), Some(&record))[0].stamp, None);
}

#[test]
fn a_device_key_seals_too() {
    let dev = commonty_storage::keys::FileDeviceKey::from_secret([2; 32]);
    let d = KeySigner::public(&dev);
    let b = talk::seal(&RID, &pk(1), true, &dev, 1, None, &[comment("x")]).unwrap();
    let acct = move |k: &Key| Signers { owner: *k, root: Some(pk(1)), devices: vec![d], left: Default::default() };
    assert!(talk::open(&b, &RID, &pk(1), &acct).is_ok());
}

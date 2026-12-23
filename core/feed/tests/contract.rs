//! What the feed promises: a stored name gives its space and topic by one
//! fixed rule, and hostile names give none; a change has one id on every box;
//! frames read back exactly as written and a damaged one is refused, never a
//! panic; signals and previews open only for the key and use they were for.

use commonty_feed::notify::{self, Label};
use commonty_feed::wire::{self, Follow, Frame, Want, MOST, MOST_RECORDS};
use commonty_feed::{change_id, open_signal, parse_signal, prefix_ok, seal_signal, socket_message, split, topic_of, SpaceId, Topic, ALPN};
use ed25519_dalek::{Signer, SigningKey};

const TOPICS: [Topic; 7] = [Topic::Files, Topic::Mail, Topic::Git, Topic::Ci, Topic::Shared, Topic::Account, Topic::Notice];

fn own() -> String {
    format!("o/{}/", "ab".repeat(32))
}

#[test]
fn the_protocol_and_space_ids_never_change() {
    assert_eq!(ALPN, b"commonty/feed/1");
    let a = SpaceId::of(&own());
    assert_eq!(a, SpaceId::of(&own()));
    assert_ne!(a, SpaceId::of("s/r/photos/a/"));
    // a fixed id: boxes and devices built apart must agree on it
    assert_eq!(hex::encode(SpaceId::of("s/r/photos/a/").0), hex::encode(blake3::derive_key("commonty feed space v1", b"s/r/photos/a/")));
}

#[test]
fn topics_keep_their_byte() {
    for (i, t) in TOPICS.iter().enumerate() {
        assert_eq!(*t as u8, i as u8 + 1);
        assert_eq!(Topic::from(*t as u8), Some(*t));
        assert!(!t.words().is_empty());
    }
    assert_eq!(Topic::from(0), None);
    assert_eq!(Topic::from(8), None);
    assert_eq!(Topic::from(255), None);
}

#[test]
fn hostile_names_give_no_space_and_never_panic() {
    let o = own();
    assert_eq!(split(&format!("{o}index/x")), Some((o.as_str(), "index/x")));
    assert_eq!(topic_of(&format!("{o}account-head")), Some((o.as_str(), Topic::Account)));
    for bad in [
        "", "o/", "s/", "o//index", "o/AB/x", &format!("o/{}/", "AB".repeat(32)), &format!("o/{}x/i", "ab".repeat(32)),
        "s/a/b/", "s/a/../c/d", "s/./b/c/d", "s//b/c/d", "s/a b/c/d/e", "s/ä/b/c/d", "x/a/b/c/d", "/o/ab/", "s/a/b/c",
    ] {
        assert!(split(bad).is_none() || !prefix_ok(bad), "{bad}");
        assert!(topic_of(bad).is_none(), "{bad}");
    }
    let long = format!("s/{}/b/c/d", "x".repeat(129));
    assert!(split(&long).is_none());
    // odd bytes anywhere, cut at every char boundary: an answer or none, no panic
    let s = "s/r/photos/ä\u{0}b/head/ö";
    for (i, _) in s.char_indices() {
        let _ = split(&s[..i]);
        let _ = topic_of(&s[i..]);
    }
}

#[test]
fn a_change_has_one_id_bound_to_its_name_and_body() {
    let id = change_id("o/x/index/a", b"body");
    assert_eq!(id, change_id("o/x/index/a", b"body"));
    assert_ne!(id, change_id("o/x/index/a", b"bodx"));
    assert_ne!(id, change_id("o/x/index/b", b"body"));
    // the name's length is bound, so moving bytes between name and body tells
    assert_ne!(change_id("ab", b"c"), change_id("a", b"bc"));
}

#[test]
fn a_sealed_signal_opens_only_for_its_device_and_only_as_sent() {
    let secret = [7u8; 32];
    let public = crypto_box::SecretKey::from_bytes(secret).public_key().to_bytes();
    let space = SpaceId::of(&own());
    for t in TOPICS {
        let sealed = seal_signal(&public, &space, u64::MAX, t).unwrap();
        assert_eq!(open_signal(&secret, &sealed), Some((space, u64::MAX, t)));
        assert_eq!(open_signal(&[8u8; 32], &sealed), None);
        assert_eq!(open_signal(&secret, &sealed[..sealed.len() - 1]), None);
    }
    let mut plain = space.0.to_vec();
    plain.extend_from_slice(&1u64.to_le_bytes());
    plain.push(9);
    assert_eq!(parse_signal(&plain), None, "no such topic");
    assert_eq!(parse_signal(&plain[..40]), None);
    assert_eq!(parse_signal(&[]), None);
}

#[test]
fn a_frame_cut_short_or_padded_is_refused() {
    let frames = [
        Frame::Followed { space: SpaceId([1; 32]), ok: false, run: 2, seq: 3 },
        Frame::Signal { space: SpaceId([1; 32]), seq: 3, topic: Topic::Notice },
        Frame::Gap { space: SpaceId([1; 32]), run: 2, seq: 3 },
        Frame::Interest { spaces: vec![SpaceId([1; 32]), SpaceId([2; 32])], present: vec![[9; 32]] },
        Frame::Origin { prefix: own(), topic: Topic::Files, change: [7; 16] },
        Frame::Records(vec![b"a".to_vec(), vec![]]),
    ];
    for f in frames {
        let b = f.encode();
        assert_eq!(Frame::decode(&b).unwrap(), f);
        for n in 0..b.len() {
            assert!(Frame::decode(&b[..n]).is_err(), "{f:?} cut to {n}");
        }
        let mut long = b.clone();
        long.push(0);
        assert!(Frame::decode(&long).is_err());
    }
    for tag in 0..=255u8 {
        let _ = Frame::decode(&[tag, 0xff, 0xff, 0xff, 0xff, 0, 0, 0]);
    }
}

#[test]
fn a_follow_signed_by_its_device_stands_and_any_change_breaks_it() {
    let device = SigningKey::from_bytes(&[4; 32]);
    let mut f = Follow {
        to: [1; 32],
        device: device.verifying_key().to_bytes(),
        seal: [2; 32],
        time: 1_700_000_000,
        nonce: [3; 16],
        push: vec![],
        wants: vec![Want { prefix: own(), run: 1, seq: 2, proof: None }],
        sig: [0; 64],
    };
    f.sign(&|m| device.sign(m).to_bytes(), &|_, _| None);
    let Frame::Follow(mut back) = Frame::decode(&Frame::Follow(f.clone()).encode()).unwrap() else { panic!("not a follow") };
    assert!(back.verify());
    let changes: [fn(&mut Follow); 5] = [
        |f| f.to[0] ^= 1,
        |f| f.seal[0] ^= 1,
        |f| f.time += 1,
        |f| f.wants[0].seq += 1,
        |f| f.device = SigningKey::from_bytes(&[5; 32]).verifying_key().to_bytes(),
    ];
    for change in changes {
        let mut g = f.clone();
        change(&mut g);
        assert!(!g.verify());
    }
}

#[tokio::test]
async fn a_frame_over_the_limit_is_refused_before_its_body_is_read() {
    let mut b = ((MOST + 1) as u32).to_le_bytes().to_vec();
    b.extend_from_slice(&[0; 16]);
    assert!(wire::read(&mut b.as_slice()).await.is_err());
    let f = Frame::Signal { space: SpaceId([3; 32]), seq: 1, topic: Topic::Mail };
    let mut out = vec![];
    wire::write(&mut out, &f).await.unwrap();
    assert_eq!(wire::read(&mut out.as_slice()).await.unwrap(), f);
}

#[test]
fn records_are_packed_in_order_into_frames_under_the_limit() {
    let mut recs: Vec<Vec<u8>> = (0..200u32).map(|i| i.to_le_bytes().to_vec()).collect();
    recs.insert(50, vec![1; MOST]);
    recs.push(vec![2; MOST / 3]);
    recs.push(vec![3; MOST / 3]);
    recs.push(vec![4; MOST / 3]);
    let frames = wire::record_frames(recs.clone());
    let mut kept = vec![];
    for f in frames {
        assert!(f.encode().len() + 4 <= MOST);
        let Frame::Records(r) = f else { panic!("not records") };
        assert!(!r.is_empty() && r.len() <= MOST_RECORDS);
        kept.extend(r);
    }
    recs.remove(50);
    assert_eq!(kept, recs, "all but the one too large, in order");
}

#[test]
fn a_preview_seal_opens_only_with_its_key_and_its_use() {
    let (secret, public) = notify::generate();
    assert_eq!(notify::public(&secret), Some(public));
    let sealed = notify::seal(&public, Label::Mail, b"from bob").unwrap();
    assert_eq!(sealed.len(), b"from bob".len() + notify::OVERHEAD);
    assert_eq!(notify::open(&secret, Label::Mail, &sealed).unwrap().as_slice(), b"from bob");
    assert!(notify::open(&secret, Label::Preview, &sealed).is_none());
    assert!(notify::open(&secret, Label::Wake, &sealed).is_none());
    for n in [0, 1, notify::OVERHEAD - 1, notify::OVERHEAD] {
        assert!(notify::open(&secret, Label::Mail, &sealed[..n]).is_none());
    }
    assert_eq!(notify::public(&[0; 32]), None, "zero is no key");
    assert!(notify::seal(&public[..64], Label::Mail, b"x").is_none());
}

#[test]
fn the_socket_message_binds_origin_device_and_challenge() {
    let m = socket_message("https://storage.example", &[0xcd; 32], "c1");
    assert_eq!(m, format!("commonty feed socket v1\nhttps://storage.example\n{}\nc1", "cd".repeat(32)).into_bytes());
    assert_ne!(m, socket_message("https://other.example", &[0xcd; 32], "c1"));
}

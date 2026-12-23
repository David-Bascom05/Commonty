//! What commonty-mail promises: a sealed message opens only with its mail
//! key, whole and in order; its summary opens without the body; the wire
//! forms are stable and refuse hostile bytes with an error, never a panic;
//! the inbox index round trips and merges without losing a mark.

use commonty_mail::index::{Entry, Filter, Index};
use commonty_mail::keys::{mail_public, mail_secret};
use commonty_mail::member::{hex, unhex};
use commonty_mail::open::{open_mail, Me};
use commonty_mail::sealed::*;
use commonty_mail::summary::{seal_from_hold, Envelope, Proof, Summary};
use commonty_mail_core::stream::{MOST_PIECES, PIECE};
use ed25519_dalek::SigningKey;

fn pair(n: u8) -> (Key, Key) {
    let secret = [n; 32];
    (secret, public_of(&secret).unwrap())
}

#[test]
fn a_sealed_message_opens_only_with_its_key() {
    let (sk, pk) = pair(1);
    let s = seal(&pk, 3, b"sum", b"hello").unwrap();
    assert_eq!(s.head.gen, 3);
    assert_eq!(open(&sk, &s).unwrap(), (b"sum".to_vec(), b"hello".to_vec()));
    assert!(open(&pair(2).0, &s).is_err());
}

#[test]
fn a_generations_mail_key_opens_what_was_sealed_to_its_public_half() {
    let g = commonty_storage::keys::Keys::from_master([5; 32]).gen0();
    let public = mail_public(&g).unwrap();
    assert_eq!(public, public_of(&mail_secret(&g)).unwrap());
    let s = seal(&public, 0, b"", b"to the inbox").unwrap();
    assert_eq!(open(&mail_secret(&g), &s).unwrap().1, b"to the inbox");
}

#[test]
fn streaming_in_any_chunks_seals_the_same_message() {
    let (sk, pk) = pair(3);
    let raw: Vec<u8> = (0..PIECE as usize + 7).map(|i| i as u8).collect();
    let mut w = Sealer::new(&pk, 0, b"s").unwrap();
    for chunk in raw.chunks(100_003) {
        w.write(chunk).unwrap();
    }
    let s = w.finish().unwrap();
    assert_eq!(s.pieces.len(), 2);

    let mut o = Opener::new(&sk, &s.head).unwrap();
    let (a, last_a) = o.next(&s.pieces[0]).unwrap();
    assert!(!last_a && !o.done());
    let (b, last_b) = o.next(&s.pieces[1]).unwrap();
    assert!(last_b && o.done());
    assert_eq!([a, b].concat(), raw);
    assert!(o.next(&s.pieces[1]).is_err());
}

#[test]
fn the_summary_opens_without_the_body() {
    let (sk, pk) = pair(4);
    let s = seal(&pk, 0, b"{\"subject\":\"hi\"}", b"body").unwrap();
    assert_eq!(open_summary(&sk, &s.head).unwrap(), b"{\"subject\":\"hi\"}");
    assert!(open_summary(&pair(5).0, &s.head).is_err());
}

#[test]
fn the_head_wire_format_is_magic_id_gen_enc_then_summary() {
    let h = Head {
        id: [7; 16],
        gen: 0x0102,
        enc: [9; 32],
        summary: b"abc".to_vec(),
    };
    let e = h.encode();
    assert_eq!(&e[..8], b"CTYMAIL1");
    assert_eq!(&e[8..24], &[7; 16]);
    assert_eq!(&e[24..32], &0x0102u64.to_le_bytes());
    assert_eq!(&e[32..64], &[9; 32]);
    assert_eq!(&e[64..72], &3u64.to_le_bytes());
    assert_eq!(&e[72..], b"abc");
    assert_eq!(Head::decode(&e).unwrap(), h);

    let s = Sealed {
        head: h,
        pieces: vec![b"p".to_vec()],
    };
    assert_eq!(Sealed::decode(&s.encode()).unwrap(), s);
}

#[test]
fn hostile_wire_bytes_are_refused_not_panicked_on() {
    let head = Head {
        id: [0; 16],
        gen: 0,
        enc: [0; 32],
        summary: vec![],
    }
    .encode();
    let many = [head.as_slice(), &(MOST_PIECES + 1).to_le_bytes()].concat();
    assert_eq!(Sealed::decode(&many).unwrap_err(), Error::TooLarge);
    let huge = [head.as_slice(), &1u64.to_le_bytes(), &u64::MAX.to_le_bytes()].concat();
    assert!(matches!(Sealed::decode(&huge), Err(Error::Malformed(_))));

    let (_, pk) = pair(6);
    let e = seal(&pk, 0, b"x", b"y").unwrap().encode();
    for n in 0..e.len() {
        assert!(Sealed::decode(&e[..n]).is_err());
    }
    let mut x = 0u8;
    for _ in 0..200 {
        let junk: Vec<u8> = (0..97)
            .map(|_| {
                x = x.wrapping_mul(73).wrapping_add(41);
                x
            })
            .collect();
        assert!(Sealed::decode(&junk).is_err());
        assert!(Envelope::decode(&junk).is_err());
        assert!(Index::decode(&junk).is_none());
    }
}

#[test]
fn the_envelope_round_trips_each_proof_and_refuses_unknown_ones() {
    for proof in [
        Proof::None,
        Proof::Hold {
            key: [1; 32],
            sig: [2; 64],
        },
        Proof::Member {
            account: [3; 32],
            device: [4; 32],
            sig: [5; 64],
        },
    ] {
        let env = Envelope {
            json: b"{}".to_vec(),
            proof,
        };
        let b = env.encode();
        assert_eq!(&b[..8], b"CTYSUM1\0");
        assert_eq!(Envelope::decode(&b).unwrap(), env);
        assert!(Envelope::decode(&[b.as_slice(), b"x"].concat()).is_err());
    }
    let mut bad = Envelope {
        json: vec![],
        proof: Proof::None,
    }
    .encode();
    *bad.last_mut().unwrap() = 3;
    assert!(Envelope::decode(&bad).is_err());
}

#[test]
fn the_inbox_index_round_trips_and_merges_marks_from_either_device() {
    let (sk, pk) = pair(7);
    let hold = SigningKey::from_bytes(&[8; 32]);
    let holds = [hold.verifying_key().to_bytes()];
    let addresses = vec!["ann".to_string()];
    let me = Me {
        public: pk,
        addresses: &addresses,
        hold_keys: &holds,
    };
    let summary = Summary {
        to: "ann".into(),
        subject: "hi".into(),
        received: 5,
        ..Default::default()
    };
    let s = seal_from_hold(&pk, 0, &summary, b"body", &hold).unwrap();
    let e = Entry::new(&open_mail(&sk, &s, &me, |_| vec![]).unwrap(), None);
    assert_eq!(e.id, hex(&s.head.id));

    let mut a = Index::default();
    assert!(a.add(e.clone()));
    assert!(!a.add(e.clone()));
    let mut b = a.clone();
    b.get_mut(&e.id).unwrap().read = true;
    b.get_mut(&e.id).unwrap().labels.push("work".into());
    a.merge(&b);
    assert_eq!(a.entries.len(), 1);
    assert!(a.entries[0].read);
    assert_eq!(a.entries[0].labels, vec!["work".to_string()]);
    assert_eq!(a.unread(), 0);
    assert_eq!(a.list(&Filter::default()).len(), 1);
    assert_eq!(Index::decode(&a.encode()).unwrap(), a);
}

#[test]
fn hex_is_lowercase_and_round_trips() {
    assert_eq!(hex(&[0, 0xab, 0xff]), "00abff");
    assert_eq!(unhex("00abff").unwrap(), vec![0, 0xab, 0xff]);
    assert!(unhex("00ABFF").is_none());
    assert!(unhex("abc").is_none());
    assert!(unhex("zz").is_none());
}

#[test]
fn a_merged_inbox_holds_every_message_of_both_sides() {
    use commonty_mail::index::Index;
    let side = |id: &str| {
        Index::decode(format!(r#"{{"entries":[{{"id":"{id}","received":1,"from":"a","to":"b","subject":"s","date":"d","size":1,"checks":{},"member":false}}]}}"#, serde_json::to_string(&commonty_mail::summary::Checks::default()).unwrap()).as_bytes()).unwrap()
    };
    let merged = Index::merge3(None, &side("1"), &side("2"));
    assert_eq!(merged.entries.len(), 2);
    assert_eq!(merged, Index::merge3(None, &side("2"), &side("1")));
}

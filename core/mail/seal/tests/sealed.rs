use commonty_mail::index::{Entry, Filter, Index};
use commonty_mail::member::{from_member, seal_for_member};
use commonty_mail::sealed::*;
use commonty_mail::summary::Summary;
use commonty_mail_core::stream::PIECE;
use ed25519_dalek::SigningKey;
use proptest::prelude::*;

fn pair(n: u8) -> (Key, Key) {
    let secret = [n; 32];
    (secret, public_of(&secret).unwrap())
}

fn body(len: usize, seed: u8) -> Vec<u8> {
    (0..len)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
        .collect()
}

#[test]
fn a_24_mb_message_opens_whole() {
    let (sk, pk) = pair(1);
    let raw = body(24 * 1024 * 1024 + 5, 3);
    let s = seal(&pk, 7, b"{\"subject\":\"big\"}", &raw).unwrap();
    assert_eq!(s.pieces.len(), 25);
    let back = Sealed::decode(&s.encode()).unwrap();
    assert_eq!(back, s);
    let (summary, opened) = open(&sk, &back).unwrap();
    assert_eq!(summary, b"{\"subject\":\"big\"}");
    assert!(opened == raw);
}

#[test]
fn sizes_at_the_piece_edges() {
    let (sk, pk) = pair(2);
    for len in [
        0,
        1,
        PIECE as usize - 1,
        PIECE as usize,
        PIECE as usize + 1,
        2 * PIECE as usize,
    ] {
        let raw = body(len, 1);
        let s = seal(&pk, 0, b"", &raw).unwrap();
        assert_eq!(
            s.pieces.len() as u64,
            commonty_mail_core::stream::pieces_for(len as u64),
            "{len}"
        );
        assert_eq!(open(&sk, &s).unwrap().1, raw);
    }
    assert_eq!(
        seal(&pk, 0, b"", &body(25 * 1024 * 1024 + 1, 0)).unwrap_err(),
        Error::TooLarge
    );
}

fn three_pieces(pk: &Key) -> Sealed {
    seal(pk, 0, b"s", &body(2 * PIECE as usize + 10, 9)).unwrap()
}

#[test]
fn pieces_dropped_moved_cut_or_swapped_do_not_open() {
    let (sk, pk) = pair(3);
    let s = three_pieces(&pk);
    assert!(open(&sk, &s).is_ok());

    let mut cut = s.clone();
    cut.pieces.pop();
    assert_eq!(
        open(&sk, &cut).unwrap_err(),
        Error::Tampered("cut short: no last piece")
    );

    let mut dropped = s.clone();
    dropped.pieces.remove(1);
    assert!(open(&sk, &dropped).is_err());

    let mut moved = s.clone();
    moved.pieces.swap(0, 1);
    assert!(open(&sk, &moved).is_err());

    let mut extra = s.clone();
    extra.pieces.push(s.pieces[2].clone());
    assert!(open(&sk, &extra).is_err());

    // a piece of another message to the same member, at the same place
    let other = three_pieces(&pk);
    let mut swapped = s.clone();
    swapped.pieces[1] = other.pieces[1].clone();
    assert!(open(&sk, &swapped).is_err());
    let mut heads = s.clone();
    heads.head = other.head.clone();
    assert!(open(&sk, &heads).is_err());

    let mut changed = s.clone();
    changed.pieces[0][5] ^= 1;
    assert!(open(&sk, &changed).is_err());
    let mut summary = s.clone();
    summary.head.summary[0] ^= 1;
    assert!(open(&sk, &summary).is_err());
    // another member's key opens nothing
    assert!(open(&pair(4).0, &s).is_err());
}

#[test]
fn the_wire_form_refuses_what_it_cannot_be() {
    let (_, pk) = pair(5);
    let e = seal(&pk, 1, b"x", b"hello").unwrap().encode();
    assert!(Sealed::decode(&e[..e.len() - 1]).is_err());
    assert!(Sealed::decode(&[e.as_slice(), b"x"].concat()).is_err());
    let mut bad = e.clone();
    bad[0] = b'X';
    assert!(Sealed::decode(&bad).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(32))]
    #[test]
    fn any_message_opens_and_any_reorder_fails(len in 0usize..(3 * PIECE as usize), seed in any::<u8>(), i in 0usize..4, j in 0usize..4) {
        let (sk, pk) = pair(6);
        let raw = body(len, seed);
        let s = seal(&pk, 2, b"", &raw).unwrap();
        prop_assert_eq!(open(&sk, &s).unwrap().1, raw);
        let n = s.pieces.len();
        if i < n && j < n && i != j {
            let mut m = s.clone();
            m.pieces.swap(i, j);
            prop_assert!(open(&sk, &m).is_err());
        }
    }
}

#[test]
fn mail_between_members_is_signed_by_a_device_of_the_sender() {
    let (sk, pk) = pair(7);
    let device = SigningKey::from_bytes(&[8; 32]);
    let account = [9u8; 32];
    let summary = Summary {
        to: "bob".into(),
        from: "ann@commonty.org".into(),
        subject: "hi".into(),
        ..Default::default()
    };
    let s = seal_for_member(
        &pk,
        0,
        &account,
        &device,
        summary,
        b"Subject: hi\r\n\r\nhello",
    )
    .unwrap();
    let (sum, raw) = open(&sk, &s).unwrap();
    let sum = Summary::decode(&sum).unwrap();
    assert!(sum.can_reply());
    let devices = |a: &Key| {
        if a == &account {
            vec![device.verifying_key().to_bytes()]
        } else {
            vec![]
        }
    };
    assert_eq!(from_member(&s.head.id, &sum, &raw, devices), Some(account));
    // another body, another recipient, a device not the account's: from outside
    assert_eq!(from_member(&s.head.id, &sum, b"changed", devices), None);
    let mut other_to = sum.clone();
    other_to.to = "carol".into();
    assert_eq!(from_member(&s.head.id, &other_to, &raw, devices), None);
    assert_eq!(from_member(&s.head.id, &sum, &raw, |_| vec![]), None);
    assert_eq!(from_member(&[0; 16], &sum, &raw, devices), None);
    assert!(!Summary::default().can_reply());
}

#[test]
fn the_inbox_filters_and_merges() {
    let mut a = Index::default();
    let s = |subject: &str, at: u64, to: &str| Summary {
        subject: subject.into(),
        received: at,
        to: to.into(),
        from: "x@example.org".into(),
        ..Default::default()
    };
    assert!(a.add(Entry::new("01", &s("Invoice", 10, "shop.a1"), false)));
    assert!(a.add(Entry::new("02", &s("Lunch?", 20, "ann"), true)));
    assert!(!a.add(Entry::new("02", &s("Lunch?", 20, "ann"), true)));
    assert_eq!(a.entries[0].id, "02");
    assert_eq!(
        a.list(&Filter {
            text: Some("invoice".into()),
            ..Default::default()
        })
        .len(),
        1
    );
    assert_eq!(
        a.list(&Filter {
            members_only: true,
            ..Default::default()
        })[0]
            .id,
        "02"
    );
    assert_eq!(
        a.list(&Filter {
            to: Some("shop.a1".into()),
            ..Default::default()
        })[0]
            .id,
        "01"
    );
    let mut b = a.clone();
    b.get_mut("01").unwrap().spam = Some(true);
    b.get_mut("02").unwrap().read = true;
    b.add(Entry::new("03", &s("New", 30, "ann"), false));
    a.merge(&b);
    assert_eq!(a.entries.len(), 3);
    assert_eq!(a.unread(), 1);
    assert_eq!(
        a.list(&Filter {
            spam: true,
            ..Default::default()
        })[0]
            .id,
        "01"
    );
    assert_eq!(Index::decode(&a.encode()).unwrap(), a);
}

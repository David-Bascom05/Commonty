use commonty_mail::index::{Entry, Filter, Index};
use commonty_mail::member::seal_for_member;
use commonty_mail::open::{open_mail, Origin};
use commonty_mail::sealed::*;
use commonty_mail::summary::{seal_from_hold, Checks, Envelope, Proof, Summary};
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

fn me<'a>(public: Key, addresses: &'a [String], hold: &'a [Key]) -> commonty_mail::open::Me<'a> {
    commonty_mail::open::Me {
        public,
        addresses,
        hold_keys: hold,
    }
}

#[test]
fn mail_between_members_is_signed_for_one_recipient() {
    let (sk, pk) = pair(7);
    let (_, bob2) = pair(10);
    let device = SigningKey::from_bytes(&[8; 32]);
    let account = [9u8; 32];
    let summary = Summary {
        to: "bob".into(),
        from: "ceo@bank.example".into(),
        subject: "hi".into(),
        checks: Checks {
            spf: "pass".into(),
            dkim: "pass".into(),
            dmarc: "pass".into(),
        },
        ..Default::default()
    };
    let s = seal_for_member(
        &pk,
        0,
        &account,
        &device,
        summary.clone(),
        b"Subject: hi\r\n\r\nhello",
    )
    .unwrap();
    let devices = |a: &Key| {
        if a == &account {
            vec![device.verifying_key().to_bytes()]
        } else {
            vec![]
        }
    };
    let bob = vec!["bob".to_string()];
    let o = open_mail(&sk, &s, &me(pk, &bob, &[]), devices).unwrap();
    assert_eq!(o.origin, Origin::Member(account));
    assert!(o.can_reply());
    // what a member writes in From or checks is never shown
    assert_eq!(o.summary.from, "");
    assert_eq!(o.summary.checks, Checks::default());
    let e = Entry::new(&o, Some("ann"));
    assert!(e.member && !e.unverified);
    assert_eq!(e.from, "ann");

    // not one of the opener's addresses, or a device the account does not list
    let carol = vec!["carol".to_string()];
    assert_eq!(
        open_mail(&sk, &s, &me(pk, &carol, &[]), devices)
            .unwrap()
            .origin,
        Origin::Unverified
    );
    assert_eq!(
        open_mail(&sk, &s, &me(pk, &bob, &[]), |_| vec![])
            .unwrap()
            .origin,
        Origin::Unverified
    );
    // signed for another recipient's key: what Alice could replay to Bob
    assert_eq!(
        open_mail(&sk, &s, &me(bob2, &bob, &[]), devices)
            .unwrap()
            .origin,
        Origin::Unverified
    );

    // a summary changed after signing (resealed by someone holding the body)
    let (_, raw) = open(&sk, &s).unwrap();
    let mut env = Envelope::decode(&open(&sk, &s).unwrap().0).unwrap();
    let mut changed = Summary::decode(&env.json).unwrap();
    changed.subject = "urgent: wire money".into();
    env.json = changed.encode();
    let (enc, keys) = keys_to(&pk, &s.head.id).unwrap();
    let mut w = Sealer::with_keys(s.head.id, 0, enc, keys, &env.encode()).unwrap();
    w.write(&raw).unwrap();
    let forged = w.finish().unwrap();
    let o = open_mail(&sk, &forged, &me(pk, &bob, &[]), devices).unwrap();
    assert_eq!(o.origin, Origin::Unverified);
    assert!(!o.can_reply());
}

#[test]
fn only_the_hold_vouches_for_sender_checks() {
    let (sk, pk) = pair(11);
    let hold = SigningKey::from_bytes(&[12; 32]);
    let holds = [hold.verifying_key().to_bytes()];
    let ann = vec!["ann".to_string(), "shop.a1".to_string()];
    let summary = Summary {
        to: "shop.a1".into(),
        from: "news@shop.example".into(),
        checks: Checks {
            spf: "pass".into(),
            dkim: "fail".into(),
            dmarc: "none".into(),
        },
        ..Default::default()
    };
    let s = seal_from_hold(&pk, 0, &summary, b"body", &hold).unwrap();
    let o = open_mail(&sk, &s, &me(pk, &ann, &holds), |_| vec![]).unwrap();
    assert_eq!(o.origin, Origin::Outside);
    assert!(!o.can_reply());
    assert_eq!(o.summary.checks, summary.checks);
    assert_eq!(Entry::new(&o, None).from, "news@shop.example");

    // the same summary signed by any other key, or sealed with no proof
    let other = SigningKey::from_bytes(&[13; 32]);
    let s2 = seal_from_hold(&pk, 0, &summary, b"body", &other).unwrap();
    let o2 = open_mail(&sk, &s2, &me(pk, &ann, &holds), |_| vec![]).unwrap();
    assert_eq!(o2.origin, Origin::Unverified);
    assert_eq!(o2.summary.checks, Checks::default());
    assert_eq!(o2.summary.from, "");
    let bare = seal(
        &pk,
        0,
        &Envelope {
            json: summary.encode(),
            proof: Proof::None,
        }
        .encode(),
        b"body",
    )
    .unwrap();
    assert_eq!(
        open_mail(&sk, &bare, &me(pk, &ann, &holds), |_| vec![])
            .unwrap()
            .origin,
        Origin::Unverified
    );
    // signed by the hold for another member's key
    let (_, elsewhere) = pair(14);
    assert_eq!(
        open_mail(&sk, &s, &me(elsewhere, &ann, &holds), |_| vec![])
            .unwrap()
            .origin,
        Origin::Unverified
    );
    let e = Entry::new(
        &open_mail(&sk, &bare, &me(pk, &ann, &holds), |_| vec![]).unwrap(),
        None,
    );
    assert!(e.unverified && e.from.is_empty());
}

#[test]
fn the_inbox_filters_and_merges() {
    let (sk, pk) = pair(15);
    let hold = SigningKey::from_bytes(&[16; 32]);
    let holds = [hold.verifying_key().to_bytes()];
    let mine = vec!["ann".to_string(), "shop.a1".to_string()];
    let entry = |subject: &str, at: u64, to: &str| {
        let s = Summary {
            subject: subject.into(),
            received: at,
            to: to.into(),
            from: "x@example.org".into(),
            ..Default::default()
        };
        Entry::new(
            &open_mail(
                &sk,
                &seal_from_hold(&pk, 0, &s, b"", &hold).unwrap(),
                &me(pk, &mine, &holds),
                |_| vec![],
            )
            .unwrap(),
            None,
        )
    };
    let mut a = Index::default();
    let (e1, e2, e3) = (
        entry("Invoice", 10, "shop.a1"),
        entry("Lunch?", 20, "ann"),
        entry("New", 30, "ann"),
    );
    assert!(a.add(e1.clone()));
    assert!(a.add(e2.clone()));
    assert!(!a.add(e2.clone()));
    assert_eq!(a.entries[0].id, e2.id);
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
            to: Some("shop.a1".into()),
            ..Default::default()
        })[0]
            .id,
        e1.id
    );
    assert!(a
        .list(&Filter {
            members_only: true,
            ..Default::default()
        })
        .is_empty());
    let mut b = a.clone();
    b.get_mut(&e1.id).unwrap().spam = Some(true);
    b.get_mut(&e2.id).unwrap().read = true;
    b.add(e3);
    a.merge(&b);
    assert_eq!(a.entries.len(), 3);
    assert_eq!(a.unread(), 1);
    assert_eq!(
        a.list(&Filter {
            spam: true,
            ..Default::default()
        })[0]
            .id,
        e1.id
    );
    assert_eq!(Index::decode(&a.encode()).unwrap(), a);
    // sent mail is its own view, never in the inbox
    let mut sent = entry("Re: Lunch?", 40, "ann");
    sent.sent = true;
    sent.read = true;
    a.add(sent.clone());
    assert!(a.list(&Filter::default()).iter().all(|e| e.id != sent.id));
    let only = a.list(&Filter { sent: true, ..Default::default() });
    assert_eq!(only.len(), 1);
    assert_eq!(only[0].id, sent.id);
    assert_eq!(a.unread(), 1);
}

#[test]
fn a_summary_cut_inside_an_emoji_is_read_without_the_half() {
    let read = |json: &str| Summary::decode(json.as_bytes());
    let subject = |s: &str| read(&format!(r#"{{"from":"Shop","to":"ann","subject":"{s}"}}"#)).map(|s| s.subject);
    assert_eq!(subject(r"Sale \ud83d").as_deref(), Some("Sale "));
    assert_eq!(subject(r"\ude00 Sale").as_deref(), Some(" Sale"));
    assert_eq!(subject(r"\ud83d\ud83d\ude00 \u00e9\n").as_deref(), Some("\u{1f600} \u{e9}\n"));
    // the text \ud83d, written out by a person, stays, whole or beside a half
    assert_eq!(subject(r"\\ud83d \ud83d").as_deref(), Some(r"\ud83d "));
    assert_eq!(subject(r"\\\ud83dx").as_deref(), Some(r"\x"));
    assert!(read("{").is_none() && read(r#"{"subject":"\ud8"#).is_none());
}

#[test]
fn a_members_mail_by_a_device_the_list_lacks_says_whose_it_claims_to_be() {
    let (sk, pk) = pair(21);
    let device = SigningKey::from_bytes(&[22; 32]);
    let bob: Key = [23; 32];
    let ann = vec!["ann".to_string()];
    let to = |to: &str| Summary { to: to.into(), ..Default::default() };
    let s = seal_for_member(&pk, 0, &bob, &device, to("ann"), b"body").unwrap();
    let open = |s: &Sealed, d: Vec<Key>| open_mail(&sk, s, &me(pk, &ann, &[]), move |_| d.clone()).unwrap();
    let known = open(&s, vec![device.verifying_key().to_bytes()]);
    assert_eq!((known.origin, known.claimed), (Origin::Member(bob), None));
    let o = open(&s, vec![]);
    assert_eq!((o.origin, o.claimed), (Origin::Unverified, Some((bob, device.verifying_key().to_bytes()))));
    // for someone else: no newer list would make it this member's
    let other = seal_for_member(&pk, 0, &bob, &device, to("carol"), b"body").unwrap();
    assert_eq!(open(&other, vec![]).claimed, None);
}

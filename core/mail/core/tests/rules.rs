use commonty_mail_core::address::*;
use commonty_mail_core::directory::*;
use commonty_mail_core::hold::*;
use commonty_mail_core::stream::*;
use proptest::prelude::*;

fn name(r: Refusal) -> &'static str {
    match r {
        Refusal::NotAUsername => "NotAUsername",
        Refusal::NameTwice => "NameTwice",
        Refusal::NameMoved => "NameMoved",
        Refusal::NotAnAlias => "NotAnAlias",
        Refusal::Taken => "Taken",
        Refusal::TooMany => "TooMany",
        Refusal::TooManyToday => "TooManyToday",
        Refusal::NoSuchAlias => "NoSuchAlias",
        Refusal::NotYours => "NotYours",
    }
}

#[test]
fn usernames_and_aliases() {
    for ok in ["david", "d2", "a-b", "x".repeat(39).as_str()] {
        assert!(kind(ok.as_bytes()) == AddressKind::Username, "{ok}");
    }
    for ok in ["shop.x7f2", "a.b", "a-b.c-d", "news.2026.dec"] {
        assert!(kind(ok.as_bytes()) == AddressKind::Alias, "{ok}");
    }
    for bad in [
        "",
        "a",
        ".ab",
        "ab.",
        "a..b",
        "a.-b",
        "a--b",
        "-ab",
        "Ab",
        "a+b",
        "a_b",
        "a b",
        "é",
        &"x".repeat(40),
    ] {
        assert!(kind(bad.as_bytes()) != AddressKind::Username, "{bad}");
    }
    for bad in [
        "ab",
        "a.",
        ".a.b",
        "a..b",
        "a.b-",
        "A.b",
        "a@b.c",
        &format!("{}.b", "x".repeat(63)),
    ] {
        assert!(kind(bad.as_bytes()) != AddressKind::Alias, "{bad}");
    }
    assert_eq!(lower(b"Shop.X7F2"), b"shop.x7f2");
}

proptest! {
    #[test]
    fn a_username_never_has_a_dot_and_an_alias_always_does(s in "[a-z0-9.-]{0,70}") {
        let b = s.as_bytes();
        if username_ok(b) { prop_assert!(!has_dot(b) && !alias_ok(b)); }
        if alias_ok(b) { prop_assert!(has_dot(b)); }
    }

    #[test]
    fn nonces_differ_for_different_pieces(i in any::<u64>(), a in any::<bool>(), j in any::<u64>(), b in any::<bool>()) {
        prop_assert_eq!(nonce(i, a) == nonce(j, b), i == j && a == b);
    }

    #[test]
    fn a_stream_opens_in_order_and_ends_once(lasts in prop::collection::vec(any::<bool>(), 0..40)) {
        let mut s = start();
        for (k, &last) in lasts.iter().enumerate() {
            let before_done = s.done;
            match take(&s, last) {
                Ok(n) => {
                    prop_assert!(!before_done);
                    prop_assert_eq!(n.next, k as u64 + 1);
                    prop_assert!(n.next <= MOST_PIECES);
                    s = n;
                }
                Err(_) => {
                    prop_assert!(before_done || s.next >= MOST_PIECES);
                    return Ok(());
                }
            }
        }
    }

    #[test]
    fn pieces_cover_the_message(size in 0..=MOST) {
        let n = pieces_for(size);
        prop_assert!((1..=MOST_PIECES).contains(&n));
        prop_assert!((n - 1) * PIECE < size.max(1) && size <= n * PIECE);
    }

    #[test]
    fn the_hold_drops_once_enough_have_it(acks in 0u64..4, fetchers in 0u64..4, device in any::<bool>()) {
        let d = may_drop(acks, fetchers, device);
        prop_assert_eq!(d, device || acks >= fetchers.clamp(1, 2));
    }
}

#[derive(Clone, Debug)]
enum Op {
    Names(Vec<(String, u8)>),
    Make(u8, String, u64),
    Switch(u8, String, bool),
}

fn acct(n: u8) -> Key {
    [n; 32]
}

fn op() -> impl Strategy<Value = Op> {
    let name = prop::sample::select(vec!["ann", "bob", "cy", "dee", "old-ann", "eve"])
        .prop_map(String::from);
    let alias = prop::sample::select(vec![
        "shop.a1", "news.b2", "x.y", "bank.zz", "a..b", "noalias",
    ])
    .prop_map(String::from);
    prop_oneof![
        prop::collection::vec((name, 0u8..3), 0..6).prop_map(Op::Names),
        (0u8..3, alias.clone(), 0u64..3).prop_map(|(a, n, d)| Op::Make(a, n, d)),
        (0u8..3, alias, any::<bool>()).prop_map(|(a, n, on)| Op::Switch(a, n, on)),
    ]
}

const ADDRESSES: [&str; 12] = [
    "ann", "bob", "cy", "dee", "old-ann", "eve", "shop.a1", "news.b2", "x.y", "bank.zz", "a..b",
    "noalias",
];

proptest! {
    // email.md, What is proved, 1: in any order of steps, every address has at
    // most one holder, mail goes only to it, and it never changes
    #[test]
    fn an_address_delivers_to_one_account_for_good(ops in prop::collection::vec(op(), 0..40)) {
        let mut d = new_directory();
        let mut first: std::collections::HashMap<&str, Key> = Default::default();
        for o in ops {
            let before = d.clone();
            let r = match &o {
                Op::Names(v) => take_names(&mut d, v.iter().map(|(n, a)| Name { name: n.as_bytes().to_vec(), account: acct(*a) }).collect()),
                Op::Make(a, n, day) => make_alias(&mut d, &acct(*a), n.as_bytes(), *day),
                Op::Switch(a, n, on) => switch_alias(&mut d, &acct(*a), n.as_bytes(), *on),
            };
            if r.is_err() {
                prop_assert_eq!(format!("{:?}", d), format!("{:?}", before));
            }
            prop_assert!(well_kept(&d));
            for a in ADDRESSES {
                if let Some(k) = holder(&d, a.as_bytes()) {
                    prop_assert_eq!(*first.entry(a).or_insert(k), k);
                }
                if let Some(k) = deliver(&d, a.as_bytes()) {
                    prop_assert_eq!(Some(k), holder(&d, a.as_bytes()));
                }
                if let Some(k) = deliver(&d, a.to_uppercase().as_bytes()) {
                    prop_assert_eq!(Some(k), holder(&d, a.as_bytes()));
                }
            }
            for n in 0..3 {
                prop_assert!(aliases_of(&d.aliases, &acct(n)) <= MAX_ALIASES);
                for day in 0..3 { prop_assert!(made_on(&d.aliases, &acct(n), day) <= ALIASES_A_DAY); }
            }
        }
    }
}

#[test]
fn alias_limits() {
    let mut d = new_directory();
    let me = acct(1);
    for i in 0..10 {
        make_alias(&mut d, &me, format!("a.{i}").as_bytes(), 5)
            .map_err(name)
            .unwrap();
    }
    assert_eq!(
        make_alias(&mut d, &me, b"a.x", 5).map_err(name),
        Err("TooManyToday")
    );
    make_alias(&mut d, &me, b"a.x", 6).map_err(name).unwrap();
    for day in 7..16 {
        for i in 0..10 {
            if aliases_of(&d.aliases, &me) < 100 {
                make_alias(&mut d, &me, format!("b{day}.{i}").as_bytes(), day)
                    .map_err(name)
                    .unwrap();
            }
        }
    }
    assert_eq!(aliases_of(&d.aliases, &me), 100);
    assert_eq!(
        make_alias(&mut d, &me, b"c.c", 99).map_err(name),
        Err("TooMany")
    );
    // switched off, still counted and never free
    switch_alias(&mut d, &me, b"a.1", false)
        .map_err(name)
        .unwrap();
    assert_eq!(deliver(&d, b"a.1"), None);
    assert_eq!(holder(&d, b"a.1"), Some(me));
    assert_eq!(
        make_alias(&mut d, &acct(2), b"a.1", 99).map_err(name),
        Err("Taken")
    );
    assert_eq!(
        switch_alias(&mut d, &acct(2), b"a.2", false).map_err(name),
        Err("NotYours")
    );
    switch_alias(&mut d, &me, b"a.1", true)
        .map_err(name)
        .unwrap();
    assert_eq!(deliver(&d, b"A.1"), Some(me));
}

#[test]
fn names_are_kept_through_renames() {
    let mut d = new_directory();
    let n = |s: &str, a: u8| Name {
        name: s.as_bytes().to_vec(),
        account: acct(a),
    };
    take_names(&mut d, vec![n("ann", 1)]).map_err(name).unwrap();
    // renamed: the old name stays hers
    take_names(&mut d, vec![n("anna", 1), n("ann", 1)])
        .map_err(name)
        .unwrap();
    assert_eq!(deliver(&d, b"ann"), Some(acct(1)));
    assert_eq!(
        take_names(&mut d, vec![n("anna", 1)]).map_err(name),
        Err("NameMoved")
    );
    assert_eq!(
        take_names(&mut d, vec![n("anna", 1), n("ann", 2)]).map_err(name),
        Err("NameMoved")
    );
    assert_eq!(
        take_names(&mut d, vec![n("anna", 1), n("ann", 1), n("ann", 1)]).map_err(name),
        Err("NameTwice")
    );
    assert_eq!(
        take_names(&mut d, vec![n("anna", 1), n("ann", 1), n("a.b", 2)]).map_err(name),
        Err("NotAUsername")
    );
    assert_eq!(deliver(&d, b"nobody"), None);
    assert_eq!(deliver(&d, b"ann+x"), None);
}

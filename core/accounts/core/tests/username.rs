use commonty_accounts_core::username::{
    reserved, reserved_below, standing, valid, well_formed, Name, RESERVED_BEFORE, RESERVED_COUNT,
};
use proptest::prelude::*;

// the rule written the plain way, to compare against
fn reference(s: &[u8]) -> bool {
    let Ok(t) = std::str::from_utf8(s) else {
        return false;
    };
    (2..=39).contains(&t.len())
        && t.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !t.starts_with('-')
        && !t.ends_with('-')
        && !t.contains("--")
}

// the stems written the plain way: every way of reading the name's digits as
// the letters they look like, then look for each stem
fn stem_reference(s: &[u8]) -> bool {
    let letters = |b: u8| -> Vec<u8> {
        match b {
            b'0' => vec![b'0', b'o'],
            b'1' => vec![b'1', b'i', b'l'],
            b'3' => vec![b'3', b'e'],
            b'4' => vec![b'4', b'a'],
            b'5' => vec![b'5', b's'],
            b'7' => vec![b'7', b't'],
            _ => vec![b],
        }
    };
    ["commonty", "admin", "support", "security", "official"]
        .iter()
        .any(|w| {
            s.windows(w.len())
                .any(|win| win.iter().zip(w.bytes()).all(|(&b, c)| letters(b).contains(&c)))
        })
}

const SOME_RESERVED: &[&str] = &[
    "admin",
    "git",
    "api",
    "www",
    "root",
    "postmaster",
    "abuse",
    "login",
    "commonty",
    "null",
    "no-reply",
    "sign-in",
    "self",
];

#[test]
fn examples() {
    for ok in [
        "ab",
        "david",
        "lingyun-2",
        "a1",
        "0x",
        "a-b-c",
        &"a".repeat(39),
    ] {
        assert!(valid(ok.as_bytes()), "{ok}");
        assert_eq!(Name::new(ok.as_bytes()).unwrap().bytes(), ok.as_bytes());
    }
    for bad in [
        "",
        "a",
        "-ab",
        "ab-",
        "a--b",
        "Ab",
        "a b",
        "a_b",
        "a.b",
        "ab/c",
        "..",
        "é1",
        &"a".repeat(40),
        "a\0",
        "--",
    ] {
        assert!(!valid(bad.as_bytes()), "{bad:?}");
        assert!(Name::new(bad.as_bytes()).is_none());
    }
    for r in SOME_RESERVED {
        assert!(
            well_formed(r.as_bytes()) && reserved(r.as_bytes()) && !valid(r.as_bytes()),
            "{r}"
        );
    }
    assert!(!reserved(b"roots") && !reserved(b"roo") && valid(b"roots"));
    // a stem anywhere, through 0 for o and 1 for l, is refused although not reserved
    for s in [
        "admins", "c0mmonty", "my-supp0rt", "securityteam", "0fficial", "c0mm0nty1", "adm1n",
        "secur1ty", "5upport", "c0mm0nty", "0ff1c1al",
    ] {
        assert!(!reserved(s.as_bytes()) && !valid(s.as_bytes()), "{s}");
    }
    assert!(valid(b"admi") && valid(b"common") && valid(b"lingyun"));
    assert_eq!(RESERVED_COUNT, 96);
}

fn alphabet() -> impl Strategy<Value = u8> {
    prop_oneof![
        8 => prop::sample::select(b"abcdefghijklmnopqrstuvwxyz0123456789-".to_vec()),
        1 => any::<u8>(),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn valid_is_the_rule(s in prop::collection::vec(alphabet(), 0..45)) {
        prop_assert_eq!(well_formed(&s), reference(&s));
        prop_assert_eq!(valid(&s), reference(&s) && !reserved(&s) && !stem_reference(&s));
        // the log's rule is looser, never stricter
        prop_assert_eq!(standing(&s), reference(&s) && !reserved_below(&s, RESERVED_BEFORE));
        prop_assert!(!valid(&s) || standing(&s));
        // a name is only a name: nothing a path, page or command treats specially
        if let Some(n) = Name::new(&s) {
            let b = n.bytes();
            prop_assert!(!b.contains(&b'/') && !b.contains(&b'.') && b[0] != b'-');
            prop_assert!(b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'-'));
        }
    }

    #[test]
    fn reserved_needs_an_exact_match(i in 0usize..SOME_RESERVED.len(), extra in alphabet()) {
        let mut w = SOME_RESERVED[i].as_bytes().to_vec();
        prop_assert!(reserved(&w));
        w.push(extra);
        prop_assert!(!SOME_RESERVED.contains(&std::str::from_utf8(&w).unwrap_or("")) || reserved(&w));
    }
}

#[test]
fn a_hyphen_at_either_end_or_twice_is_no_name_and_a_digit_stands_only_for_its_letters() {
    for bad in ["-a", "a-", "a--b", "-", "--"] {
        assert!(Name::new(bad.as_bytes()).is_none(), "{bad}");
    }
    for good in ["a-b", "a-b-c", "1dmin"] {
        assert!(Name::new(good.as_bytes()).is_some(), "{good}");
    }
}

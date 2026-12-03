use commonty_accounts_core::username::{reserved, valid, well_formed, Name, RESERVED_COUNT};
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
    assert!(!reserved(b"admins") && !reserved(b"admi") && valid(b"admins"));
    assert_eq!(RESERVED_COUNT, 76);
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
        prop_assert_eq!(valid(&s), reference(&s) && !reserved(&s));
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

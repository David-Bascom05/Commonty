// A site's address (docs/design/compute.md, Addresses and domains): one DNS
// label under the sites domain, `name--member`, and a preview of pull
// request N `pr-N--name--member`. Usernames never hold "--" (the username
// rule), and neither do site names, so a label splits one way only.
//
// A site name follows the username rule (lowercase letters, digits, single
// hyphens, not a reserved word, no stem such as "commonty" or "admin"), and
// more, since a site is a page anyone may be sent to:
// - at least 3 bytes, so a label never has "--" at its 3rd and 4th bytes,
//   which DNS keeps for encodings such as "xn--";
// - not a word Commonty's own pages or a sign-in page would use (`OFFICIAL`),
//   and holding none of `OFFICIAL_STEMS`, read through digits that look like
//   letters (l0gin);
// - not "pr-" and digits, which reads as a preview;
// - short enough that its preview's label, with the longest pull request
//   number, still fits DNS's 63 bytes.

use commonty_accounts_core::username::{contains, has_stem, reserved, same, standing, well_formed, HYPHEN};

pub const MAX_LABEL: usize = 63;
pub const MIN_NAME: usize = 3;
// "pr-" and up to 7 digits and "--": the room a preview's label needs
pub const MAX_PR_DIGITS: usize = 7;
pub const PREVIEW_ROOM: usize = 3 + MAX_PR_DIGITS + 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refused {
    // a byte other than lowercase letters, digits and single hyphens, or a
    // hyphen first or last
    Shape,
    Short,
    // with this member's name, a preview's label would pass 63 bytes
    Long,
    // a word Commonty or a sign-in page would use
    Official,
    // not a member name an address can carry
    Member,
}

impl Refused {
    pub fn why(self) -> &'static str {
        match self {
            Refused::Shape => "lowercase letters, digits and single hyphens only, not first or last",
            Refused::Short => "at least 3 letters or digits",
            Refused::Long => "too long for an address with your username: shorten it",
            Refused::Official => "kept for Commonty's own pages: a name like this could pass as one",
            Refused::Member => "that username cannot be in an address",
        }
    }
}

pub const OFFICIAL_COUNT: usize = 40;

// exact words, beyond the usernames' reserved ones
pub fn official_is(s: &[u8], i: usize) -> bool {
    match i {
        0 => same(s, b"auth"),
        1 => same(s, b"oauth"),
        2 => same(s, b"sso"),
        3 => same(s, b"mfa"),
        4 => same(s, b"2fa"),
        5 => same(s, b"otp"),
        6 => same(s, b"pay"),
        7 => same(s, b"bank"),
        8 => same(s, b"update"),
        9 => same(s, b"updates"),
        10 => same(s, b"app"),
        11 => same(s, b"apps"),
        12 => same(s, b"download"),
        13 => same(s, b"downloads"),
        14 => same(s, b"smtp"),
        15 => same(s, b"imap"),
        16 => same(s, b"pop"),
        17 => same(s, b"ftp"),
        18 => same(s, b"cdn"),
        19 => same(s, b"static"),
        20 => same(s, b"assets"),
        21 => same(s, b"preview"),
        22 => same(s, b"previews"),
        23 => same(s, b"site"),
        24 => same(s, b"sites"),
        25 => same(s, b"host"),
        26 => same(s, b"hosting"),
        27 => same(s, b"computer"),
        28 => same(s, b"computers"),
        29 => same(s, b"report"),
        30 => same(s, b"takedown"),
        31 => same(s, b"suspended"),
        32 => same(s, b"terms"),
        33 => same(s, b"privacy"),
        34 => same(s, b"legal"),
        35 => same(s, b"dmca"),
        36 => same(s, b"control"),
        37 => same(s, b"controller"),
        38 => same(s, b"dns"),
        39 => same(s, b"oidc"),
        _ => false,
    }
}

pub const OFFICIAL_STEM_COUNT: usize = 13;

// a name holding one of these anywhere is refused: what a page asking for a
// sign-in or a payment calls itself
pub fn official_stem_is(s: &[u8], i: usize) -> bool {
    match i {
        0 => contains(s, b"login"),
        1 => contains(s, b"logon"),
        2 => contains(s, b"signin"),
        3 => contains(s, b"sign-in"),
        4 => contains(s, b"verify"),
        5 => contains(s, b"account"),
        6 => contains(s, b"password"),
        7 => contains(s, b"passkey"),
        8 => contains(s, b"wallet"),
        9 => contains(s, b"recover"),
        10 => contains(s, b"billing"),
        11 => contains(s, b"payment"),
        12 => contains(s, b"secure"),
        _ => false,
    }
}

pub fn official(s: &[u8]) -> bool {
    if reserved(s) || has_stem(s) {
        return true;
    }
    let mut i = 0;
    while i < OFFICIAL_COUNT {
        if official_is(s, i) {
            return true;
        }
        i += 1;
    }
    let mut j = 0;
    while j < OFFICIAL_STEM_COUNT {
        if official_stem_is(s, j) {
            return true;
        }
        j += 1;
    }
    false
}

fn digit(b: u8) -> bool {
    b >= 48 && b <= 57
}

// "pr-" then digits only: what a preview's first part is
pub fn preview_part(s: &[u8]) -> bool {
    if s.len() < 4 || s.len() > 3 + MAX_PR_DIGITS || s[0] != 112 || s[1] != 114 || s[2] != HYPHEN {
        return false;
    }
    let mut i = 3;
    while i < s.len() {
        if !digit(s[i]) {
            return false;
        }
        i += 1;
    }
    true
}

/// May `member` name a site `name`?
pub fn name_ok(name: &[u8], member: &[u8]) -> Result<(), Refused> {
    if !standing(member) {
        return Err(Refused::Member);
    }
    if !well_formed(name) && name.len() >= MIN_NAME {
        return Err(Refused::Shape);
    }
    if name.len() < MIN_NAME {
        return Err(Refused::Short);
    }
    if official(name) || preview_part(name) {
        return Err(Refused::Official);
    }
    if PREVIEW_ROOM + name.len() + 2 + member.len() > MAX_LABEL {
        return Err(Refused::Long);
    }
    Ok(())
}

/// The label of a site: `name--member`
pub fn label(name: &str, member: &str) -> String {
    format!("{name}--{member}")
}

/// The label of pull request `pr`'s preview: `pr-N--name--member`
pub fn preview_label(pr: u32, name: &str, member: &str) -> String {
    format!("pr-{pr}--{name}--{member}")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address<'a> {
    pub preview: Option<u32>,
    pub name: &'a str,
    pub member: &'a str,
}

/// A label read back: a site's or a preview's, or None for any other label
/// (the fleet's own names hold no "--")
pub fn parse(label: &str) -> Option<Address<'_>> {
    let parts: Vec<&str> = label.split("--").collect();
    let (preview, name, member) = match parts.as_slice() {
        [n, m] => (None, *n, *m),
        [p, n, m] if preview_part(p.as_bytes()) => (Some(p[3..].parse::<u32>().ok()?), *n, *m),
        _ => return None,
    };
    if label.len() > MAX_LABEL || !standing(member.as_bytes()) || !well_formed(name.as_bytes()) || name.len() < MIN_NAME {
        return None;
    }
    Some(Address { preview, name, member })
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn ordinary_names_are_taken() {
        for n in ["blog", "my-shop", "photos-2026", "abc", "notes"] {
            assert_eq!(name_ok(n.as_bytes(), b"ann"), Ok(()), "{n}");
        }
    }

    #[test]
    fn official_looking_names_are_kept() {
        for n in [
            "commonty", "c0mmonty-app", "admin", "my-admin", "support", "login", "l0gin-page", "signin",
            "sign-in-now", "verify", "account-help", "paypal-account", "passwords", "passkey", "wallet",
            "recover-files", "billing", "payment", "secure-site", "auth", "oauth", "sso", "www",
            "mail", "git", "docs", "status", "api", "report", "takedown", "terms", "official-site", "security",
        ] {
            assert_eq!(name_ok(n.as_bytes(), b"ann"), Err(Refused::Official), "{n}");
        }
    }

    #[test]
    fn previews_cannot_be_named() {
        assert_eq!(name_ok(b"pr-12", b"ann"), Err(Refused::Official));
        assert_eq!(name_ok(b"pr-x", b"ann"), Ok(()));
    }

    #[test]
    fn shapes() {
        assert_eq!(name_ok(b"ab", b"ann"), Err(Refused::Short), "-- would be the 3rd and 4th bytes");
        assert_eq!(name_ok(b"a--b", b"ann"), Err(Refused::Shape));
        assert_eq!(name_ok(b"-abc", b"ann"), Err(Refused::Shape));
        assert_eq!(name_ok(b"Abc", b"ann"), Err(Refused::Shape));
        assert_eq!(name_ok(b"a.bc", b"ann"), Err(Refused::Shape));
        assert_eq!(name_ok(b"abc", b"a--b"), Err(Refused::Member));
        let long_member = "m".repeat(39);
        assert_eq!(name_ok(&b"x".repeat(10), long_member.as_bytes()), Ok(()));
        assert_eq!(name_ok(&b"x".repeat(11), long_member.as_bytes()), Err(Refused::Long));
    }

    #[test]
    fn labels_read_back() {
        assert_eq!(parse("blog--ann"), Some(Address { preview: None, name: "blog", member: "ann" }));
        assert_eq!(parse("pr-7--blog--ann"), Some(Address { preview: Some(7), name: "blog", member: "ann" }));
        for l in ["blog", "git-home1", "ssh-home2", "demo-files", "xn--blog", "a--b--c--d", "pr-x--blog--ann", "blog--"] {
            assert_eq!(parse(l), None, "{l}");
        }
    }

    proptest! {
        // every name a member may take gives labels that fit DNS and read back as it
        #[test]
        fn taken_names_round_trip(name in "[a-z0-9]([a-z0-9]|-[a-z0-9]){1,30}", member in "[a-z0-9]([a-z0-9]|-[a-z0-9]){1,19}", pr in 0u32..9_999_999) {
            if name_ok(name.as_bytes(), member.as_bytes()).is_ok() {
                let l = label(&name, &member);
                let p = preview_label(pr, &name, &member);
                prop_assert!(l.len() <= MAX_LABEL && p.len() <= MAX_LABEL);
                prop_assert_eq!(parse(&l), Some(Address { preview: None, name: &name, member: &member }));
                prop_assert_eq!(parse(&p), Some(Address { preview: Some(pr), name: &name, member: &member }));
                prop_assert!(!(l.as_bytes()[2] == b'-' && l.as_bytes()[3] == b'-'));
            }
        }
    }
}

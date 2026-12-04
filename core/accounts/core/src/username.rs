// The username rule (docs/design/accounts.md, What an account has): lowercase
// letters, digits and hyphens, 2 to 39 bytes, no hyphen first, last or twice in
// a row (as GitHub), not a reserved word and holding no stem. Names are bytes:
// the check never decodes text, so a name that passes is plain ASCII.
//
// Two rules: `valid` for a new claim, rename or hold, and the older, looser
// `standing` for a name already in the log, so a word reserved later never
// stops a log from replaying.

pub const MIN_LEN: usize = 2;
pub const MAX_LEN: usize = 39;

pub const HYPHEN: u8 = 45;

pub fn name_byte(b: u8) -> bool {
    (b >= 97 && b <= 122) || (b >= 48 && b <= 57) || b == HYPHEN
}

// every byte allowed, and no hyphen followed by another
fn bytes_ok(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        if !name_byte(s[i]) {
            return false;
        }
        if s[i] == HYPHEN && i + 1 < s.len() && s[i + 1] == HYPHEN {
            return false;
        }
        i += 1;
    }
    true
}

// the shape alone: length, bytes, hyphens
pub fn well_formed(s: &[u8]) -> bool {
    let n = s.len();
    if n < MIN_LEN || n > MAX_LEN {
        return false;
    }
    if s[0] == HYPHEN || s[n - 1] == HYPHEN {
        return false;
    }
    bytes_ok(s)
}

pub fn same(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

// Reserved: roles and staff words people trust (admin, support), the mailbox
// names of RFC 2142 (postmaster, abuse), the fleet's own service and page
// names (git, api, www, id, docs, login), and words a page could show as if
// they were someone (null, guest, everyone), and the senders and mailbox names a
// notice could come from (notices, billing, mailer-daemon).
// "www" spelled out: a literal of one repeated byte reaches Aeneas as an array repeat, which it
// does not translate
fn www(s: &[u8]) -> bool {
    s.len() == 3 && s[0] == 119 && s[1] == 119 && s[2] == 119
}

pub const RESERVED_COUNT: usize = 96;
// the words reserved when the first names were claimed: 0 to 75
pub const RESERVED_BEFORE: usize = 76;

pub fn reserved_is(s: &[u8], i: usize) -> bool {
    match i {
        0 => same(s, b"admin"),
        1 => same(s, b"administrator"),
        2 => same(s, b"root"),
        3 => same(s, b"system"),
        4 => same(s, b"owner"),
        5 => same(s, b"staff"),
        6 => same(s, b"support"),
        7 => same(s, b"help"),
        8 => same(s, b"security"),
        9 => same(s, b"abuse"),
        10 => same(s, b"moderator"),
        11 => same(s, b"postmaster"),
        12 => same(s, b"hostmaster"),
        13 => same(s, b"webmaster"),
        14 => same(s, b"noreply"),
        15 => same(s, b"no-reply"),
        16 => same(s, b"mail"),
        17 => same(s, b"email"),
        18 => www(s),
        19 => same(s, b"api"),
        20 => same(s, b"git"),
        21 => same(s, b"code"),
        22 => same(s, b"id"),
        23 => same(s, b"auth"),
        24 => same(s, b"metrics"),
        25 => same(s, b"docs"),
        26 => same(s, b"status"),
        27 => same(s, b"files"),
        28 => same(s, b"photos"),
        29 => same(s, b"chat"),
        30 => same(s, b"calendar"),
        31 => same(s, b"contacts"),
        32 => same(s, b"passwords"),
        33 => same(s, b"backups"),
        34 => same(s, b"demo"),
        35 => same(s, b"relay"),
        36 => same(s, b"unlock"),
        37 => same(s, b"alerts"),
        38 => same(s, b"storage"),
        39 => same(s, b"login"),
        40 => same(s, b"logout"),
        41 => same(s, b"signin"),
        42 => same(s, b"signup"),
        43 => same(s, b"sign-in"),
        44 => same(s, b"sign-up"),
        45 => same(s, b"register"),
        46 => same(s, b"account"),
        47 => same(s, b"accounts"),
        48 => same(s, b"settings"),
        49 => same(s, b"profile"),
        50 => same(s, b"new"),
        51 => same(s, b"explore"),
        52 => same(s, b"search"),
        53 => same(s, b"about"),
        54 => same(s, b"invite"),
        55 => same(s, b"invites"),
        56 => same(s, b"org"),
        57 => same(s, b"orgs"),
        58 => same(s, b"organisation"),
        59 => same(s, b"organization"),
        60 => same(s, b"team"),
        61 => same(s, b"teams"),
        62 => same(s, b"commonty"),
        63 => same(s, b"fleet"),
        64 => same(s, b"box"),
        65 => same(s, b"boxes"),
        66 => same(s, b"worker"),
        67 => same(s, b"null"),
        68 => same(s, b"undefined"),
        69 => same(s, b"anonymous"),
        70 => same(s, b"guest"),
        71 => same(s, b"everyone"),
        72 => same(s, b"public"),
        73 => same(s, b"private"),
        74 => same(s, b"me"),
        75 => same(s, b"self"),
        76 => same(s, b"notices"),
        77 => same(s, b"notice"),
        78 => same(s, b"info"),
        79 => same(s, b"contact"),
        80 => same(s, b"hello"),
        81 => same(s, b"billing"),
        82 => same(s, b"verify"),
        83 => same(s, b"verification"),
        84 => same(s, b"mailer-daemon"),
        85 => same(s, b"mailer"),
        86 => same(s, b"daemon"),
        87 => same(s, b"bounce"),
        88 => same(s, b"bounces"),
        89 => same(s, b"news"),
        90 => same(s, b"newsletter"),
        91 => same(s, b"updates"),
        92 => same(s, b"update"),
        93 => same(s, b"official"),
        94 => same(s, b"team-commonty"),
        95 => same(s, b"ops"),
        _ => false,
    }
}

// one of the first n reserved words
pub fn reserved_below(s: &[u8], n: usize) -> bool {
    let mut i = 0;
    while i < n {
        if reserved_is(s, i) {
            return true;
        }
        i += 1;
    }
    false
}

pub fn reserved(s: &[u8]) -> bool {
    reserved_below(s, RESERVED_COUNT)
}

// Stems: a name holding one of these anywhere is refused, a digit standing for
// the letter it looks like (0 o, 1 i or l, 3 e, 4 a, 5 s, 7 t), so c0mmonty,
// adm1n and 5upport are caught. Innocent names that hold one (badminton,
// supportive) are refused too, by choice.

// name byte b may stand for stem byte c
pub fn looks(b: u8, c: u8) -> bool {
    if b == c {
        return true;
    }
    if b == 48 {
        return c == 111;
    }
    if b == 49 {
        return c == 105 || c == 108;
    }
    if b == 51 {
        return c == 101;
    }
    if b == 52 {
        return c == 97;
    }
    if b == 53 {
        return c == 115;
    }
    if b == 55 {
        return c == 116;
    }
    false
}

// w sits in s at byte `at`, read through looks
fn stem_at(s: &[u8], at: usize, w: &[u8]) -> bool {
    let mut j = 0;
    while j < w.len() {
        if !looks(s[at + j], w[j]) {
            return false;
        }
        j += 1;
    }
    true
}

pub fn contains(s: &[u8], w: &[u8]) -> bool {
    if w.len() > s.len() {
        return false;
    }
    let mut at = 0;
    while at <= s.len() - w.len() {
        if stem_at(s, at, w) {
            return true;
        }
        at += 1;
    }
    false
}

pub const STEM_COUNT: usize = 5;

pub fn stem_is(s: &[u8], i: usize) -> bool {
    match i {
        0 => contains(s, b"commonty"),
        1 => contains(s, b"admin"),
        2 => contains(s, b"support"),
        3 => contains(s, b"security"),
        4 => contains(s, b"official"),
        _ => false,
    }
}

pub fn has_stem(s: &[u8]) -> bool {
    let mut i = 0;
    while i < STEM_COUNT {
        if stem_is(s, i) {
            return true;
        }
        i += 1;
    }
    false
}

// the rule for a new name
pub fn valid(s: &[u8]) -> bool {
    well_formed(s) && !reserved(s) && !has_stem(s)
}

// the rule a name in the log keeps: the rule it was claimed under
pub fn standing(s: &[u8]) -> bool {
    well_formed(s) && !reserved_below(s, RESERVED_BEFORE)
}

// A checked name: made by `Name::new` (a new name, `valid`) or `Name::stored`
// (read back from the log or the holds, `standing`), so a `Name` held anywhere
// passed `standing`.
#[derive(Clone, Debug)]
pub struct Name {
    bytes: Vec<u8>,
}

fn copy_bytes(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        v.push(s[i]);
        i += 1;
    }
    v
}

impl Name {
    pub fn new(s: &[u8]) -> Option<Name> {
        if valid(s) {
            Some(Name {
                bytes: copy_bytes(s),
            })
        } else {
            None
        }
    }

    pub fn stored(s: &[u8]) -> Option<Name> {
        if standing(s) {
            Some(Name {
                bytes: copy_bytes(s),
            })
        } else {
            None
        }
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
}

pub fn same_name(a: &Name, b: &Name) -> bool {
    same(&a.bytes, &b.bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORDS: [&str; RESERVED_COUNT] = [
        "admin",
        "administrator",
        "root",
        "system",
        "owner",
        "staff",
        "support",
        "help",
        "security",
        "abuse",
        "moderator",
        "postmaster",
        "hostmaster",
        "webmaster",
        "noreply",
        "no-reply",
        "mail",
        "email",
        "www",
        "api",
        "git",
        "code",
        "id",
        "auth",
        "metrics",
        "docs",
        "status",
        "files",
        "photos",
        "chat",
        "calendar",
        "contacts",
        "passwords",
        "backups",
        "demo",
        "relay",
        "unlock",
        "alerts",
        "storage",
        "login",
        "logout",
        "signin",
        "signup",
        "sign-in",
        "sign-up",
        "register",
        "account",
        "accounts",
        "settings",
        "profile",
        "new",
        "explore",
        "search",
        "about",
        "invite",
        "invites",
        "org",
        "orgs",
        "organisation",
        "organization",
        "team",
        "teams",
        "commonty",
        "fleet",
        "box",
        "boxes",
        "worker",
        "null",
        "undefined",
        "anonymous",
        "guest",
        "everyone",
        "public",
        "private",
        "me",
        "self",
        "notices",
        "notice",
        "info",
        "contact",
        "hello",
        "billing",
        "verify",
        "verification",
        "mailer-daemon",
        "mailer",
        "daemon",
        "bounce",
        "bounces",
        "news",
        "newsletter",
        "updates",
        "update",
        "official",
        "team-commonty",
        "ops",
    ];

    // each reserved word is itself a well-formed name, and is the word at its index
    #[test]
    fn reserved_words() {
        for (i, w) in WORDS.iter().enumerate() {
            assert!(well_formed(w.as_bytes()), "{w}");
            assert!(
                reserved_is(w.as_bytes(), i) && reserved(w.as_bytes()),
                "{w}"
            );
        }
        assert!(!reserved_is(b"admin", RESERVED_COUNT));
    }

    #[test]
    fn stems() {
        for w in [
            "commonty-support",
            "admin2",
            "security-team",
            "c0mmonty",
            "0fficial",
            "notices",
            "mailer-daemon",
            "admin1",
            "my-c0mm0nty",
            "supp0rt",
            "badminton",
            "supportive",
            "adm1n",
            "secur1ty",
            "5upport",
            "c0mm0nty",
            "0ff1c1al",
            "4dmin",
            "securi7y",
            "s3curity",
        ] {
            assert!(well_formed(w.as_bytes()), "{w}");
            assert!(!valid(w.as_bytes()), "{w}");
        }
        for w in ["david", "lingyun", "sam", "commont", "adm2n", "o1"] {
            assert!(valid(w.as_bytes()), "{w}");
        }
        // a name the log already holds keeps standing under the older rule
        for w in ["c0mmonty", "notices", "badminton", "david"] {
            assert!(standing(w.as_bytes()) && Name::stored(w.as_bytes()).is_some(), "{w}");
        }
        assert!(Name::new(b"notices").is_none() && !standing(b"admin"));
        assert!(contains(b"xadmin", b"admin") && contains(b"adminx", b"admin"));
        assert!(!contains(b"adm", b"admin"));
        assert!(!stem_is(b"admin", STEM_COUNT));
    }
}

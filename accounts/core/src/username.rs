// The username rule (docs/design/accounts.md, What an account has): lowercase
// letters, digits and hyphens, 2 to 39 bytes, no hyphen first, last or twice in
// a row (as GitHub), and not a reserved word. Names are bytes: the check never
// decodes text, so a name that passes is plain ASCII.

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
// they were someone (null, guest, everyone).
// "www" spelled out: a literal of one repeated byte reaches Aeneas as an array repeat, which it
// does not translate
fn www(s: &[u8]) -> bool {
    s.len() == 3 && s[0] == 119 && s[1] == 119 && s[2] == 119
}

pub const RESERVED_COUNT: usize = 76;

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
        _ => false,
    }
}

pub fn reserved(s: &[u8]) -> bool {
    let mut i = 0;
    while i < RESERVED_COUNT {
        if reserved_is(s, i) {
            return true;
        }
        i += 1;
    }
    false
}

pub fn valid(s: &[u8]) -> bool {
    well_formed(s) && !reserved(s)
}

// A checked name: the only way to make one is `Name::new`, so a `Name` held
// anywhere passed `valid`.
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
}

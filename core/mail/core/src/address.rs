// Addresses (docs/design/email.md, Addresses): the part before
// `@commonty.org`. A username never holds a dot (accounts.md: letters, digits,
// hyphens); an alias always does, so the two never meet. Addresses are bytes,
// lowercased once on the way in; nothing here decodes text.

pub const DOT: u8 = 46;
pub const HYPHEN: u8 = 45;
pub const MIN_NAME: usize = 2;
pub const MAX_NAME: usize = 39;
pub const MIN_ALIAS: usize = 3;
// RFC 5321's limit on the part before the @
pub const MAX_ALIAS: usize = 64;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum AddressKind {
    Username,
    Alias,
    Neither,
}

pub fn letter_or_digit(b: u8) -> bool {
    (b >= 97 && b <= 122) || (b >= 48 && b <= 57)
}

pub fn address_byte(b: u8) -> bool {
    letter_or_digit(b) || b == HYPHEN || b == DOT
}

pub fn has_dot(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        if s[i] == DOT {
            return true;
        }
        i += 1;
    }
    false
}

// every byte allowed, and no two separators in a row
fn bytes_ok(s: &[u8]) -> bool {
    let mut i = 0;
    while i < s.len() {
        if !address_byte(s[i]) {
            return false;
        }
        if !letter_or_digit(s[i]) && i + 1 < s.len() && !letter_or_digit(s[i + 1]) {
            return false;
        }
        i += 1;
    }
    true
}

// A username's shape, as accounts-core's well_formed: 2 to 39 bytes, letters,
// digits and single hyphens, none first or last, and so never a dot.
pub fn username_ok(s: &[u8]) -> bool {
    let n = s.len();
    n >= MIN_NAME
        && n <= MAX_NAME
        && letter_or_digit(s[0])
        && letter_or_digit(s[n - 1])
        && !has_dot(s)
        && bytes_ok(s)
}

// An alias: 3 to 64 bytes, letters, digits, single dots and hyphens, a letter
// or digit first and last, and at least one dot (`shop.x7f2`).
pub fn alias_ok(s: &[u8]) -> bool {
    let n = s.len();
    n >= MIN_ALIAS
        && n <= MAX_ALIAS
        && letter_or_digit(s[0])
        && letter_or_digit(s[n - 1])
        && has_dot(s)
        && bytes_ok(s)
}

pub fn kind(s: &[u8]) -> AddressKind {
    if username_ok(s) {
        AddressKind::Username
    } else if alias_ok(s) {
        AddressKind::Alias
    } else {
        AddressKind::Neither
    }
}

pub fn lower_byte(b: u8) -> u8 {
    if b >= 65 && b <= 90 {
        b + 32
    } else {
        b
    }
}

// Mail systems treat the part before the @ as case-blind in practice: it is
// lowercased before any rule sees it.
pub fn lower(s: &[u8]) -> Vec<u8> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < s.len() {
        v.push(lower_byte(s[i]));
        i += 1;
    }
    v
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

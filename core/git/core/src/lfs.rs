// Git LFS pointer files (git-lfs's spec/v1): the small text file a large
// file is in git as, naming the object by the SHA-256 of its bytes. A box
// serves an object only for a pointer in a commit it serves, and only bytes
// that hash to the pointer's oid (docs/design/git.md, Large files).

// an object may be up to 5 GB; a file in git itself, 100 MB
pub const MOST_OBJECT: u64 = 5_000_000_000;
// git-lfs writes pointers well under this, and reads nothing larger as one
pub const MOST_POINTER: usize = 1024;

const VERSION: &[u8] = b"version https://git-lfs.github.com/spec/v1\n";
const OID: &[u8] = b"oid sha256:";
const SIZE: &[u8] = b"size ";

fn hex_lower(b: u8) -> bool {
    (b >= b'0' && b <= b'9') || (b >= b'a' && b <= b'f')
}

// an object's name: 64 lowercase hex
pub fn oid_ok(s: &[u8]) -> bool {
    if s.len() != 64 {
        return false;
    }
    let mut i = 0;
    while i < 64 {
        if !hex_lower(s[i]) {
            return false;
        }
        i += 1;
    }
    true
}

fn starts_with(s: &[u8], at: usize, p: &[u8]) -> bool {
    if at + p.len() > s.len() {
        return false;
    }
    let mut i = 0;
    while i < p.len() {
        if s[at + i] != p[i] {
            return false;
        }
        i += 1;
    }
    true
}

// the end of the line starting at `at` (the index of its '\n'), if it has one
fn line_end(s: &[u8], at: usize) -> Option<usize> {
    let mut i = at;
    while i < s.len() {
        if s[i] == b'\n' {
            return Some(i);
        }
        i += 1;
    }
    None
}

// A pointer's oid (as its 64 hex bytes' start) and size. Its lines: the
// version first, then keys in order, each "key value\n"; "oid" and "size"
// must be there, and other keys (extensions, "ext-0-...") may come between,
// in order, as git-lfs writes them. Anything else is not a pointer.
pub fn pointer(s: &[u8]) -> Option<(usize, u64)> {
    if s.len() > MOST_POINTER || !starts_with(s, 0, VERSION) {
        return None;
    }
    let mut at = VERSION.len();
    let mut oid: Option<usize> = None;
    let mut size: Option<u64> = None;
    // the key before, so keys come in order and once each
    let mut prev_start = 0;
    let mut prev_len = 0;
    while at < s.len() {
        let end = line_end(s, at)?;
        // the key: up to the first space
        let mut k = at;
        while k < end && s[k] != b' ' {
            k += 1;
        }
        if k == at || k == end {
            return None;
        }
        let key_len = k - at;
        if prev_len > 0 && !key_after(s, prev_start, prev_len, at, key_len) {
            return None;
        }
        prev_start = at;
        prev_len = key_len;
        if starts_with(s, at, OID) {
            let v = at + OID.len();
            if end - v != 64 || !oid_ok(&s[v..end]) {
                return None;
            }
            oid = Some(v);
        } else if starts_with(s, at, SIZE) {
            let v = at + SIZE.len();
            size = Some(number(s, v, end)?);
        } else {
            let mut i = at;
            while i < k {
                let b = s[i];
                if !((b >= b'a' && b <= b'z') || (b >= b'0' && b <= b'9') || b == b'-' || b == b'.') {
                    return None;
                }
                i += 1;
            }
        }
        at = end + 1;
    }
    match (oid, size) {
        (Some(o), Some(n)) => Some((o, n)),
        _ => None,
    }
}

// whether key b (at bs, bl long) sorts after key a, bytewise
fn key_after(s: &[u8], a: usize, al: usize, b: usize, bl: usize) -> bool {
    let mut i = 0;
    while i < al && i < bl {
        if s[a + i] != s[b + i] {
            return s[b + i] > s[a + i];
        }
        i += 1;
    }
    bl > al
}

// a decimal size, no sign, no leading zero but "0", at most MOST_OBJECT
fn number(s: &[u8], from: usize, to: usize) -> Option<u64> {
    if from >= to || to - from > 10 || (s[from] == b'0' && to - from > 1) {
        return None;
    }
    let mut n: u64 = 0;
    let mut i = from;
    while i < to {
        let b = s[i];
        if b < b'0' || b > b'9' {
            return None;
        }
        n = n * 10 + (b - b'0') as u64;
        i += 1;
    }
    if n > MOST_OBJECT {
        return None;
    }
    Some(n)
}

// Names a repository, a ref and a topic may have. Each is checked before it
// reaches a path on a box, a URL or a git command, so a name is only a name.

pub const MOST_REPO: usize = 100;
pub const MOST_REF: usize = 255;
pub const MOST_TOPIC: usize = 50;

fn lower_alnum(b: u8) -> bool {
    (b >= b'a' && b <= b'z') || (b >= b'0' && b <= b'9')
}

fn alnum(b: u8) -> bool {
    lower_alnum(b) || (b >= b'A' && b <= b'Z')
}

// A repository, as GitHub has them: 1 to 100 of A-Z, a-z, 0-9, '.', '_'
// and '-', beginning with a letter or digit, with no ".." and not ending
// in ".git" in any case (the clone address adds it). Shown as typed
// (`MyApp`); one owner's names are unique without case, and a name in any
// case finds its repository: everything is kept under `key` of the name.
pub fn repo_ok(s: &[u8]) -> bool {
    let n = s.len();
    if n == 0 || n > MOST_REPO || !alnum(s[0]) {
        return false;
    }
    let mut i = 0;
    while i < n {
        let b = s[i];
        if !(alnum(b) || b == b'.' || b == b'_' || b == b'-') {
            return false;
        }
        if b == b'.' && i + 1 < n && s[i + 1] == b'.' {
            return false;
        }
        i += 1;
    }
    !ends_with(&key(s), b".git")
}

// What a repository is kept and found under: its name, lowercased (ASCII
// only, as names are). Names that differ by case alone have one key
pub fn key(s: &[u8]) -> Vec<u8> {
    s.to_ascii_lowercase()
}

// `key` for a name held as text
pub fn repo_key(s: &str) -> String {
    s.to_ascii_lowercase()
}

// whether two names are one repository's
pub fn same_repo(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

// A topic: 1 to 50 of a-z, 0-9 and '-', beginning with a letter or digit.
pub fn topic_ok(s: &[u8]) -> bool {
    let n = s.len();
    if n == 0 || n > MOST_TOPIC || !lower_alnum(s[0]) {
        return false;
    }
    let mut i = 0;
    while i < n {
        if !(lower_alnum(s[i]) || s[i] == b'-') {
            return false;
        }
        i += 1;
    }
    true
}

fn ends_with(s: &[u8], tail: &[u8]) -> bool {
    if s.len() < tail.len() {
        return false;
    }
    let start = s.len() - tail.len();
    let mut i = 0;
    while i < tail.len() {
        if s[start + i] != tail[i] {
            return false;
        }
        i += 1;
    }
    true
}

fn starts_with(s: &[u8], head: &[u8]) -> bool {
    if s.len() < head.len() {
        return false;
    }
    let mut i = 0;
    while i < head.len() {
        if s[i] != head[i] {
            return false;
        }
        i += 1;
    }
    true
}

// a byte a ref may hold: printable ASCII but space and ~ ^ : ? * [ \ (git
// check-ref-format), and no '@', '"', '<', '>', '|' or '`', which mean
// something to shells and pages
fn ref_byte(b: u8) -> bool {
    b > 32
        && b < 127
        && b != b'~'
        && b != b'^'
        && b != b':'
        && b != b'?'
        && b != b'*'
        && b != b'['
        && b != b'\\'
        && b != b'@'
        && b != b'"'
        && b != b'<'
        && b != b'>'
        && b != b'|'
        && b != b'`'
}

// one '/'-separated part: not empty, not beginning with '.', not ending in
// ".lock" or '.'
fn part_ok(s: &[u8], start: usize, end: usize) -> bool {
    if end <= start || s[start] == b'.' || s[end - 1] == b'.' {
        return false;
    }
    let len = end - start;
    if len >= 5 {
        let lock = b".lock";
        let mut same = true;
        let mut i = 0;
        while i < 5 {
            if s[end - 5 + i] != lock[i] {
                same = false;
            }
            i += 1;
        }
        if same {
            return false;
        }
    }
    true
}

// A branch or a tag: refs/heads/<name> or refs/tags/<name>, at most 255
// bytes, as `git check-ref-format` allows with the bytes above, no "..", and
// every part as part_ok says.
pub fn ref_ok(s: &[u8]) -> bool {
    let n = s.len();
    if n > MOST_REF {
        return false;
    }
    let head = if starts_with(s, b"refs/heads/") {
        11
    } else if starts_with(s, b"refs/tags/") {
        10
    } else {
        return false;
    };
    if n == head {
        return false;
    }
    let mut i = 0;
    while i < n {
        if !ref_byte(s[i]) {
            return false;
        }
        if s[i] == b'.' && i + 1 < n && s[i + 1] == b'.' {
            return false;
        }
        i += 1;
    }
    let mut start = 0;
    let mut j = 0;
    while j <= n {
        if j == n || s[j] == b'/' {
            if !part_ok(s, start, j) {
                return false;
            }
            start = j + 1;
        }
        j += 1;
    }
    true
}

// the branch a ref names, if it is one
pub fn is_branch(s: &[u8]) -> bool {
    starts_with(s, b"refs/heads/")
}

// a branch's short name (`main`, `feature/x`): what refs/heads/<name> allows
pub fn branch_ok(s: &[u8]) -> bool {
    if s.is_empty() || s.len() + 11 > MOST_REF {
        return false;
    }
    let mut full = b"refs/heads/".to_vec();
    full.extend_from_slice(s);
    ref_ok(&full)
}

fn hex_lower(b: u8) -> bool {
    (b >= b'0' && b <= b'9') || (b >= b'a' && b <= b'f')
}

// a large file's name (git-lfs): 64 lowercase hex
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

// The patterns rules match names with, as GitHub's rulesets have them
// (fnmatch): `*` any run of bytes but `/`, `**` any run at all, `?` one byte
// but `/`, anything else itself. No classes, no escapes. Worked out as a
// table, row by row, so no pattern can make it slow: at most
// pattern × name steps.

pub fn matches(pat: &[u8], s: &[u8]) -> bool {
    let n = s.len();
    // row[j]: the pattern so far matches s[..j]
    let mut row = vec![false; n + 1];
    row[0] = true;
    let mut p = 0;
    while p < pat.len() {
        let mut next = vec![false; n + 1];
        if pat[p] == b'*' {
            let double = p + 1 < pat.len() && pat[p + 1] == b'*';
            let mut j = 0;
            let mut reach = false;
            while j <= n {
                // a star takes s[..j] once some earlier j' matched and
                // nothing between is a '/' (unless double)
                if row[j] {
                    reach = true;
                }
                next[j] = reach;
                if j < n && s[j] == b'/' && !double {
                    reach = false;
                }
                j += 1;
            }
            p += if double { 2 } else { 1 };
        } else {
            let mut j = 0;
            while j < n {
                if row[j] && (pat[p] == s[j] || (pat[p] == b'?' && s[j] != b'/')) {
                    next[j + 1] = true;
                }
                j += 1;
            }
            p += 1;
        }
        row = next;
    }
    row[n]
}

//! Manual order as fractional keys (docs/design/projects.md, Data model):
//! strings over the digits 0-9 A-Z a-z, compared as bytes, with a key
//! between any two. Ties between keys two devices made at once are broken
//! by the issue's id where they are used
const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
const BASE: u8 = 62;

fn val(c: u8) -> u8 {
    DIGITS.iter().position(|&d| d == c).unwrap_or(0) as u8
}

/// Whether a key is one this module makes: never empty, never ending in the
/// lowest digit (so there is always room before it), at most 256 bytes
pub fn valid(k: &str) -> bool {
    !k.is_empty() && k.len() <= 256 && k.bytes().all(|c| DIGITS.contains(&c)) && !k.ends_with('0')
}

fn vals(k: Option<&str>) -> Option<Vec<u8>> {
    k.filter(|k| valid(k)).map(|k| k.bytes().map(val).collect())
}

/// A key strictly between `a` and `b` (None meaning the ends); keys that
/// are not valid count as ends, and `b` not after `a` as no `b`
pub fn between(a: Option<&str>, b: Option<&str>) -> String {
    let a = vals(a).unwrap_or_default();
    let b = vals(b).filter(|b| *b > a);
    mid(&a, b.as_deref()).into_iter().map(|v| DIGITS[v as usize] as char).collect()
}

// a < b, neither ending in 0; missing digits of `a` count as 0
fn mid(a: &[u8], b: Option<&[u8]>) -> Vec<u8> {
    if let Some(b) = b {
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(0) == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut out = b[..n].to_vec();
            out.extend(mid(a.get(n..).unwrap_or(&[]), Some(&b[n..])));
            return out;
        }
    }
    let da = a.first().copied().unwrap_or(0);
    let db = b.map_or(BASE, |b| b[0]);
    if db > da + 1 {
        return vec![(da + db) / 2];
    }
    if let Some(b) = b {
        if b.len() > 1 {
            // b's first digit alone is after a and before b
            return vec![db];
        }
    }
    let mut out = vec![da];
    out.extend(mid(a.get(1..).unwrap_or(&[]), None));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn ends_and_middles() {
        let a = between(None, None);
        let b = between(Some(&a), None);
        let c = between(None, Some(&a));
        assert!(c < a && a < b, "{c} {a} {b}");
        let m = between(Some(&a), Some(&b));
        assert!(a < m && m < b);
        for k in [&a, &b, &c, &m] {
            assert!(valid(k), "{k}");
        }
        assert_eq!(between(Some("1"), Some("1V")), "1F");
        let tight = between(Some("1"), Some("2"));
        assert!("1" < tight.as_str() && tight.as_str() < "2" && valid(&tight));
    }

    proptest! {
        #[test]
        fn always_strictly_between(ops in proptest::collection::vec(0usize..1000, 1..80)) {
            let mut keys = vec![between(None, None)];
            for x in ops {
                keys.sort();
                let at = x % (keys.len() + 1);
                let lo = at.checked_sub(1).map(|i| keys[i].clone());
                let hi = keys.get(at).cloned();
                let k = between(lo.as_deref(), hi.as_deref());
                prop_assert!(valid(&k), "{}", k);
                if let Some(lo) = &lo { prop_assert!(lo < &k, "{} {}", lo, k); }
                if let Some(hi) = &hi { prop_assert!(&k < hi, "{} {}", k, hi); }
                keys.push(k);
            }
        }
    }
}

//! New passwords, made here for the browser extension and any screen that
//! wants one (docs/design/extension.md)

const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const DIGITS: &[u8] = b"23456789";
// those that nearly every site takes
const SYMBOLS: &[u8] = b"!@#$%^&*-_=+";
/// The shortest and the longest made
pub const LENGTHS: std::ops::RangeInclusive<usize> = 8..=64;

// one of `n`, each as likely as another
fn below(n: usize) -> usize {
    let n = n.clamp(1, 256);
    let fair = 256 - 256 % n;
    loop {
        let b = usize::from(crate::crypto::random::<1>()[0]);
        if b < fair {
            return b % n;
        }
    }
}

/// A password of `length` characters, without letters that look alike; at
/// least one of each kind asked for, as many sites want. Digits and symbols can
/// be left out for a site that takes none
pub fn password(length: usize, digits: bool, symbols: bool) -> String {
    let length = length.clamp(*LENGTHS.start(), *LENGTHS.end());
    let kinds: Vec<&[u8]> = [Some(UPPER), Some(LOWER), digits.then_some(DIGITS), symbols.then_some(SYMBOLS)].into_iter().flatten().collect();
    let all = kinds.concat();
    // made again until each kind is in it, so none has a place of its own
    loop {
        let p: Vec<u8> = (0..length).map(|_| all[below(all.len())]).collect();
        if kinds.iter().all(|k| p.iter().any(|c| k.contains(c))) {
            return p.into_iter().map(char::from).collect();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_is_in_it_and_no_two_are_alike() {
        let mut seen = std::collections::HashSet::new();
        for i in 0..2000 {
            let p = password(20, i % 3 != 0, i % 2 == 0);
            assert_eq!(p.len(), 20);
            for k in [UPPER, LOWER] {
                assert!(p.bytes().any(|c| k.contains(&c)), "{p}");
            }
            assert_eq!(p.bytes().any(|c| DIGITS.contains(&c)), i % 3 != 0, "{p}");
            assert_eq!(p.bytes().any(|c| SYMBOLS.contains(&c)), i % 2 == 0, "{p}");
            assert!(!p.contains(['0', 'O', '1', 'l', 'I']), "{p}");
            assert!(seen.insert(p));
        }
        assert_eq!((password(0, true, true).len(), password(9999, false, false).len()), (8, 64));
    }

    // every character comes, about as often as another
    #[test]
    fn no_character_is_favoured() {
        let n = UPPER.len() + LOWER.len() + DIGITS.len() + SYMBOLS.len();
        let mut count = vec![0u32; n];
        for _ in 0..n * 1000 {
            count[below(n)] += 1;
        }
        assert!(count.iter().all(|c| (700..1300).contains(c)), "{count:?}");
    }
}

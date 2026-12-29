//! New passwords, made here for the browser extension and any screen that
//! wants one (docs/design/extension.md)

const UPPER: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ";
const LOWER: &[u8] = b"abcdefghijkmnopqrstuvwxyz";
const DIGITS: &[u8] = b"23456789";
// those that nearly every site takes
const SYMBOLS: &[u8] = b"!@#$%^&*-_=+";
/// The shortest and the longest made
pub const LENGTHS: std::ops::RangeInclusive<usize> = 8..=64;
/// The longest there can be, one of words too
pub const LONGEST: usize = 96;

/// The fewest and the most words of one made of words; the screens ask for five
pub const WORDS: std::ops::RangeInclusive<usize> = 3..=8;

// 7776 words that are easy to say and type, one to a line under a line that says whose
const LIST: &str = include_str!("../pages/words.txt");

// one of `n`, each as likely as another
fn below(n: usize) -> usize {
    const ALL: usize = 1 << 16;
    let n = n.clamp(1, ALL);
    let fair = ALL - ALL % n;
    loop {
        let b = usize::from(u16::from_le_bytes(crate::crypto::random::<2>()));
        if b < fair {
            return b % n;
        }
    }
}

/// A password of so many words, easy to say. With `digit` also a capital and a
/// digit, for a site that wants them
pub fn words(count: usize, digit: bool) -> String {
    let list: Vec<&str> = LIST.lines().skip(1).collect();
    let count = count.clamp(*WORDS.start(), *WORDS.end());
    let mut picked: Vec<String> = (0..count).map(|_| list[below(list.len())].to_string()).collect();
    if digit {
        picked[0][..1].make_ascii_uppercase();
        picked[below(count)].push_str(&(2 + below(8)).to_string());
    }
    picked.join("-")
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

    // Threat: words that come more often than others, or from a list cut short, make
    // the password weaker than it is said to be
    #[test]
    fn words_come_from_the_whole_list() {
        let list: std::collections::HashSet<&str> = LIST.lines().skip(1).collect();
        assert_eq!((list.len(), LIST.lines().count()), (7776, 7777));
        assert!(list.iter().all(|w| (3..=9).contains(&w.len()) && w.bytes().all(|b| b.is_ascii_lowercase() || b == b'-')));
        let mut count = [0u32; 8];
        for _ in 0..80_000 {
            count[below(7776) / 972] += 1;
        }
        assert!(count.iter().all(|c| (9_000..11_000).contains(c)), "{count:?}");
        let all: Vec<&str> = LIST.lines().skip(1).collect();
        let mut seen = std::collections::HashSet::new();
        for i in 0..500 {
            let plain = words(5, false);
            assert!(plain.bytes().all(|b| b.is_ascii_lowercase() || b == b'-'), "{plain}");
            // a few words have a hyphen of their own
            assert!((4..=9).contains(&plain.matches('-').count()), "{plain}");
            assert!(plain.split('-').next().is_some_and(|w| all.iter().any(|l| l.split('-').next() == Some(w))), "{plain}");
            let more = words(3 + i % 6, true);
            assert!(more.starts_with(|c: char| c.is_ascii_uppercase()) && more.bytes().filter(u8::is_ascii_digit).count() == 1 && more.len() <= LONGEST, "{more}");
            assert!(seen.insert(plain) && seen.insert(more));
        }
        assert!(words(0, false).matches('-').count() >= 2 && words(99, false).matches('-').count() < 16);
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

//! Word pieces: a line cut as the model was taught, by sentencepiece's pair
//! merging. The vocabulary lies in the words' network's file
//! (`convert.py`, `pieces`): each piece in the order of its number, with
//! its kind and its length. Two neighbours that make a piece are joined, the
//! earliest piece first, until none do; a letter no piece has goes in as its
//! bytes.
use std::collections::{BinaryHeap, HashMap};

/// The end of a line, and what fills it up
const END: i32 = 1;
const PAD: i32 = 0;
/// What is read of a line: no search is longer, and the model takes 64 pieces
const MOST_LETTERS: usize = 512;
const MOST_PIECES: usize = 1 << 20;

// sentencepiece's kinds
const NORMAL: u8 = 1;
const WHOLE: u8 = 4;
const BYTE: u8 = 6;

pub struct Pieces {
    of: HashMap<Box<str>, i32>,
    /// the numbers of those that merge, apart from the ones only found whole
    whole: Vec<(Box<str>, i32)>,
    bytes: [i32; 256],
}

impl Pieces {
    /// None: not a vocabulary
    pub fn read(mut b: &[u8]) -> Option<Pieces> {
        let (mut of, mut whole, mut bytes) = (HashMap::new(), Vec::<(Box<str>, i32)>::new(), [-1; 256]);
        let mut n = 0;
        while let Some((head, rest)) = b.split_first_chunk::<3>() {
            let long = usize::from(u16::from_le_bytes([head[1], head[2]]));
            let text = std::str::from_utf8(rest.get(..long)?).ok()?;
            b = &rest[long..];
            match head[0] {
                NORMAL => drop(of.insert(text.into(), n)),
                WHOLE => whole.push((text.into(), n)),
                BYTE => bytes[usize::from(u8::from_str_radix(text.strip_prefix("<0x")?.strip_suffix('>')?, 16).ok()?)] = n,
                _ => {}
            }
            n += 1;
            if n as usize > MOST_PIECES {
                return None;
            }
        }
        // the spaces typed in a row are one piece; the marks a line cannot hold are left out
        whole.retain(|(t, _)| t.chars().all(|c| c == '▁'));
        whole.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
        (b.is_empty() && !of.is_empty() && bytes.iter().all(|i| *i >= 0)).then_some(Pieces { of, whole, bytes })
    }

    /// The line's pieces, `long` of them: cut or filled up, its end marked.
    /// Small letters, as the model was taught, and one space between words
    /// however many were typed
    pub fn line(&self, text: &str, long: usize) -> Vec<i32> {
        // the line as a whole, not letter by letter: a Greek sigma at a word's end is another letter
        let text = text.chars().take(MOST_LETTERS).collect::<String>().to_lowercase().split_whitespace().collect::<Vec<_>>().join("▁");
        let mut out = Vec::with_capacity(long);
        let mut rest = text.as_str();
        while !rest.is_empty() && out.len() < long {
            if let Some((t, n)) = self.whole.iter().find(|(t, _)| rest.starts_with(t.as_ref())) {
                out.push(*n);
                rest = &rest[t.len()..];
                continue;
            }
            // up to the next spaces that are a piece of their own
            let end = rest.find("▁▁").unwrap_or(rest.len());
            self.merge(&rest[..end], &mut out);
            rest = &rest[end..];
        }
        out.truncate(long.saturating_sub(1));
        out.push(END);
        out.resize(long, PAD);
        out
    }

    fn merge(&self, text: &str, out: &mut Vec<i32>) {
        // each letter: where it begins and ends, and its neighbours. One that was joined to the one before is empty
        struct Bit { from: usize, to: usize, before: usize, after: usize }
        const NONE: usize = usize::MAX;
        let mut bits: Vec<Bit> = text.char_indices().enumerate().map(|(i, (at, c))| Bit { from: at, to: at + c.len_utf8(), before: i.wrapping_sub(1), after: i + 1 }).collect();
        if let Some(l) = bits.last_mut() {
            l.after = NONE;
        }
        // the earliest piece first, and of the same the one most to the left
        let mut pairs: BinaryHeap<std::cmp::Reverse<(i32, usize, usize, usize)>> = BinaryHeap::new();
        let pair = |bits: &[Bit], a: usize, b: usize| {
            if a == NONE || b == NONE {
                return None;
            }
            let n = *self.of.get(&text[bits[a].from..bits[b].to])?;
            Some(std::cmp::Reverse((n, a, b, bits[b].to)))
        };
        pairs.extend((1..bits.len()).filter_map(|b| pair(&bits, b - 1, b)));
        while let Some(std::cmp::Reverse((n, a, b, to))) = pairs.pop() {
            // one of the two was joined to another meanwhile
            if bits[a].from == bits[a].to || bits[a].after != b || bits[b].to != to || self.of.get(&text[bits[a].from..to]) != Some(&n) {
                continue;
            }
            let after = bits[b].after;
            (bits[a].to, bits[a].after) = (to, after);
            bits[b].from = bits[b].to;
            if after != NONE {
                bits[after].before = a;
            }
            pairs.extend([pair(&bits, bits[a].before, a), pair(&bits, a, after)].into_iter().flatten());
        }
        for b in bits.iter().filter(|b| b.from != b.to) {
            let piece = &text[b.from..b.to];
            match self.of.get(piece) {
                Some(n) => out.push(*n),
                None => out.extend(piece.bytes().map(|b| self.bytes[usize::from(b)])),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn vocabulary(pieces: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |kind: u8, t: &str| {
            out.push(kind);
            out.extend((t.len() as u16).to_le_bytes());
            out.extend(t.as_bytes());
        };
        for (kind, t) in [(3, "<pad>"), (3, "<eos>"), (3, "<bos>"), (2, "<unk>")] {
            put(kind, t);
        }
        (0..256).for_each(|b| put(BYTE, &format!("<0x{b:02X}>")));
        put(WHOLE, "▁▁");
        pieces.iter().for_each(|p| put(NORMAL, p));
        out
    }
    const FIRST: i32 = 261;

    #[test]
    fn the_earliest_piece_is_joined_first_and_a_letter_without_one_is_its_bytes() {
        let p = Pieces::read(&vocabulary(&["og", "do", "dog", "▁a", "d", "o", "g", "▁", "a"])).unwrap();
        let n = |i: i32| FIRST + i;
        // "og" comes before "do", so "dog" is d + og
        assert_eq!(p.line("Dog a", 6), [n(2), n(3), END, PAD, PAD, PAD]);
        assert_eq!(p.line("do", 3), [n(1), END, PAD]);
        assert_eq!(p.line("é", 4), [4 + 0xc3, 4 + 0xa9, END, PAD]);
        // however many spaces, it is one; a piece kept whole is never cut; and a line cut short still ends
        assert_eq!(p.line(" a \t a ", 4), [n(8), n(3), END, PAD]);
        assert_eq!(p.line("a▁▁a", 5), [n(8), 260, n(8), END, PAD]);
        assert_eq!(p.line("dog dog dog dog", 3), [n(2), n(7), END]);
        assert_eq!(p.line("  ", 2), [END, PAD]);
    }

    #[test]
    fn what_is_no_vocabulary_is_refused() {
        let good = vocabulary(&["a"]);
        assert!(Pieces::read(&good).is_some());
        for cut in 0..good.len() {
            assert!(Pieces::read(&good[..cut]).is_none(), "{cut}");
        }
        assert!(Pieces::read(&[NORMAL, 1, 0, 0xff]).is_none());
    }
}

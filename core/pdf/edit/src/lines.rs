//! Text put on a page, broken into lines. In Helvetica, which every program
//! that shows a PDF has: no font goes into the file, but it has only the
//! letters of Western Europe. Another font for the others belongs here.
use commonty_pdf::encoding::{decode, Base};

/// Space around the text in its box
pub const PAD: f64 = 2.0;
/// From one line to the next, and from a line's top to the feet of its letters, for a size of 1
pub const PITCH: f64 = 1.2;
pub const RISE: f64 = 0.93;

// how wide each letter of WinAnsi from 0x20 is, in thousandths of the size
#[rustfmt::skip]
const WIDE: [u16; 224] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, 278, 278, 584, 584, 584, 556,
    1015, 667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, 722, 778,
    667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, 278, 278, 278, 469, 556,
    333, 556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, 556, 556,
    556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, 334, 260, 334, 584, 0,
    556, 0, 222, 556, 333, 1000, 556, 556, 333, 1000, 667, 333, 1000, 0, 611, 0,
    0, 222, 222, 333, 333, 350, 556, 1000, 333, 1000, 500, 333, 944, 0, 500, 667,
    278, 333, 556, 556, 556, 556, 260, 556, 333, 737, 370, 556, 584, 333, 737, 552,
    400, 549, 333, 333, 333, 576, 537, 333, 333, 333, 365, 556, 834, 834, 834, 611,
    667, 667, 667, 667, 667, 667, 1000, 722, 667, 667, 667, 667, 278, 278, 278, 278,
    722, 722, 778, 778, 778, 778, 778, 584, 778, 722, 722, 722, 722, 667, 667, 611,
    556, 556, 556, 556, 556, 556, 889, 500, 556, 556, 556, 556, 278, 278, 278, 278,
    556, 556, 556, 556, 556, 556, 556, 549, 611, 556, 556, 556, 556, 500, 556, 500,
];

/// The letter as the font's code, or none where it has none
pub fn code(c: char) -> Option<u8> {
    let c = if c == '\u{a0}' { ' ' } else { c };
    (0x20..=0xffu8).find(|b| decode(Base::WinAnsi, *b) == Some(c))
}

/// How wide `s` is at `size`; a letter the font lacks counts as a middling one
pub fn width(s: &str, size: f64) -> f64 {
    s.chars().map(|c| code(c).map_or(556.0, |b| f64::from(WIDE[usize::from(b) - 0x20]))).sum::<f64>() * size / 1000.0
}

/// `text` in lines no wider than `room`, broken between words, and in a word only where it is wider than that itself
pub fn lines(text: &str, size: f64, room: f64) -> Vec<String> {
    let fits = |w: f64| w <= room + 0.05;
    let mut out = vec![];
    for line in text.split('\n') {
        let (mut now, mut wide) = (String::new(), 0.0);
        for word in line.split_inclusive(' ') {
            // the space after a word may stand out
            if !now.is_empty() && !fits(wide + width(word.trim_end(), size)) {
                out.push(std::mem::take(&mut now));
                wide = 0.0;
            }
            for c in word.chars() {
                let w = width(c.encode_utf8(&mut [0; 4]), size);
                if c != ' ' && !now.is_empty() && !fits(wide + w) {
                    out.push(std::mem::take(&mut now));
                    wide = 0.0;
                }
                now.push(c);
                wide += w;
            }
        }
        out.push(now);
    }
    out.iter_mut().for_each(|l| l.truncate(l.trim_end().len()));
    out
}

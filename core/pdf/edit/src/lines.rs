//! Text put on a page, broken into lines. In Helvetica, or in a form's field in one of the others every program
//! that shows a PDF has (`Face`): no font goes into the file, but they have only the
//! letters of Western Europe. Another font for the others belongs here.
use commonty_pdf::encoding::{decode, Base};
use commonty_pdf::widths::{HELVETICA, HELVETICA_BOLD};

/// Space around the text in its box
pub const PAD: f64 = 2.0;
/// From one line to the next, and from a line's top to the feet of its letters, for a size of 1
pub const PITCH: f64 = 1.2;
pub const RISE: f64 = 0.93;

// how wide each letter of WinAnsi from 0x20 is in Times and its bold cut, in thousandths of the size
#[rustfmt::skip]
const TIMES: [u16; 224] = [
    250, 333, 408, 500, 500, 833, 778, 180, 333, 333, 500, 564, 250, 333, 250, 278,
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 278, 278, 564, 564, 564, 444,
    921, 722, 667, 667, 722, 611, 556, 722, 722, 333, 389, 722, 611, 889, 722, 722,
    556, 722, 667, 556, 611, 722, 722, 944, 722, 722, 611, 333, 278, 333, 469, 500,
    333, 444, 500, 444, 500, 444, 333, 500, 500, 278, 278, 500, 278, 778, 500, 500,
    500, 500, 333, 389, 278, 500, 500, 722, 500, 500, 444, 480, 200, 480, 541, 0,
    500, 0, 333, 500, 444, 1000, 500, 500, 333, 1000, 556, 333, 889, 0, 611, 0,
    0, 333, 333, 444, 444, 350, 500, 1000, 333, 980, 389, 333, 722, 0, 444, 722,
    250, 333, 500, 500, 500, 500, 200, 500, 333, 760, 276, 500, 564, 333, 760, 500,
    400, 549, 300, 300, 333, 576, 453, 333, 333, 300, 310, 500, 750, 750, 750, 444,
    722, 722, 722, 722, 722, 722, 889, 667, 611, 611, 611, 611, 333, 333, 333, 333,
    722, 722, 722, 722, 722, 722, 722, 564, 722, 722, 722, 722, 722, 722, 556, 500,
    444, 444, 444, 444, 444, 444, 667, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    500, 500, 500, 500, 500, 500, 500, 549, 500, 500, 500, 500, 500, 500, 500, 500,
];
#[rustfmt::skip]
const TIMES_BOLD: [u16; 224] = [
    250, 333, 555, 500, 500, 1000, 833, 278, 333, 333, 500, 570, 250, 333, 250, 278,
    500, 500, 500, 500, 500, 500, 500, 500, 500, 500, 333, 333, 570, 570, 570, 500,
    930, 722, 667, 722, 722, 667, 611, 778, 778, 389, 500, 778, 667, 944, 722, 778,
    611, 778, 722, 556, 667, 722, 722, 1000, 722, 722, 667, 333, 278, 333, 581, 500,
    333, 500, 556, 444, 556, 444, 333, 500, 556, 278, 333, 556, 278, 833, 556, 500,
    556, 556, 444, 389, 333, 556, 500, 722, 500, 500, 444, 394, 220, 394, 520, 0,
    500, 0, 333, 500, 500, 1000, 500, 500, 333, 1000, 556, 333, 1000, 0, 667, 0,
    0, 333, 333, 500, 500, 350, 500, 1000, 333, 1000, 389, 333, 722, 0, 444, 722,
    250, 333, 500, 500, 500, 500, 220, 500, 333, 747, 300, 500, 570, 333, 747, 500,
    400, 549, 300, 300, 333, 576, 540, 333, 333, 300, 330, 500, 750, 750, 750, 500,
    722, 722, 722, 722, 722, 722, 1000, 722, 667, 667, 667, 667, 389, 389, 389, 389,
    722, 722, 778, 778, 778, 778, 778, 570, 778, 722, 722, 722, 722, 722, 611, 556,
    500, 500, 500, 500, 500, 500, 722, 444, 444, 444, 444, 444, 278, 278, 278, 278,
    500, 556, 500, 500, 500, 500, 500, 549, 500, 556, 556, 556, 556, 500, 556, 500,
];

/// A font every program that shows a PDF has
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Face {
    #[default]
    Sans,
    SansBold,
    Serif,
    SerifBold,
}

impl Face {
    /// The one that looks most like a font of this name
    pub fn of(base: &str) -> Face {
        let n = base.to_ascii_lowercase();
        match (n.contains("times"), n.contains("bold")) {
            (false, false) => Face::Sans,
            (false, true) => Face::SansBold,
            (true, false) => Face::Serif,
            (true, true) => Face::SerifBold,
        }
    }
    pub fn base(self) -> &'static str {
        ["Helvetica", "Helvetica-Bold", "Times-Roman", "Times-Bold"][self as usize]
    }
    // what forms call it
    pub(crate) fn key(self) -> &'static str {
        ["Helv", "HeBo", "TiRo", "TiBo"][self as usize]
    }
    /// How wide `s` is at `size`; a letter the font lacks counts as a middling one
    pub fn width(self, s: &str, size: f64) -> f64 {
        let wide = |b: u8| match self {
            Face::Sans => HELVETICA[usize::from(b)],
            Face::SansBold => HELVETICA_BOLD[usize::from(b)],
            Face::Serif => TIMES[usize::from(b) - 0x20],
            Face::SerifBold => TIMES_BOLD[usize::from(b) - 0x20],
        };
        s.chars().map(|c| code(c).map_or(556.0, |b| f64::from(wide(b)))).sum::<f64>() * size / 1000.0
    }
}

/// The letter as the font's code, or none where it has none
pub fn code(c: char) -> Option<u8> {
    let c = if c == '\u{a0}' { ' ' } else { c };
    (0x20..=0xffu8).find(|b| decode(Base::WinAnsi, *b) == Some(c))
}

/// How wide `s` is in Helvetica (`Face::width`)
pub fn width(s: &str, size: f64) -> f64 {
    Face::Sans.width(s, size)
}

/// `text` in lines no wider than `room`, broken between words, and in a word only where it is wider than that itself
pub fn lines(text: &str, size: f64, room: f64) -> Vec<String> {
    lines_in(Face::Sans, text, size, room)
}

pub(crate) fn lines_in(face: Face, text: &str, size: f64, room: f64) -> Vec<String> {
    let fits = |w: f64| w <= room + 0.05;
    let mut out = vec![];
    for line in text.split('\n') {
        let (mut now, mut wide) = (String::new(), 0.0);
        for word in line.split_inclusive(' ') {
            // the space after a word may stand out
            if !now.is_empty() && !fits(wide + face.width(word.trim_end(), size)) {
                out.push(std::mem::take(&mut now));
                wide = 0.0;
            }
            for c in word.chars() {
                let w = face.width(c.encode_utf8(&mut [0; 4]), size);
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

//! Fax pictures (`CCITTFaxDecode`, 7.4.6): ITU-T T.4 in one and two dimensions and T.6, which is also
//! JBIG2's MMR. A row is kept as the places where its colour changes, the first of them to black.
use crate::cancel::Cancel;
use crate::error::Result;
use std::sync::OnceLock;

/// Black and white samples, a row at whole bytes, 1 is black
#[derive(Clone, Debug, PartialEq)]
pub struct Fax {
    pub bits: Vec<u8>,
    pub rows: usize,
    /// it ended early or could not be read whole
    pub damaged: bool,
    /// the bytes it took
    pub used: usize,
}

#[derive(Clone, Copy, Debug)]
pub struct Coding {
    /// below 0 is T.6; 0 is T.4 in one dimension; above 0 is T.4 in two
    pub k: i64,
    pub columns: usize,
    /// rows start at whole bytes
    pub aligned: bool,
    /// every row has its end marked
    pub marked: bool,
}

// a run's length and its code, as T.4 prints them (tables 2 and 3)
const WHITE: [(u16, &str); 91] = [
    (0, "00110101"), (1, "000111"), (2, "0111"), (3, "1000"), (4, "1011"), (5, "1100"), (6, "1110"), (7, "1111"), (8, "10011"), (9, "10100"),
    (10, "00111"), (11, "01000"), (12, "001000"), (13, "000011"), (14, "110100"), (15, "110101"), (16, "101010"), (17, "101011"), (18, "0100111"), (19, "0001100"),
    (20, "0001000"), (21, "0010111"), (22, "0000011"), (23, "0000100"), (24, "0101000"), (25, "0101011"), (26, "0010011"), (27, "0100100"), (28, "0011000"), (29, "00000010"),
    (30, "00000011"), (31, "00011010"), (32, "00011011"), (33, "00010010"), (34, "00010011"), (35, "00010100"), (36, "00010101"), (37, "00010110"), (38, "00010111"), (39, "00101000"),
    (40, "00101001"), (41, "00101010"), (42, "00101011"), (43, "00101100"), (44, "00101101"), (45, "00000100"), (46, "00000101"), (47, "00001010"), (48, "00001011"), (49, "01010010"),
    (50, "01010011"), (51, "01010100"), (52, "01010101"), (53, "00100100"), (54, "00100101"), (55, "01011000"), (56, "01011001"), (57, "01011010"), (58, "01011011"), (59, "01001010"),
    (60, "01001011"), (61, "00110010"), (62, "00110011"), (63, "00110100"),
    (64, "11011"), (128, "10010"), (192, "010111"), (256, "0110111"), (320, "00110110"), (384, "00110111"), (448, "01100100"), (512, "01100101"), (576, "01101000"), (640, "01100111"),
    (704, "011001100"), (768, "011001101"), (832, "011010010"), (896, "011010011"), (960, "011010100"), (1024, "011010101"), (1088, "011010110"), (1152, "011010111"), (1216, "011011000"),
    (1280, "011011001"), (1344, "011011010"), (1408, "011011011"), (1472, "010011000"), (1536, "010011001"), (1600, "010011010"), (1664, "011000"), (1728, "010011011"),
];
const BLACK: [(u16, &str); 91] = [
    (0, "0000110111"), (1, "010"), (2, "11"), (3, "10"), (4, "011"), (5, "0011"), (6, "0010"), (7, "00011"), (8, "000101"), (9, "000100"),
    (10, "0000100"), (11, "0000101"), (12, "0000111"), (13, "00000100"), (14, "00000111"), (15, "000011000"), (16, "0000010111"), (17, "0000011000"), (18, "0000001000"), (19, "00001100111"),
    (20, "00001101000"), (21, "00001101100"), (22, "00000110111"), (23, "00000101000"), (24, "00000010111"), (25, "00000011000"), (26, "000011001010"), (27, "000011001011"), (28, "000011001100"), (29, "000011001101"),
    (30, "000001101000"), (31, "000001101001"), (32, "000001101010"), (33, "000001101011"), (34, "000011010010"), (35, "000011010011"), (36, "000011010100"), (37, "000011010101"), (38, "000011010110"), (39, "000011010111"),
    (40, "000001101100"), (41, "000001101101"), (42, "000011011010"), (43, "000011011011"), (44, "000001010100"), (45, "000001010101"), (46, "000001010110"), (47, "000001010111"), (48, "000001100100"), (49, "000001100101"),
    (50, "000001010010"), (51, "000001010011"), (52, "000000100100"), (53, "000000110111"), (54, "000000111000"), (55, "000000100111"), (56, "000000101000"), (57, "000001011000"), (58, "000001011001"), (59, "000000101011"),
    (60, "000000101100"), (61, "000001011010"), (62, "000001100110"), (63, "000001100111"),
    (64, "0000001111"), (128, "000011001000"), (192, "000011001001"), (256, "000001011011"), (320, "000000110011"), (384, "000000110100"), (448, "000000110101"), (512, "0000001101100"), (576, "0000001101101"), (640, "0000001001010"),
    (704, "0000001001011"), (768, "0000001001100"), (832, "0000001001101"), (896, "0000001110010"), (960, "0000001110011"), (1024, "0000001110100"), (1088, "0000001110101"), (1152, "0000001110110"), (1216, "0000001110111"),
    (1280, "0000001010010"), (1344, "0000001010011"), (1408, "0000001010100"), (1472, "0000001010101"), (1536, "0000001011010"), (1600, "0000001011011"), (1664, "0000001100100"), (1728, "0000001100101"),
];
// of either colour
const LONG: [(u16, &str); 13] = [
    (1792, "00000001000"), (1856, "00000001100"), (1920, "00000001101"), (1984, "000000010010"), (2048, "000000010011"), (2112, "000000010100"), (2176, "000000010101"),
    (2240, "000000010110"), (2304, "000000010111"), (2368, "000000011100"), (2432, "000000011101"), (2496, "000000011110"), (2560, "000000011111"),
];
const LOOK: u32 = 13;

// what the next 13 bits begin with: the run and how many bits its code has, 0 for no code
fn table(black: bool) -> &'static [(u16, u8)] {
    static TABLES: OnceLock<[Vec<(u16, u8)>; 2]> = OnceLock::new();
    let all = TABLES.get_or_init(|| {
        [&WHITE, &BLACK].map(|codes| {
            let mut t = vec![(0u16, 0u8); 1 << LOOK];
            for (run, code) in codes.iter().chain(&LONG) {
                let n = code.len() as u32;
                let first = usize::from_str_radix(code, 2).unwrap_or(0) << (LOOK - n);
                t[first..first + (1 << (LOOK - n))].fill((*run, n as u8));
            }
            t
        })
    });
    &all[usize::from(black)]
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
}

impl Bits<'_> {
    // the next bits, up to 24, with zeros after the end
    fn peek(&self, n: u32) -> u32 {
        let b = |i: usize| u32::from(self.data.get(self.at / 8 + i).copied().unwrap_or(0));
        let v = b(0) << 24 | b(1) << 16 | b(2) << 8 | b(3);
        (v << (self.at % 8)) >> (32 - n)
    }
    fn over(&self) -> bool {
        self.at >= self.data.len() * 8
    }
    // an end-of-line here: eleven zeros or more, and a one
    fn line_end(&mut self) -> bool {
        if self.peek(11) != 0 {
            return false;
        }
        let mut i = self.at + 11;
        while i < self.data.len() * 8 {
            if i % 8 == 0 && self.data[i / 8] == 0 {
                i += 8;
            } else if self.data[i / 8] >> (7 - i % 8) & 1 == 1 {
                self.at = i + 1;
                return true;
            } else {
                i += 1;
            }
        }
        false
    }
    fn run(&mut self, black: bool) -> Option<usize> {
        let mut sum = 0;
        loop {
            let (run, n) = table(black)[self.peek(LOOK) as usize];
            if n == 0 || self.over() {
                return None;
            }
            self.at += usize::from(n);
            sum += usize::from(run);
            if run < 64 {
                return Some(sum);
            }
            if sum > 1 << 24 {
                return None;
            }
        }
    }
}

// a change at `p`; two at one place are none
fn change(row: &mut Vec<usize>, p: usize) {
    if row.last() == Some(&p) { row.pop(); } else { row.push(p); }
}

fn plain_row(b: &mut Bits, columns: usize, row: &mut Vec<usize>) -> Option<()> {
    let (mut at, mut black) = (0, false);
    while at < columns {
        at += b.run(black)?;
        change(row, at.min(columns));
        black = !black;
    }
    (at == columns).then_some(())
}

fn row_by_last(b: &mut Bits, columns: usize, last: &[usize], row: &mut Vec<usize>) -> Option<()> {
    // `a0`: from where on it is not known yet; before the row at first
    let (mut a0, mut black, mut i): (Option<usize>, bool, usize) = (None, false, 0);
    while a0.is_none_or(|a| a < columns) {
        if b.over() {
            return None;
        }
        while i > 0 && a0.is_none_or(|a| last[i - 1] > a) {
            i -= 1;
        }
        while i < last.len() && (a0.is_some_and(|a| last[i] <= a) || (i % 2 == 1) != black) {
            i += 1;
        }
        let place = |i: usize| last.get(i).copied().unwrap_or(columns);
        let code = b.peek(7);
        let (len, step) = match code {
            0b1000000.. => (1, 0),
            0b0110000.. => (3, 1),
            0b0100000.. => (3, -1),
            0b0010000.. => {
                b.at += 3;
                let from = a0.unwrap_or(0);
                let one = from + b.run(black)?;
                let two = one + b.run(!black)?;
                if two > columns {
                    return None;
                }
                change(row, one);
                change(row, two);
                a0 = Some(two);
                continue;
            }
            0b0001000.. => {
                b.at += 4;
                a0 = Some(place(i + 1));
                continue;
            }
            6..=7 => (6, 2),
            4..=5 => (6, -2),
            3 => (7, 3),
            2 => (7, -3),
            _ => return None,
        };
        b.at += len;
        let a1 = place(i).checked_add_signed(step).filter(|p| *p <= columns && a0.is_none_or(|a| *p >= a))?;
        change(row, a1);
        black = !black;
        a0 = Some(a1);
    }
    Some(())
}

fn paint(bits: &mut Vec<u8>, columns: usize, row: &[usize]) {
    let stride = columns.div_ceil(8);
    let from = bits.len();
    bits.resize(from + stride, 0);
    let line = &mut bits[from..];
    for run in row.chunks(2) {
        let (a, b) = (run[0].min(columns), run.get(1).copied().unwrap_or(columns).min(columns));
        if a >= b {
            continue;
        }
        let (first, last) = (0xffu8 >> (a % 8), !(0xffu16 >> ((b - 1) % 8 + 1)) as u8);
        if a / 8 == (b - 1) / 8 {
            line[a / 8] |= first & last;
        } else {
            line[a / 8] |= first;
            line[a / 8 + 1..(b - 1) / 8].fill(0xff);
            line[(b - 1) / 8] |= last;
        }
    }
}

/// Up to `rows` rows; those that are missing are white
pub fn decode(data: &[u8], how: Coding, rows: usize, cancel: &Cancel) -> Result<Fax> {
    let mut b = Bits { data, at: 0 };
    let (mut last, mut row): (Vec<usize>, Vec<usize>) = (vec![], vec![]);
    let mut out = Fax { bits: vec![], rows: 0, damaged: false, used: 0 };
    while out.rows < rows {
        if out.rows % 64 == 0 {
            cancel.check()?;
        }
        if how.aligned && !how.marked && how.k <= 0 {
            b.at = b.at.next_multiple_of(8);
        }
        // the end of the last row; more of them in a row are the end of the picture
        let mut ends = 0;
        let mut plain = how.k == 0;
        while b.line_end() {
            ends += 1;
            if how.k > 0 {
                plain = b.peek(1) == 1;
                b.at += 1;
            }
        }
        if ends >= 2 || (ends == 1 && how.k < 0) || b.over() {
            break;
        }
        if how.aligned && ends == 0 {
            b.at = b.at.next_multiple_of(8);
        }
        row.clear();
        let read = if plain { plain_row(&mut b, how.columns, &mut row) } else { row_by_last(&mut b, how.columns, &last, &mut row) };
        if read.is_none() {
            out.damaged = true;
            // on from the next row that is marked, with the row before in the place of this one
            if how.k < 0 {
                break;
            }
            while !b.over() && b.peek(12) != 1 {
                b.at += 1;
            }
            if b.over() {
                break;
            }
            row.clone_from(&last);
        }
        while row.last().is_some_and(|p| *p >= how.columns) {
            row.pop();
        }
        paint(&mut out.bits, how.columns, &row);
        out.rows += 1;
        std::mem::swap(&mut last, &mut row);
    }
    // T.6 ends with two ends of line
    if how.k < 0 && out.rows == rows {
        for _ in 0..2 {
            if b.peek(12) == 1 {
                b.at += 12;
            }
        }
    }
    out.used = b.at.div_ceil(8).min(data.len());
    out.damaged |= out.rows < rows;
    out.bits.resize(how.columns.div_ceil(8) * rows, 0);
    Ok(out)
}

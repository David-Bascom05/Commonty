//! The arithmetic decoder of JBIG2 (T.88, annex E) and JPEG 2000 (T.800, annex C): the same one.

// how likely the rarer bit is, the next state after the likely and after the rare one, and whether they change places
const STATES: [(u16, u8, u8, bool); 47] = [
    (0x5601, 1, 1, true), (0x3401, 2, 6, false), (0x1801, 3, 9, false), (0x0ac1, 4, 12, false), (0x0521, 5, 29, false), (0x0221, 38, 33, false),
    (0x5601, 7, 6, true), (0x5401, 8, 14, false), (0x4801, 9, 14, false), (0x3801, 10, 14, false), (0x3001, 11, 17, false), (0x2401, 12, 18, false),
    (0x1c01, 13, 20, false), (0x1601, 29, 21, false), (0x5601, 15, 14, true), (0x5401, 16, 14, false), (0x5101, 17, 15, false), (0x4801, 18, 16, false),
    (0x3801, 19, 17, false), (0x3401, 20, 18, false), (0x3001, 21, 19, false), (0x2801, 22, 19, false), (0x2401, 23, 20, false), (0x2201, 24, 21, false),
    (0x1c01, 25, 22, false), (0x1801, 26, 23, false), (0x1601, 27, 24, false), (0x1401, 28, 25, false), (0x1201, 29, 26, false), (0x1101, 30, 27, false),
    (0x0ac1, 31, 28, false), (0x09c1, 32, 29, false), (0x08a1, 33, 30, false), (0x0521, 34, 31, false), (0x0441, 35, 32, false), (0x02a1, 36, 33, false),
    (0x0221, 37, 34, false), (0x0141, 38, 35, false), (0x0111, 39, 36, false), (0x0085, 40, 37, false), (0x0049, 41, 38, false), (0x0025, 42, 39, false),
    (0x0015, 43, 40, false), (0x0009, 44, 41, false), (0x0005, 45, 42, false), (0x0001, 45, 43, false), (0x5601, 46, 46, false),
];

/// What one context has learnt: its state, and the likely bit in the lowest place
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cx(u8);

impl Cx {
    pub fn at(state: u8) -> Cx {
        Cx(state << 1)
    }
}

#[derive(Clone, Debug)]
pub struct Mq<'a> {
    data: &'a [u8],
    at: usize,
    c: u32,
    a: u32,
    left: u32,
}

impl<'a> Mq<'a> {
    pub fn new(data: &'a [u8]) -> Mq<'a> {
        let mut m = Mq { data, at: 0, c: 0, a: 0x8000, left: 0 };
        m.c = m.byte(0) << 16;
        m.more();
        m.c <<= 7;
        m.left -= 7;
        m
    }
    // ones after the end, as both standards have it
    fn byte(&self, i: usize) -> u32 {
        self.data.get(self.at + i).map_or(0xff, |b| u32::from(*b))
    }
    fn more(&mut self) {
        if self.byte(0) == 0xff {
            let next = self.byte(1);
            if next > 0x8f {
                self.c += 0xff00;
                self.left = 8;
            } else {
                self.at += 1;
                self.c += next << 9;
                self.left = 7;
            }
        } else {
            self.at += 1;
            self.c += self.byte(0) << 8;
            self.left = 8;
        }
    }
    #[inline]
    pub fn bit(&mut self, cx: &mut Cx) -> u8 {
        let (q, likely, rare, swap) = STATES[usize::from(cx.0 >> 1)];
        let (q, mps) = (u32::from(q), cx.0 & 1);
        self.a -= q;
        let low = self.c >> 16 < q;
        if !low {
            self.c -= q << 16;
            if self.a & 0x8000 != 0 {
                return mps;
            }
        }
        // the smaller part is the rare bit's, whichever half it lies in
        let is_likely = low == (self.a < q);
        if low {
            self.a = q;
        }
        let bit = if is_likely {
            cx.0 = likely << 1 | mps;
            mps
        } else {
            cx.0 = rare << 1 | (mps ^ u8::from(swap));
            1 - mps
        };
        while self.a & 0x8000 == 0 {
            if self.left == 0 {
                self.more();
            }
            self.a <<= 1;
            self.c <<= 1;
            self.left -= 1;
        }
        bit
    }
}

//! AVIF: the pictures in its boxes (heif.rs) decoded (av1.rs), put together
//! and turned from brightness and colour (YCbCr) into the file's own numbers.
use crate::av1::{self, Planes};
use crate::heif::{self, Heif, Said as Word};
use crate::open::{Photo, Samples};
use crate::profile::{Reading, Said, Space};
use crate::MOST_PIXELS;

const ALPHA: [&[u8]; 2] = [b"urn:mpeg:mpegB:cicp:systems:auxiliary:alpha", b"urn:mpeg:hevc:2015:auxid:1"];

pub(crate) fn decoded(file: &[u8]) -> Result<Photo, String> {
    let heif = heif::read(file).ok_or("a file whose boxes cannot be read")?;
    let main = picture(&heif, heif.primary)?;
    let (w, h) = (main.width, main.height);
    let clear = match ALPHA.iter().find_map(|a| heif.aux(heif.primary, a)) {
        Some(id) => Some(picture(&heif, id)?).filter(|a| (a.width, a.height) == (w, h)),
        None => None,
    };
    let weakened = heif.weakened(heif.primary);

    let said = heif.said(heif.primary);
    let codes = said.iter().find_map(|s| if let Word::Codes(p, t, m, full) = s { Some((*p, *t, *m, *full)) } else { None }).unwrap_or(main.codes);
    let icc = said.iter().find_map(|s| if let Word::Icc(i) = s { Some(*i) } else { None });
    let (known, reading) = match icc {
        Some(icc) => (true, Reading::of_icc(icc, main.grey)),
        None => (codes.0 != 2 || codes.1 != 2, Reading::of_codes(codes.0, codes.1)),
    };
    let word = match (known, &reading) { (false, _) => Said::Nothing, (_, None) => Said::Unreadable, _ => Said::Profile };
    let reading = reading.unwrap_or_else(|| Reading::of_space(Space::Srgb));

    let colours = Colours::new(codes.2, codes.3, main.bits, main.grey)?;
    let (left, top, width, height) = heif.part(heif.primary, w as u32, h as u32).unwrap_or((0, 0, w as u32, h as u32));
    let mut out = vec![0u16; width as usize * height as usize * 3];
    crate::by_rows(&mut out, width as usize * 3, |y, line| {
        let y = (top + y) as usize;
        for (x, o) in line.chunks_exact_mut(3).enumerate() {
            let x = left as usize + x;
            let p = y * w + x;
            let mut v = colours.of(f32::from(main.planes[0][p]), if main.grey { [0.0; 2] } else { [main.colour(1, x, y), main.colour(2, x, y)] });
            if let Some(a) = &clear {
                let a = a.level(a.planes[0][p]);
                // on white, as every see-through photo
                v = v.map(|v| if weakened { v } else { v * a } + 1.0 - a);
            }
            for i in 0..3 { o[i] = (v[i].clamp(0.0, 1.0) * 65535.0 + 0.5) as u16; }
        }
    });
    Ok(Photo::new((width, height), heif.turned(heif.primary), Samples::Sixteen(out), reading, word))
}

// one picture, or the tiles it is made of side by side
fn picture(heif: &Heif, id: u32) -> Result<Planes, String> {
    let fits = |w: u64, h: u64| if w == 0 || h == 0 { Err("an empty picture") } else if w.saturating_mul(h) > MOST_PIXELS { Err("a picture too large to show") } else { Ok(()) };
    if let Some((w, h)) = heif.size(id) { fits(w.into(), h.into())?; }
    let one = |id: u32, most: u64| av1::decoded(&heif.data(id).ok_or("a picture that is not in the file")?, most);
    match &heif.kind(id) {
        b"av01" => one(id, MOST_PIXELS),
        b"grid" => {
            let (across, down, w, h) = heif.data(id).and_then(|d| heif::grid(&d)).ok_or("tiles that cannot be read")?;
            fits(w.into(), h.into())?;
            let tiles = heif.made_of(id);
            if tiles.len() != across as usize * down as usize { return Err("tiles that are not all there".into()); }
            let (w, h) = (w as usize, h as usize);
            let mut whole: Option<Planes> = None;
            // every tile is as large as the first
            let (mut tw, mut th) = (0, 0);
            for (i, tile) in tiles.iter().enumerate() {
                let t = one(*tile, if i == 0 { MOST_PIXELS } else { (tw * th) as u64 })?;
                if i == 0 { (tw, th) = (t.width, t.height); }
                let (x, y) = (i % across as usize * t.width, i / across as usize * t.height);
                let all = match &mut whole {
                    Some(all) => all,
                    None => {
                        // the part past the picture is less than a tile
                        let covers = |tile: usize, n: usize, all: usize| (tile * (n - 1) + 1..=tile * n).contains(&all);
                        let covered = covers(tw, across as usize, w) && covers(th, down as usize, h);
                        // colours meet at whole pixels
                        let whole_colours = (!t.half.0 || t.width % 2 == 0 || across == 1) && (!t.half.1 || t.height % 2 == 0 || down == 1);
                        if !covered || !whole_colours { return Err("tiles that do not cover their picture".into()); }
                        let of = |i: usize| vec![0; if i == 0 { w * h } else if t.grey { 0 } else { t.narrow(w) * t.low(h) }];
                        whole.insert(Planes { width: w, height: h, planes: [of(0), of(1), of(2)], ..t.like() })
                    }
                };
                if !all.is_like(&t) || (t.width, t.height) != (tw, th) { return Err("tiles of more than one kind".into()); }
                all.put(&t, x, y);
            }
            whole.ok_or_else(|| "tiles that are not all there".into())
        }
        _ => Err("a picture that is not AV1".into()),
    }
}

impl Planes {
    fn narrow(&self, w: usize) -> usize { if self.half.0 { w.div_ceil(2) } else { w } }
    fn low(&self, h: usize) -> usize { if self.half.1 { h.div_ceil(2) } else { h } }
    fn like(&self) -> Planes { Planes { width: self.width, height: self.height, bits: self.bits, half: self.half, grey: self.grey, codes: self.codes, planes: Default::default() } }
    fn is_like(&self, t: &Planes) -> bool { (self.bits, self.half, self.grey) == (t.bits, t.half, t.grey) }

    fn put(&mut self, t: &Planes, x: usize, y: usize) {
        for i in 0..if self.grey { 1 } else { 3 } {
            let (w, h, tw, th, x, y) = if i == 0 { (self.width, self.height, t.width, t.height, x, y) }
                else { (self.narrow(self.width), self.low(self.height), t.narrow(t.width), t.low(t.height), self.narrow(x), self.low(y)) };
            let n = tw.min(w.saturating_sub(x));
            for row in 0..th.min(h.saturating_sub(y)) {
                self.planes[i][(y + row) * w + x..][..n].copy_from_slice(&t.planes[i][row * tw..][..n]);
            }
        }
    }

    // a colour's number at a pixel: between the four next to it where there
    // are fewer of them than pixels
    fn colour(&self, i: usize, x: usize, y: usize) -> f32 {
        let (w, h) = (self.narrow(self.width), self.low(self.height));
        let p = &self.planes[i];
        // where between which two, a quarter off the middle of its pixels
        let near = |v: usize, half: bool, most: usize| {
            if !half { return (v, v, 0.0); }
            let c = v / 2;
            if v % 2 == 0 { (c.saturating_sub(1), c, 0.75) } else { (c, (c + 1).min(most - 1), 0.25) }
        };
        let ((x0, x1, fx), (y0, y1, fy)) = (near(x, self.half.0, w), near(y, self.half.1, h));
        let at = |x: usize, y: usize| f32::from(p[y * w + x]);
        if fx == 0.0 && fy == 0.0 { return at(x0, y0); }
        let (a, b) = (at(x0, y0) * (1.0 - fx) + at(x1, y0) * fx, at(x0, y1) * (1.0 - fx) + at(x1, y1) * fx);
        a * (1.0 - fy) + b * fy
    }

    // see-through's number from 0 to 1
    fn level(&self, v: u16) -> f32 { brightness(f32::from(v), self.codes.3, self.bits).clamp(0.0, 1.0) }
}

// black and white at the ends, or at 16 and 235 of 255
fn brightness(v: f32, full: bool, bits: u32) -> f32 {
    let step = (1u32 << (bits - 8)) as f32;
    if full { v / ((1u32 << bits) - 1) as f32 } else { (v / step - 16.0) / 219.0 }
}

// H.273's matrices
enum Colours { Grey(bool, u32), Same(bool, u32), Weighed { red: f32, blue: f32, full: bool, bits: u32 }, Steps(bool, u32) }

impl Colours {
    fn new(matrix: u8, full: bool, bits: u32, grey: bool) -> Result<Colours, String> {
        if !(8..=16).contains(&bits) { return Err("a picture of bits that are not read".into()); }
        let of = |red: f32, blue: f32| Ok(Colours::Weighed { red, blue, full, bits });
        if grey { return Ok(Colours::Grey(full, bits)); }
        match matrix {
            0 => Ok(Colours::Same(full, bits)),
            1 => of(0.2126, 0.0722),
            4 => of(0.30, 0.11),
            // nothing said is Rec. 601, as AVIF's readers have it
            2 | 5 | 6 => of(0.299, 0.114),
            7 => of(0.212, 0.087),
            8 => Ok(Colours::Steps(full, bits)),
            9 => of(0.2627, 0.0593),
            _ => Err("a picture in colours that are not read".into()),
        }
    }

    #[inline]
    fn of(&self, y: f32, [b, r]: [f32; 2]) -> [f32; 3] {
        // a colour's distance from none, half a unit either way
        let off = |v: f32, full: bool, bits: u32| {
            let middle = (1u32 << (bits - 1)) as f32;
            (v - middle) / if full { ((1u32 << bits) - 1) as f32 } else { (224u32 << (bits - 8)) as f32 }
        };
        match *self {
            Colours::Grey(full, bits) => [brightness(y, full, bits); 3],
            Colours::Same(full, bits) => [brightness(r, full, bits), brightness(y, full, bits), brightness(b, full, bits)],
            Colours::Weighed { red, blue, full, bits } => {
                let (y, b, r) = (brightness(y, full, bits), off(b, full, bits), off(r, full, bits));
                let (red_out, blue_out) = (y + 2.0 * (1.0 - red) * r, y + 2.0 * (1.0 - blue) * b);
                [red_out, (y - red * red_out - blue * blue_out) / (1.0 - red - blue), blue_out]
            }
            Colours::Steps(full, bits) => {
                let (y, g, o) = (brightness(y, full, bits), off(b, full, bits), off(r, full, bits));
                [y - g + o, y + g, y - g - o]
            }
        }
    }
}

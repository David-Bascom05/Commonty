//! A picture of the person's own for a page. A JPEG goes in as it is, without
//! what its camera wrote beside it (where and when it was taken); a PNG's dots
//! are packed again.
use crate::marks::{key, name, numbers, reals};
use crate::Refused;
use commonty_pdf::image::{self, Picture};
use commonty_pdf::photo::{packed, raw, small};
use commonty_pdf::raster::Bitmap;
use commonty_pdf::{Cancel, Dict, Document, Limits, Object, Stream, StreamData};

/// The largest file taken
pub const MOST_FILE: usize = 50 << 20;
// how many dots the window is given of one, along its longer side
const SEEN: usize = 2000;
// and how many of its dots a point has at most
const MOST_SCALE: f64 = 6.0;

#[derive(Clone, Debug, PartialEq)]
pub struct Photo {
    // as the file has it, before it is turned
    width: usize,
    height: usize,
    // how it is held to be seen, 1 to 8 (Exif's Orientation)
    turn: u8,
    // gray or RGB
    colors: usize,
    jpeg: bool,
    data: Vec<u8>,
    alpha: Option<Vec<u8>>,
    seen: Vec<u8>,
}

impl Photo {
    /// `Refused::Cannot`: why not, for the person
    pub fn read(file: &[u8], cancel: &Cancel) -> Result<Photo, Refused> {
        let limits = Limits::default();
        if file.len() > MOST_FILE {
            return Err(Refused::Cannot("This picture is larger than 50 MB."));
        }
        let jpeg = file.starts_with(&[0xff, 0xd8]);
        if !jpeg && !file.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err(Refused::Cannot("Only JPEG and PNG pictures can be added."));
        }
        let cannot = Refused::Cannot("This picture is damaged or too large, so it cannot be added.");
        let (bare, turn) = if jpeg { bare(file).ok_or(cannot.clone())? } else { (vec![], 1) };
        let r = raw(if jpeg { &bare } else { file }, limits.picture_pixels).ok_or(cannot)?;
        cancel.check()?;
        let seen = png(turned(small(&r, SEEN, cancel)?, turn))?;
        let data = if jpeg { bare } else { packed(&r.data, r.width, r.height, r.colors)? };
        let alpha = r.alpha.map(|a| packed(&a, r.width, r.height, 1)).transpose()?;
        Ok(Photo { width: r.width, height: r.height, turn, colors: r.colors, jpeg, data, alpha, seen })
    }

    /// How wide and high it is as it is seen, in dots
    pub fn size(&self) -> (usize, usize) {
        if self.turn >= 5 { (self.height, self.width) } else { (self.width, self.height) }
    }

    /// It as a PNG for the window
    pub fn seen(&self) -> &[u8] {
        &self.seen
    }

    /// How many bytes it adds to a file
    pub fn weight(&self) -> usize {
        self.data.len() + self.alpha.as_ref().map_or(0, Vec::len)
    }

    // the picture as an object, and what shows through it as another, which the first is to name
    pub(crate) fn objects(&self) -> (Stream, Option<Stream>) {
        let of = |data: &[u8], colors: usize, jpeg: bool| {
            let mut dict = Dict::from([
                (key("Type"), name("XObject")),
                (key("Subtype"), name("Image")),
                (key("Width"), Object::Int(self.width as i64)),
                (key("Height"), Object::Int(self.height as i64)),
                (key("ColorSpace"), name(if colors == 1 { "DeviceGray" } else { "DeviceRGB" })),
                (key("BitsPerComponent"), Object::Int(8)),
                (key("Filter"), name(if jpeg { "DCTDecode" } else { "FlateDecode" })),
                (key("Length"), Object::Int(data.len() as i64)),
            ]);
            if !jpeg {
                let how = [("Predictor", 15), ("Colors", colors as i64), ("BitsPerComponent", 8), ("Columns", self.width as i64)];
                dict.insert(key("DecodeParms"), Object::Dict(how.map(|(k, v)| (key(k), Object::Int(v))).into()));
            }
            Stream { dict, data: StreamData::Owned(data.to_vec()) }
        };
        (of(&self.data, self.colors, self.jpeg), self.alpha.as_ref().map(|a| of(a, 1, false)))
    }

    // what paints it into a box this wide and high
    pub(crate) fn look(&self, wide: f64, high: f64) -> String {
        look(self.turn, wide, high)
    }
}

// the picture's square, turned as it is to be seen, laid out over the box
fn look(turn: u8, w: f64, h: f64) -> String {
    let [a, b, c, d, e, f] = match turn {
        2 => [-1.0, 0.0, 0.0, 1.0, 1.0, 0.0],
        3 => [-1.0, 0.0, 0.0, -1.0, 1.0, 1.0],
        4 => [1.0, 0.0, 0.0, -1.0, 0.0, 1.0],
        5 => [0.0, -1.0, -1.0, 0.0, 1.0, 1.0],
        6 => [0.0, -1.0, 1.0, 0.0, 0.0, 1.0],
        7 => [0.0, 1.0, 1.0, 0.0, 0.0, 0.0],
        8 => [0.0, 1.0, -1.0, 0.0, 1.0, 0.0],
        _ => [1.0, 0.0, 0.0, 1.0, 0.0, 0.0f64],
    };
    // without the sign of a zero, which another turn's number may leave
    let m = [a * w, b * h, c * w, d * h, e * w, f * h].map(|v| format!("{:.2}", v + 0.0)).join(" ");
    format!("q {m} cm /Im Do Q\n")
}

// the same of the dots themselves
fn turned(p: Picture, turn: u8) -> Picture {
    let (w, h) = (p.width, p.height);
    if !(2..=8).contains(&turn) {
        return p;
    }
    let (width, height) = if turn >= 5 { (h, w) } else { (w, h) };
    let mut rgba = vec![0; p.rgba.len()];
    for (i, dot) in p.rgba.chunks_exact(4).enumerate() {
        let (x, y) = (i % w, i / w);
        let (x, y) = match turn {
            2 => (w - 1 - x, y),
            3 => (w - 1 - x, h - 1 - y),
            4 => (x, h - 1 - y),
            5 => (y, x),
            6 => (h - 1 - y, x),
            7 => (h - 1 - y, w - 1 - x),
            _ => (y, w - 1 - x),
        };
        rgba[(y * width + x) * 4..][..4].copy_from_slice(dot);
    }
    Picture { width, height, rgba, ..p }
}

fn png(p: Picture) -> Result<Vec<u8>, Refused> {
    let mut b = Bitmap::new(p.width, p.height, u64::MAX)?;
    b.data = p.rgba;
    Ok(b.to_png()?)
}

// the picture a look of ours paints, and how it is turned. None: it is not one of ours
fn painted(doc: &Document, ap: &Dict, cancel: &Cancel) -> Option<(Object, u8)> {
    let form = doc.dict_get(ap, "N")?;
    let Object::Stream(s) = &*form else { return None };
    let [0.0, 0.0, w, h] = numbers(doc, &s.dict, "BBox")[..] else { return None };
    let said = doc.stream_data(&form, cancel).ok()?;
    let turn = (1..=8).find(|t| look(*t, w, h).as_bytes() == said)?;
    let all = doc.dict_get(&s.dict, "Resources")?;
    let all = doc.dict_get(all.as_dict()?, "XObject")?;
    let im = doc.dict_get(all.as_dict()?, "Im")?;
    let Object::Stream(i) = &*im else { return None };
    doc.dict_get(&i.dict, "Subtype").filter(|s| s.as_name().is_some_and(|s| s == "Image"))?;
    Some(((*im).clone(), turn))
}

/// Whether an annotation looks as one of ours does
pub(crate) fn is_ours(doc: &Document, d: &Dict) -> bool {
    doc.dict_get(d, "AP").and_then(|ap| painted(doc, ap.as_dict()?, &Cancel::new())).is_some()
}

/// The picture of a mark (`Shape::Picture`) that is annotation `at` of its page, as a PNG for the window
pub fn pictured(doc: &Document, page: &commonty_pdf::Page, at: usize, cancel: &Cancel) -> Result<Vec<u8>, Refused> {
    let none = Refused::OtherFile;
    let there = crate::marks::annotations(doc, page);
    let one = there.get(at).ok_or(none.clone())?;
    let d = doc.resolve(one);
    // one that keeps its look: the page cut to its box, with nothing else on it
    if let Some(d) = d.as_dict().filter(|d| crate::marks::is_kept(doc, page, d)) {
        let [a, b, c, e] = numbers(doc, d, "Rect")[..] else { return Err(none) };
        let mut cut = page.clone();
        cut.crop_box = [a.min(c), b.min(e), a.max(c), b.max(e)];
        cut.dict.remove(&key("Contents"));
        cut.dict.insert(key("Annots"), Object::Array(vec![one.clone()]));
        let (w, h) = cut.size();
        return Ok(doc.render_clear(&cut, (SEEN as f64 / w.max(h)).min(MOST_SCALE), cancel)?.to_png()?);
    }
    let ap = d.as_dict().and_then(|d| doc.dict_get(d, "AP")).ok_or(none.clone())?;
    let (im, turn) = ap.as_dict().and_then(|ap| painted(doc, ap, cancel)).ok_or(none.clone())?;
    let Object::Stream(s) = &im else { return Err(none) };
    let side = |k: &str| doc.dict_get(&s.dict, k).and_then(|v| v.as_i64()).unwrap_or(0) as f64;
    let (w, h) = (side("Width"), side("Height"));
    let by = (SEEN as f64 / w.max(h).max(1.0)).min(1.0);
    let p = image::load(doc, &im, cancel, 0, Some((w * by, h * by)))?.ok_or(none)?;
    png(turned(p, turn))
}

// a box's numbers as they are read back
pub(crate) fn sized(wide: f64, high: f64) -> (Object, f64, f64) {
    let [w, h] = [wide, high].map(|v| (v * 100.0).round() / 100.0);
    (reals(&[0.0, 0.0, w, h]), w, h)
}

// a JPEG without its camera's notes, and how it is to be turned. Kept: what is needed to draw it. What follows its
// end, as a film a phone keeps there, goes too. None: it is broken, or in the colours of ink, which are not shown right yet
fn bare(file: &[u8]) -> Option<(Vec<u8>, u8)> {
    let (mut out, mut at, mut turn, mut size) = (vec![0xff, 0xd8], 2, 1, false);
    loop {
        // filled up with ff before a marker
        while file.get(at)? == &0xff && file.get(at + 1)? == &0xff {
            at += 1;
        }
        let (0xff, kind) = (*file.get(at)?, *file.get(at + 1)?) else { return None };
        if kind == 0xd9 {
            out.extend([0xff, 0xd9]);
            return size.then_some((out, turn));
        }
        let long = usize::from(u16::from_be_bytes([*file.get(at + 2)?, *file.get(at + 3)?]));
        let part = file.get(at..at + 2 + long).filter(|_| long >= 2)?;
        at += part.len();
        match kind {
            // what Adobe's says is how the colours are kept
            0xee => out.extend_from_slice(part),
            0xe1 => turn = part[4..].strip_prefix(b"Exif\0\0").and_then(oriented).unwrap_or(turn),
            0xe0..=0xef | 0xfe => {}
            _ => {
                if matches!(kind, 0xc0..=0xcf) && !matches!(kind, 0xc4 | 0xc8 | 0xcc) {
                    size = true;
                    if !matches!(part.get(9)?, 1 | 3) {
                        return None;
                    }
                }
                out.extend_from_slice(part);
            }
        }
        if kind == 0xda {
            // its dots: up to the next marker that is not among them
            let from = at;
            while !(file.get(at)? == &0xff && !matches!(file.get(at + 1)?, 0x00 | 0xd0..=0xd7 | 0xff)) {
                at += 1;
            }
            out.extend_from_slice(&file[from..at]);
        }
    }
}

// Exif's Orientation: a TIFF header, and tag 0x112 of its first directory
fn oriented(tiff: &[u8]) -> Option<u8> {
    let little = tiff.starts_with(b"II");
    let two = |at: usize| Some(u16::from_be_bytes([*tiff.get(at + usize::from(little))?, *tiff.get(at + usize::from(!little))?]));
    let four = |at: usize| Some(if little { usize::from(two(at + 2)?) << 16 | usize::from(two(at)?) } else { usize::from(two(at)?) << 16 | usize::from(two(at + 2)?) });
    let first = four(4).filter(|f| *f < tiff.len())?;
    let count = usize::from(two(first)?);
    (0..count).map(|i| first + 2 + 12 * i).find(|e| two(*e) == Some(0x112)).and_then(|e| two(e + 8)).and_then(|t| u8::try_from(t).ok()).filter(|t| (1..=8).contains(t))
}

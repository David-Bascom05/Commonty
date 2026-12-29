//! A new file's objects, taken over from another file one by one: only what is
//! asked for by a page that draws, and of that nothing which is not drawn.
use crate::append::Clean;
use crate::cut::covered;
use crate::marks::{key, name, Bounds};
use crate::rewrite::{deflated, Plan};
use crate::write;
use crate::Refused;
use commonty_pdf::{image, Cancel, Dict, Document, Mat, Name, ObjId, Object, Stream, StreamData};
use std::collections::HashMap;

// what a resource can hold that no page shows, or that leads away from it
const UNSEEN: [&str; 17] = [
    "Metadata", "PieceInfo", "StructParent", "StructParents", "LastModified", "Alternates", "OPI", "Thumb", "AF", "OC", "Measure", "PtData", "ID", "Parent", "P", "Pg", "Properties",
];
// parts of the document, not of a page's looks
const PARTS: [&str; 7] = ["Page", "Pages", "Catalog", "Annot", "StructElem", "StructTreeRoot", "Outlines"];
const PICTURE: &str = "a picture is of a kind that cannot be changed yet";
const TORN: &str = "a picture on it could not be read whole";
// how good a photo is once it is written again
const QUALITY: u8 = 92;

pub fn int(n: usize) -> Object {
    Object::Int(n as i64)
}

pub struct Anew<'a> {
    pub doc: &'a Document,
    pub cancel: &'a Cancel,
    clean: Clean<'a>,
    objects: Vec<Object>,
    // the old object's number to the new one's, and those still to be taken over
    taken: HashMap<u32, u32>,
    todo: Vec<(u32, u32)>,
    /// why something that was taken over cannot be
    pub refused: Option<&'static str>,
}

impl<'a> Anew<'a> {
    pub fn new(doc: &'a Document, cancel: &'a Cancel) -> Anew<'a> {
        Anew { doc, cancel, clean: Clean::new(doc, cancel), objects: vec![], taken: HashMap::new(), todo: vec![], refused: None }
    }

    pub fn add(&mut self, o: Object) -> Object {
        self.objects.push(o);
        Object::Ref(ObjId::new(self.objects.len() as u32, 0))
    }

    /// A stream of these bytes, made small
    pub fn add_stream(&mut self, mut dict: Dict, data: &[u8]) -> Result<Object, Refused> {
        let data = deflated(data)?;
        dict.insert(key("Filter"), name("FlateDecode"));
        dict.insert(key("Length"), int(data.len()));
        Ok(self.add(Object::Stream(Stream { dict, data: StreamData::Owned(data) })))
    }

    /// Whether the object, if it is one, was read without guessing
    pub fn sure(&mut self, o: &Object) -> Result<(), Refused> {
        match o {
            Object::Ref(r) if self.doc.locate(r.num).is_some() && !self.clean.is(r.num) => Err(Refused::Damaged("an object was not read whole")),
            _ => Ok(()),
        }
    }

    /// `o` as the new file has it, with what it leads to
    pub fn copy(&mut self, o: &Object) -> Object {
        match o {
            Object::Ref(r) => {
                if let Some(new) = self.taken.get(&r.num) {
                    return Object::Ref(ObjId::new(*new, 0));
                }
                let got = self.doc.resolve(o);
                let part = got.as_dict().and_then(|d| self.doc.dict_get(d, "Type")).is_some_and(|t| t.as_name().is_some_and(|n| PARTS.iter().any(|p| *n == **p)));
                if *got == Object::Null || part {
                    return Object::Null;
                }
                let new = self.add(Object::Null);
                if let Some(id) = new.as_ref() {
                    self.taken.insert(r.num, id.num);
                    self.todo.push((r.num, id.num));
                }
                new
            }
            Object::Array(a) => Object::Array(a.iter().map(|x| self.copy(x)).collect()),
            Object::Dict(d) => Object::Dict(self.copy_dict(d)),
            Object::Stream(s) => {
                if let Some(o) = self.bare_picture(o, s) {
                    return o;
                }
                let mut dict = self.copy_dict(&s.dict);
                dict.insert(key("Length"), int(self.doc.stream_opened(o).map_or(0, |b| b.len())));
                Object::Stream(Stream { dict, data: s.data.clone() })
            }
            o => o.clone(),
        }
    }

    fn copy_dict(&mut self, d: &Dict) -> Dict {
        let mut out = Dict::new();
        for (k, v) in d {
            // TeX puts file names under names of its own
            if UNSEEN.iter().any(|u| *k == **u) || k.0.starts_with(b"PTEX") {
                continue;
            }
            let v = self.copy(v);
            if v != Object::Null {
                out.insert(k.clone(), v);
            }
        }
        out
    }

    // a photo without what its own file says beside the picture: where and when it was
    // taken, a small picture of what it was before. A scan is written plainly: one page's can lean on
    // letter shapes that belong to another page as well. None: it is neither
    fn bare_picture(&mut self, o: &Object, s: &Stream) -> Option<Object> {
        let is = |k: &str| self.doc.dict_get(&s.dict, "Subtype").is_some_and(|t| t.as_name().is_some_and(|n| *n == *k));
        if !is("Image") {
            return None;
        }
        let read = self.doc.stream_decoded(o, self.cancel).ok()?;
        let (kind, how) = read.image?;
        if [&b"CCITTFaxDecode"[..], b"CCF", b"JBIG2Decode"].contains(&&kind.0[..]) {
            let made = self.plain_scan(o, &s.dict);
            if made.is_none() {
                self.refused = Some(TORN);
            }
            return made;
        }
        let (kind, data) = match kind.as_str()? {
            "DCTDecode" | "DCT" => ("DCTDecode", bare_jpeg(&read.data)),
            "JPXDecode" => ("JPXDecode", bare_jpx(&read.data)),
            _ => return None,
        };
        // what cannot be told apart is not handed on with who knows what in it
        let Some(data) = data else {
            self.refused = Some(TORN);
            return None;
        };
        let mut rest = s.dict.clone();
        ["Filter", "F", "DecodeParms", "DP", "Length"].iter().for_each(|k| { rest.remove(&key(k)); });
        let mut dict = self.copy_dict(&rest);
        dict.extend([(key("Filter"), name(kind)), (key("Length"), int(data.len()))]);
        if !how.is_empty() {
            dict.insert(key("DecodeParms"), Object::Dict(how));
        }
        Some(Object::Stream(Stream { dict, data: StreamData::Owned(data) }))
    }

    // a black and white scan as samples
    fn plain_scan(&mut self, o: &Object, d: &Dict) -> Option<Object> {
        let (w, h) = self.sides(d)?;
        let read = image::samples(self.doc, o, w, h, self.cancel).ok().filter(|r| !r.damaged)?;
        let mut rest = d.clone();
        ["Filter", "F", "DecodeParms", "DP", "Length"].iter().for_each(|k| { rest.remove(&key(k)); });
        let mut dict = self.copy_dict(&rest);
        let data = deflated(&read.data).ok()?;
        dict.extend([(key("BitsPerComponent"), int(1)), (key("Filter"), name("FlateDecode")), (key("Length"), int(data.len()))]);
        Some(Object::Stream(Stream { dict, data: StreamData::Owned(data) }))
    }

    // how many samples across and down, if that is not too many
    fn sides(&self, d: &Dict) -> Option<(usize, usize)> {
        let side = |k, short| self.get(d, k, short).and_then(|n| usize::try_from(n.as_i64()?).ok()).filter(|n| (1..=1 << 20).contains(n));
        side("Width", "W").zip(side("Height", "H")).filter(|(w, h)| (*w as u64) * (*h as u64) <= self.doc.limits().picture_pixels)
    }

    /// The next object that was asked for and is not here yet: its number in the old file, and in the new
    pub fn next(&mut self) -> Option<(u32, u32)> {
        self.todo.pop()
    }

    /// An object of the new file, to stand in another's place
    pub fn taken_out(&self, o: &Object) -> Object {
        o.as_ref().and_then(|r| self.objects.get(r.num as usize - 1)).cloned().unwrap_or(Object::Null)
    }

    pub fn put(&mut self, new: u32, o: Object) {
        if let Some(at) = self.objects.get_mut(new as usize - 1) {
            *at = o;
        }
    }

    /// What `root` leads to, numbered from 1, as a file is to have it
    pub fn plan(self, root: &Object, pages: &[Object]) -> Plan {
        fn moved(o: &Object, to: &mut HashMap<u32, u32>, order: &mut Vec<u32>) -> Object {
            match o {
                Object::Ref(r) => Object::Ref(ObjId::new(*to.entry(r.num).or_insert_with(|| { order.push(r.num); order.len() as u32 }), 0)),
                Object::Array(a) => Object::Array(a.iter().map(|x| moved(x, to, order)).collect()),
                Object::Dict(d) => Object::Dict(d.iter().map(|(k, v)| (k.clone(), moved(v, to, order))).collect()),
                Object::Stream(s) => Object::Stream(Stream { dict: s.dict.iter().map(|(k, v)| (k.clone(), moved(v, to, order))).collect(), data: s.data.clone() }),
                o => o.clone(),
            }
        }
        let (mut to, mut order, mut objects) = (HashMap::new(), vec![], vec![]);
        let trailer = Dict::from([(key("Root"), moved(root, &mut to, &mut order))]);
        while let Some(num) = order.get(objects.len()).copied() {
            let o = self.objects.get(num as usize - 1).cloned().unwrap_or(Object::Null);
            objects.push((num, moved(&o, &mut to, &mut order)));
        }
        let pages = pages.iter().filter_map(|p| to.get(&p.as_ref()?.num).copied()).collect();
        Plan { objects, trailer, pages, tight: false }
    }

    pub fn get(&self, d: &Dict, long: &str, short: &str) -> Option<Object> {
        d.get(&key(long)).or_else(|| d.get(&key(short))).map(|o| (*self.doc.resolve(o)).clone())
    }

    /// The picture, which `m` puts on the page, without what the boxes cover: its
    /// samples there are gone, in its mask as well. `space`: its colour space as the new file has it
    pub fn blacken(&mut self, picture: &Object, space: Option<Object>, m: Mat, boxes: &[Bounds], mask: bool) -> Result<Object, Refused> {
        let cannot = Refused::Cannot(PICTURE);
        let Object::Stream(s) = picture else { return Err(cannot) };
        let d = &s.dict;
        let Some((w, h)) = self.sides(d) else { return Err(cannot) };
        let stencil = self.get(d, "ImageMask", "IM") == Some(Object::Bool(true));
        let own = self.get(d, "ColorSpace", "CS");
        let parts = if stencil { 1 } else { own.as_ref().and_then(|c| self.parts(c, 0)).unwrap_or(0) };
        let mut new = Dict::from([(key("Type"), name("XObject")), (key("Subtype"), name("Image")), (key("Width"), int(w)), (key("Height"), int(h))]);
        for (long, short) in [("ImageMask", "IM"), ("Decode", "D"), ("Interpolate", "I"), ("Intent", "Intent"), ("BitsPerComponent", "BPC"), ("Matte", "Matte")] {
            if let Some(v) = self.get(d, long, short) {
                new.insert(key(long), self.copy(&v));
            }
        }
        new.extend(space.map(|s| (key("ColorSpace"), s)));
        if !mask {
            for k in ["SMask", "Mask"] {
                let Some(v) = d.get(&key(k)) else { continue };
                self.sure(v)?;
                let v = match &*self.doc.resolve(v) {
                    m2 @ Object::Stream(ms) => {
                        let space = ms.dict.get(&key("ColorSpace")).map(|c| self.copy(c));
                        self.blacken(m2, space, m, boxes, true)?
                    }
                    o => self.copy(o),
                };
                new.insert(key(k), v);
            }
        }
        let read = image::samples(self.doc, picture, w, h, self.cancel).map_err(|e| if e == commonty_pdf::Error::Cancelled { e.into() } else { Refused::Cannot(TORN) })?;
        if read.damaged {
            return Err(Refused::Cannot(TORN));
        }
        if let Some(kind) = &read.photo {
            let Ok(Some(mut p)) = image::load(self.doc, picture, self.cancel, 1, None) else { return Err(cannot) };
            if p.damaged {
                return Err(Refused::Cannot(TORN));
            }
            let fine = *kind == *"JPXDecode";
            let see_through = fine && p.rgba.chunks_exact(4).any(|c| c[3] != 255);
            for b in boxes {
                for (y, x0, x1) in covered(m, p.width, p.height, b) {
                    p.rgba[(y * p.width + x0) * 4..(y * p.width + x1) * 4].fill(0);
                }
            }
            // JPEG 2000 brings its colours itself, and what shows through as well
            let gray = if fine { p.rgba.chunks_exact(4).all(|c| c[0] == c[1] && c[1] == c[2]) } else { parts == 1 };
            if see_through {
                let through: Vec<u8> = p.rgba.chunks_exact(4).map(|c| c[3]).collect();
                let mask = Dict::from([(key("Type"), name("XObject")), (key("Subtype"), name("Image")), (key("Width"), int(p.width)), (key("Height"), int(p.height)), (key("ColorSpace"), name("DeviceGray")), (key("BitsPerComponent"), int(8))]);
                let mask = self.add_stream(mask, &through)?;
                new.insert(key("SMask"), mask);
            }
            if fine && gray {
                new.insert(key("ColorSpace"), name("DeviceGray"));
                new.remove(&key("Decode"));
            } else if fine || parts == 4 || parts == 0 {
                new.insert(key("ColorSpace"), name("DeviceRGB"));
                new.remove(&key("Decode"));
            }
            let data: Vec<u8> = p.rgba.chunks_exact(4).flat_map(|c| c[..if gray { 1 } else { 3 }].to_vec()).collect();
            let mut out = vec![];
            let kind = if gray { ::image::ExtendedColorType::L8 } else { ::image::ExtendedColorType::Rgb8 };
            ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, QUALITY).encode(&data, p.width as u32, p.height as u32, kind).map_err(|_| cannot)?;
            new.extend([(key("Width"), int(p.width)), (key("Height"), int(p.height)), (key("BitsPerComponent"), Object::Int(8)), (key("Filter"), name("DCTDecode")), (key("Length"), int(out.len()))]);
            return Ok(self.add(Object::Stream(Stream { dict: new, data: StreamData::Owned(out) })));
        }
        let bits = if stencil { 1 } else { read.bits.unwrap_or_else(|| self.get(d, "BitsPerComponent", "BPC").and_then(|b| b.as_i64()).unwrap_or(8) as usize) };
        new.insert(key("BitsPerComponent"), int(bits));
        if parts == 0 || ![1, 2, 4, 8, 16].contains(&bits) {
            return Err(cannot);
        }
        let row = (w * parts * bits).div_ceil(8);
        let mut data = read.data;
        data.resize(row * h, 0);
        for b in boxes {
            for (y, x0, x1) in covered(m, w, h, b) {
                self.cancel.check()?;
                for bit in (x0 * parts * bits..x1 * parts * bits).step_by(bits.min(8)) {
                    let mask = (((1u16 << bits.min(8)) - 1) << (8 - bits.min(8) - bit % 8)) as u8;
                    data[y * row + bit / 8] &= !mask;
                }
            }
        }
        self.add_stream(new, &data)
    }

    // of how many numbers a colour is made
    fn parts(&self, o: &Object, depth: usize) -> Option<usize> {
        let o = self.doc.resolve(o);
        let a = match &*o {
            Object::Name(n) => return match n.as_str()? {
                "DeviceGray" | "G" | "CalGray" => Some(1),
                "DeviceRGB" | "RGB" | "CalRGB" => Some(3),
                "DeviceCMYK" | "CMYK" => Some(4),
                _ => None,
            },
            Object::Array(a) if depth < 4 => a,
            _ => return None,
        };
        let first = self.doc.resolve(a.first()?);
        match first.as_name()?.as_str()? {
            "ICCBased" => {
                let s = self.doc.resolve(a.get(1)?);
                usize::try_from(self.doc.dict_get(s.as_dict()?, "N")?.as_i64()?).ok().filter(|n| [1, 3, 4].contains(n))
            }
            "CalGray" | "Separation" | "Indexed" | "I" => Some(1),
            "CalRGB" | "Lab" => Some(3),
            "DeviceN" => Some(self.doc.resolve(a.get(1)?).as_array()?.len()).filter(|n| (1..=32).contains(n)),
            _ if a.len() == 1 => self.parts(&a[0], depth + 1),
            _ => None,
        }
    }
}

// a JPEG (T.81, annex B) of the segments a picture is drawn from: no comments, and of the
// programs' own only JFIF, the colour profile and Adobe's word on the colours. Nothing after its end
fn bare_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.strip_prefix(&[0xff, 0xd8]).map(|_| vec![0xff, 0xd8])?;
    let mut i = 2;
    loop {
        while *b.get(i)? == 0xff && *b.get(i + 1)? == 0xff {
            i += 1;
        }
        let (0xff, kind) = (*b.get(i)?, *b.get(i + 1)?) else { return None };
        if kind == 0xd9 {
            out.extend_from_slice(&[0xff, 0xd9]);
            return Some(out);
        }
        let long = usize::from(u16::from_be_bytes([*b.get(i + 2)?, *b.get(i + 3)?]));
        let seg = b.get(i..i + 2 + long).filter(|_| long >= 2)?;
        let keep = match kind {
            0xe0 => seg[4..].starts_with(b"JFIF\0"),
            0xe2 => seg[4..].starts_with(b"ICC_PROFILE\0"),
            0xee => seg[4..].starts_with(b"Adobe"),
            0xe1..=0xef | 0xfe => false,
            _ => true,
        };
        if kind == 0xe0 && keep {
            // JFIF without the small picture it can hold
            out.extend_from_slice(&[0xff, 0xe0, 0, 16]);
            out.extend_from_slice(seg.get(4..16)?);
            out.extend_from_slice(&[0, 0]);
        } else if keep {
            out.extend_from_slice(seg);
        }
        i += seg.len();
        if kind == 0xda {
            // the picture's own bytes, up to the next marker that is none of theirs
            let from = i;
            while !(b.get(i).is_none_or(|x| *x == 0xff) && b.get(i + 1).is_none_or(|x| *x != 0 && *x != 0xff && !(0xd0..=0xd7).contains(x))) {
                i += 1;
            }
            out.extend_from_slice(&b[from..i.min(b.len())]);
            // cut short: it is closed
            if i + 1 >= b.len() {
                out.extend_from_slice(&[0xff, 0xd9]);
                return Some(out);
            }
        }
    }
}

// a JPEG 2000 picture without the remarks in its head (T.800, A.9.2), nor what stands after its end
fn bare_codestream(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b.strip_prefix(&[0xff, 0x4f]).map(|_| vec![0xff, 0x4f])?;
    let mut i = 2;
    let long = |i: usize, n: usize| Some(b.get(i..i + n)?.iter().fold(0usize, |v, x| v << 8 | usize::from(*x)));
    while *b.get(i + 1)? != 0x90 {
        let seg = b.get(i..i + 2 + long(i + 2, 2)?)?;
        if seg[1] != 0x64 {
            out.extend_from_slice(seg);
        }
        i += seg.len();
    }
    let from = i;
    while b.get(i..i + 2) == Some(&[0xff, 0x90]) {
        i = match long(i + 6, 4)? { 0 => b.len(), n if n < 12 => return None, n => i.checked_add(n)?.min(b.len()) };
    }
    out.extend_from_slice(&b[from..i]);
    if !out.ends_with(&[0xff, 0xd9]) {
        out.extend_from_slice(&[0xff, 0xd9]);
    }
    Some(out)
}

// a JPEG 2000 file without its boxes of words (T.800, annex I)
fn bare_jpx(b: &[u8]) -> Option<Vec<u8>> {
    if b.starts_with(&[0xff, 0x4f]) {
        return bare_codestream(b);
    }
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        let long = u32::from_be_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize;
        let kind = b.get(i + 4..i + 8)?;
        let long = match long {
            0 => b.len() - i,
            1 => usize::try_from(u64::from_be_bytes(b.get(i + 8..i + 16)?.try_into().ok()?)).ok()?,
            n => n,
        };
        let part = b.get(i..i.checked_add(long)?).filter(|_| long >= 8)?;
        if kind == b"jp2c" {
            let own = bare_codestream(part.get(if b[i..i + 4] == [0, 0, 0, 1] { 16 } else { 8 }..)?)?;
            out.extend_from_slice(&u32::try_from(own.len() + 8).ok()?.to_be_bytes());
            out.extend_from_slice(b"jp2c");
            out.extend_from_slice(&own);
        } else if [&b"jP  "[..], b"ftyp", b"jp2h"].contains(&kind) {
            out.extend_from_slice(part);
        }
        i += long;
    }
    Some(out)
}

/// The names one content stream draws with, and what they stand for
#[derive(Default)]
pub struct Used(Dict);

impl Used {
    /// `o` under the name it had, or another where that is taken
    pub fn put(&mut self, kind: &str, had: &Name, o: Object) -> Name {
        let list = self.0.entry(key(kind)).or_insert_with(|| Object::Dict(Dict::new()));
        let Object::Dict(list) = list else { return had.clone() };
        let mut n = had.clone();
        let mut i = 0;
        while list.get(&n).is_some_and(|x| *x != o) {
            i += 1;
            n = Name([&had.0[..], format!("_{i}").as_bytes()].concat());
        }
        list.insert(n.clone(), o);
        n
    }
    pub fn dict(self) -> Dict {
        self.0
    }
}

/// An operation as a content stream has it
pub fn op(operands: &[Object], operator: &[u8]) -> Vec<u8> {
    let mut out = vec![];
    for o in operands {
        write::object(&mut out, o);
        out.push(b' ');
    }
    out.extend_from_slice(operator);
    out.push(b'\n');
    out
}

pub fn real(v: f64) -> Object {
    // enough places for a page's own space however it is scaled
    let r = (v * 1e7).round() / 1e7;
    if r.fract() == 0.0 && r.abs() < 1e15 { Object::Int(r as i64) } else { Object::Real(r) }
}
pub fn six(m: Mat) -> Vec<Object> {
    m.0.iter().map(|v| real(*v)).collect()
}

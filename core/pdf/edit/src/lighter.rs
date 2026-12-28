//! A copy that takes less room: photos with no more dots than their size on the page needs, written as JPEG, and
//! what was not packed, packed. Text, lines and scans in black and white stay as they are, and so does any picture
//! that is not surely a plain photo or would not get much smaller.
use crate::append::may_append;
use crate::lock::{same, whole};
use crate::marks::{key, name};
use crate::rewrite::{deflated, file};
use crate::Refused;
use commonty_pdf::image::{jpeg_of, load, Picture};
use commonty_pdf::photo::packed;
use commonty_pdf::{Cancel, Dict, Document, Error, ObjId, Object, Stream, StreamData};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

/// How far photos are brought down
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Detail {
    /// good on a screen and on paper: 150 dots to the inch
    Good,
    /// for a screen alone: 96
    Low,
}

// a copy that saves less, in bytes, is not worth a second file
const LEAST: usize = 10_000;

impl Detail {
    fn dots(self) -> f64 {
        match self { Detail::Good => 150.0, Detail::Low => 96.0 }
    }
    // how much of a photo JPEG keeps; more where it was kept whole before, which drawn things often are
    fn kept(self, whole: bool) -> u8 {
        match (self, whole) { (Detail::Good, false) => 78, (Detail::Good, true) => 88, (Detail::Low, false) => 60, (Detail::Low, true) => 75 }
    }
}

/// `doc` written anew and smaller, read back; `Refused::Unchanged` where it would hardly be
pub fn lighter(doc: &Document, to: Detail, cancel: &Cancel) -> Result<Document, Refused> {
    may_append(doc)?;
    let mut plan = whole(doc, cancel)?;
    let sizes = drawn(doc, cancel)?;
    let next = AtomicUsize::new(0);
    let made: Mutex<Vec<(usize, Stream)>> = Mutex::new(vec![]);
    // a few at a time: each photo is open whole while it is worked on
    let many = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
    std::thread::scope(|s| {
        for _ in 0..many {
            s.spawn(|| while let Some((was, o)) = plan.objects.get(next.fetch_add(1, Ordering::SeqCst)) {
                if cancel.stopped() {
                    return;
                }
                let Ok(held) = doc.get(ObjId::new(*was, 0)) else { continue };
                let (Object::Stream(new), Object::Stream(old)) = (o, &*held) else { continue };
                let size = match &old.data { StreamData::InFile(span) => sizes.get(&span.start), StreamData::Owned(_) => None };
                let Some(small) = photo(doc, &held, new, size, to, cancel).or_else(|| tight(doc, &held, new, cancel)) else { continue };
                let at = plan.objects.iter().position(|(n, _)| n == was);
                made.lock().unwrap_or_else(|e| e.into_inner()).extend(at.map(|at| (at, small)));
            });
        }
    });
    cancel.check()?;
    for (at, mut s) in made.into_inner().unwrap_or_else(|e| e.into_inner()) {
        if let StreamData::Owned(d) = &s.data {
            s.dict.insert(key("Length"), Object::Int(d.len() as i64));
        }
        plan.objects[at].1 = Object::Stream(s);
    }
    plan.tight = true;
    let bytes = file(doc, &plan, None, cancel)?;
    let was = doc.data().len();
    if bytes.len() + LEAST.max(was / 20) > was {
        return Err(Refused::Unchanged);
    }
    same(&plan, doc, Document::open(bytes, doc.limits().clone(), cancel)?, cancel)
}

// how large each picture is drawn at most, in points, by where its bytes are in the file. A picture no page is
// known to draw has none; where a page could not be read through, none has
fn drawn(doc: &Document, cancel: &Cancel) -> Result<HashMap<usize, (f64, f64)>, Refused> {
    let mut all: HashMap<usize, (f64, f64)> = HashMap::new();
    for page in doc.pages(cancel)? {
        cancel.check()?;
        let sizes = match doc.picture_sizes(&page, cancel) {
            Ok(s) => s,
            Err(Error::Cancelled) if cancel.stopped() => return Err(Error::Cancelled.into()),
            Err(_) => return Ok(HashMap::new()),
        };
        for (at, (w, h)) in sizes {
            let most = all.entry(at).or_default();
            *most = (most.0.max(w), most.1.max(h));
        }
    }
    Ok(all)
}

// `held` as a smaller photo; `new` is the same with the new file's numbers
fn photo(doc: &Document, held: &Object, new: &Stream, size: Option<&(f64, f64)>, to: Detail, cancel: &Cancel) -> Option<Stream> {
    let d = held.as_dict()?;
    let get = |k: &str| doc.dict_get(d, k);
    let is = |k: &str, v: &str| get(k).is_some_and(|n| n.as_name().is_some_and(|n| n == v));
    let int = |k: &str| get(k).and_then(|n| n.as_i64());
    // with these its dots mean something else than how they look
    if !is("Subtype", "Image") || is_true(get("ImageMask").as_deref()) || int("SMaskInData").unwrap_or(0) != 0 || ["Decode", "Matte", "Alternates"].iter().any(|k| get(k).is_some()) {
        return None;
    }
    // the mask of a photo has to have as many dots as it where its colours were mixed with one (Matte)
    if get("SMask").is_some_and(|m| m.as_dict().is_some_and(|m| m.contains_key(&key("Matte")))) || get("Mask").is_some_and(|m| m.as_array().is_some()) {
        return None;
    }
    let colors = plain_colors(doc, &*get("ColorSpace")?)?;
    let (w, h) = (int("Width")?, int("Height")?);
    if int("BitsPerComponent").is_some_and(|b| b != 8) || w < 1 || h < 1 {
        return None;
    }
    let old = doc.stream_raw(held)?.len();
    let (w, h, dots) = (w as f64, h as f64, to.dots() / 72.0);
    // no smaller than the page needs across and down, and still of the same form
    let by = size.map(|(pw, ph)| (pw * dots / w).max(ph * dots / h)).filter(|by| by.is_finite())?.min(1.0);
    // a little too fine is left as it is, and so is one that is small already
    let by = if by > 0.8 { 1.0 } else { by.max(1.0 / w.min(h)) };
    if old < 4096 {
        return None;
    }
    let lossy = matches!(doc.stream_decoded(held, cancel).ok()?.image, Some((n, _)) if matches!(n.as_str(), Some("DCTDecode" | "DCT" | "JPXDecode")));
    // depth 1: its mask is a picture of its own here
    let Picture { width, height, rgba, stencil: false, damaged: false } = load(doc, held, cancel, 1, Some((w * by, h * by))).ok()?? else { return None };
    let samples: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| p[..colors].iter().copied()).collect();
    drop(rgba);
    let mut dict: Dict = new.dict.clone();
    for k in ["DecodeParms", "Filter", "F", "DP"] {
        dict.remove(&key(k));
    }
    for (k, v) in [("Width", Object::Int(width as i64)), ("Height", Object::Int(height as i64)), ("BitsPerComponent", Object::Int(8))] {
        dict.insert(key(k), v);
    }
    let photo = jpeg_of(&samples, width, height, colors, to.kept(!lossy))?;
    // one that was whole before stays so where that takes no more room
    let whole = if lossy { None } else { packed(&samples, width, height, colors).ok().filter(|p| p.len() <= photo.len()) };
    let data = if let Some(whole) = whole {
        let how = Dict::from([(key("Predictor"), Object::Int(15)), (key("Colors"), Object::Int(colors as i64)), (key("Columns"), Object::Int(width as i64))]);
        dict.insert(key("Filter"), name("FlateDecode"));
        dict.insert(key("DecodeParms"), Object::Dict(how));
        whole
    } else {
        dict.insert(key("Filter"), name("DCTDecode"));
        photo
    };
    (data.len() < old / 5 * 4).then_some(Stream { dict, data: StreamData::Owned(data) })
}

fn is_true(o: Option<&Object>) -> bool {
    matches!(o, Some(Object::Bool(true)))
}

// how many colours, where a dot's numbers can go into a JPEG as they are
fn plain_colors(doc: &Document, space: &Object) -> Option<usize> {
    let known = |n: &commonty_pdf::Name| match n.as_str()? { "DeviceGray" | "CalGray" => Some(1), "DeviceRGB" | "CalRGB" => Some(3), _ => None };
    match space {
        Object::Name(n) => known(n),
        Object::Array(a) => {
            let kind = doc.resolve(a.first()?);
            let kind = kind.as_name()?;
            if *kind != *"ICCBased" {
                return known(kind);
            }
            let n = doc.dict_get(doc.resolve(a.get(1)?).as_dict()?, "N")?.as_i64()?;
            matches!(n, 1 | 3).then_some(n as usize)
        }
        _ => None,
    }
}

// a stream that was not packed, or in a way of old
fn tight(doc: &Document, held: &Object, new: &Stream, cancel: &Cancel) -> Option<Stream> {
    let d = held.as_dict()?;
    // programs look for this one unpacked
    if doc.dict_get(d, "Type").is_some_and(|t| t.as_name().is_some_and(|t| t == "Metadata")) || d.contains_key(&key("F")) {
        return None;
    }
    let old = |n: &Object| doc.resolve(n).as_name().is_some_and(|n| matches!(n.as_str(), Some("LZWDecode" | "ASCII85Decode" | "ASCIIHexDecode" | "RunLengthDecode" | "FlateDecode")));
    let filters = match doc.dict_get(d, "Filter").as_deref() {
        None => vec![],
        Some(Object::Array(a)) => a.clone(),
        Some(o) => vec![o.clone()],
    };
    if !filters.iter().all(old) || matches!(&filters[..], [one] if doc.resolve(one).as_name().is_some_and(|n| n == "FlateDecode")) {
        return None;
    }
    let raw = doc.stream_raw(held)?.len();
    let data = deflated(&doc.stream_data(held, cancel).ok()?).ok()?;
    let mut dict = new.dict.clone();
    dict.remove(&key("DecodeParms"));
    dict.insert(key("Filter"), name("FlateDecode"));
    (data.len() < raw).then_some(Stream { dict, data: StreamData::Owned(data) })
}

//! Pictures (8.9): image XObjects and inline images read into RGBA. Plain samples of 1, 2, 4, 8 and 16 bits in
//! gray, RGB, CMYK, Indexed and ICC-based spaces; JPEG through the `image` crate; stencil masks, soft masks.
//! The size is checked against the limit before anything is allocated or decoded.
use crate::cancel::Cancel;
use crate::document::Document;
use crate::error::{Error, Result};
use crate::object::Object;
use crate::render::cmyk;

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// not premultiplied
    pub rgba: Vec<u8>,
    /// a stencil: only the alpha means anything, painted in the fill colour
    pub stencil: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Space {
    Gray,
    Rgb,
    Cmyk,
    /// one ink: tint 1 is dark
    Tint,
    Indexed(Box<Space>, Vec<u8>, usize),
}

impl Space {
    pub(crate) fn comps(&self) -> usize {
        match self {
            Space::Gray | Space::Tint | Space::Indexed(..) => 1,
            Space::Rgb => 3,
            Space::Cmyk => 4,
        }
    }
    /// components in 0..=1 to RGB
    pub(crate) fn rgb(&self, c: &[f64]) -> [u8; 3] {
        let b = |v: f64| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        match self {
            Space::Gray => [b(c[0]); 3],
            Space::Tint => [b(1.0 - c[0]); 3],
            Space::Rgb => [b(c[0]), b(c[1]), b(c[2])],
            Space::Cmyk => cmyk(c[0], c[1], c[2], c[3]),
            Space::Indexed(base, table, hival) => {
                let i = (c[0].round().max(0.0) as usize).min(*hival);
                let n = base.comps();
                let comps: Vec<f64> = (0..n).map(|k| table.get(i * n + k).copied().unwrap_or(0) as f64 / 255.0).collect();
                base.rgb(&comps)
            }
        }
    }
}

pub(crate) fn space(doc: &Document, o: &Object, cancel: &Cancel, depth: usize) -> Option<Space> {
    if depth > 4 {
        return None;
    }
    let o = doc.resolve(o);
    match &*o {
        Object::Name(n) => match n.as_str()? {
            "DeviceGray" | "G" | "CalGray" => Some(Space::Gray),
            "DeviceRGB" | "RGB" | "CalRGB" => Some(Space::Rgb),
            "DeviceCMYK" | "CMYK" => Some(Space::Cmyk),
            _ => None,
        },
        Object::Array(a) => {
            let kind = doc.resolve(a.first()?);
            match kind.as_name()?.as_str()? {
                "ICCBased" => {
                    let s = doc.resolve(a.get(1)?);
                    let Object::Stream(st) = &*s else { return None };
                    match doc.dict_get(&st.dict, "N")?.as_i64()? {
                        1 => Some(Space::Gray),
                        3 => Some(Space::Rgb),
                        4 => Some(Space::Cmyk),
                        _ => None,
                    }
                }
                "CalGray" => Some(Space::Gray),
                "CalRGB" | "Lab" => Some(Space::Rgb),
                "Separation" => Some(Space::Tint),
                "Indexed" | "I" => {
                    let base = space(doc, a.get(1)?, cancel, depth + 1)?;
                    let hival = doc.resolve(a.get(2)?).as_i64()?.clamp(0, 255) as usize;
                    let t = doc.resolve(a.get(3)?);
                    let table = match &*t {
                        Object::String(s) => s.bytes.clone(),
                        Object::Stream(_) => doc.stream_data(&t, cancel).ok()?,
                        _ => return None,
                    };
                    Some(Space::Indexed(Box::new(base), table, hival))
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// An image stream (an XObject, or an inline image with its data as an owned stream) as a picture
pub fn load(doc: &Document, obj: &Object, cancel: &Cancel, depth: usize) -> Result<Option<Picture>> {
    let Object::Stream(st) = obj else { return Ok(None) };
    let d = &st.dict;
    let get = |long: &str, short: &str| doc.dict_get(d, long).or_else(|| doc.dict_get(d, short));
    let (Some(w), Some(h)) = (get("Width", "W").and_then(|o| o.as_i64()), get("Height", "H").and_then(|o| o.as_i64())) else { return Ok(None) };
    if w <= 0 || h <= 0 || (w as u64).saturating_mul(h as u64) > doc.limits().picture_pixels {
        return Err(Error::Limit("the size of a picture"));
    }
    let (w, h) = (w as usize, h as usize);
    let dec = doc.stream_decoded(obj, cancel)?;
    let stencil = get("ImageMask", "IM").and_then(|o| if let Object::Bool(b) = &*o { Some(*b) } else { None }).unwrap_or(false);
    let decode: Option<Vec<f64>> = get("Decode", "D").and_then(|a| a.as_array().map(|a| a.iter().filter_map(|x| doc.resolve(x).as_f64()).collect()));

    // pictures that are their own format
    if let Some((name, _)) = &dec.image {
        if name.as_str() == Some("DCTDecode") || name.as_str() == Some("DCT") {
            return Ok(jpeg(&dec.data, w, h, doc.limits().picture_pixels).map(|(rgba, jw, jh)| Picture { width: jw, height: jh, rgba, stencil: false }));
        }
        return Ok(None);
    }

    let bpc = if stencil { 1 } else { get("BitsPerComponent", "BPC").and_then(|o| o.as_i64()).unwrap_or(8) as usize };
    if ![1, 2, 4, 8, 16].contains(&bpc) {
        return Ok(None);
    }
    let sp = if stencil { Space::Gray } else {
        match get("ColorSpace", "CS").and_then(|c| space(doc, &c, cancel, 0)) {
            Some(s) => s,
            None => return Ok(None),
        }
    };
    let n = sp.comps();
    let row_bytes = (w * n * bpc).div_ceil(8);
    let max = ((1u64 << bpc) - 1) as f64;
    let indexed = matches!(sp, Space::Indexed(..));
    let dec_for = |k: usize| -> (f64, f64) {
        match &decode {
            Some(d) if d.len() >= 2 * (k + 1) => (d[2 * k], d[2 * k + 1]),
            _ => if indexed { (0.0, max) } else { (0.0, 1.0) },
        }
    };
    let mut rgba = vec![0u8; w * h * 4];
    let mut comps = vec![0.0f64; n];
    for y in 0..h {
        let row = dec.data.get(y * row_bytes..).map(|r| &r[..r.len().min(row_bytes)]).unwrap_or(&[]);
        let sample = |idx: usize| -> f64 {
            // the idx-th sample of the row, missing data reads as 0
            let bit = idx * bpc;
            let byte = bit / 8;
            match bpc {
                8 => row.get(byte).copied().unwrap_or(0) as f64,
                16 => ((row.get(byte).copied().unwrap_or(0) as u32) << 8 | row.get(byte + 1).copied().unwrap_or(0) as u32) as f64,
                _ => ((row.get(byte).copied().unwrap_or(0) >> (8 - bpc - bit % 8)) & ((1 << bpc) - 1) as u8) as f64,
            }
        };
        for x in 0..w {
            let o = (y * w + x) * 4;
            if stencil {
                let (d0, _) = dec_for(0);
                let v = sample(x);
                // sample 0 paints with the default decode; 1 with [1 0]
                let paints = if d0 >= 0.5 { v >= 0.5 } else { v < 0.5 };
                rgba[o + 3] = if paints { 255 } else { 0 };
                continue;
            }
            for (k, c) in comps.iter_mut().enumerate() {
                let (a, b) = dec_for(k);
                *c = a + sample(x * n + k) / max * (b - a);
            }
            let c = sp.rgb(&comps);
            rgba[o..o + 3].copy_from_slice(&c);
            rgba[o + 3] = 255;
        }
    }
    let mut pic = Picture { width: w, height: h, rgba, stencil };
    // a soft mask, or an explicit mask, gives the alpha
    if depth == 0 && !stencil {
        if let Some(m) = doc.dict_get(d, "SMask") {
            if let Some(mp) = load(doc, &m, cancel, 1)? {
                apply_mask(&mut pic, &mp, false);
            }
        } else if let Some(m) = doc.dict_get(d, "Mask") {
            if matches!(&*m, Object::Stream(_)) {
                if let Some(mp) = load(doc, &m, cancel, 1)? {
                    apply_mask(&mut pic, &mp, true);
                }
            }
        }
    }
    Ok(Some(pic))
}

// the mask sampled at the picture's size; a stencil mask's painted samples are the ones that show,
// a soft mask's gray is the alpha
fn apply_mask(pic: &mut Picture, m: &Picture, stencil: bool) {
    for y in 0..pic.height {
        for x in 0..pic.width {
            let (mx, my) = (x * m.width / pic.width, y * m.height / pic.height);
            let mo = (my * m.width + mx) * 4;
            let a = if stencil { 255 - m.rgba[mo + 3] } else { m.rgba[mo] };
            // an explicit mask's painted samples are the ones masked out
            pic.rgba[(y * pic.width + x) * 4 + 3] = a;
        }
    }
}

fn jpeg(data: &[u8], w: usize, h: usize, max_pixels: u64) -> Option<(Vec<u8>, usize, usize)> {
    use image::ImageDecoder;
    let dec = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(data)).ok()?;
    let (jw, jh) = dec.dimensions();
    if (jw as u64) * (jh as u64) > max_pixels || jw == 0 || jh == 0 {
        return None;
    }
    let _ = (w, h);
    let img = image::DynamicImage::from_decoder(dec).ok()?;
    let rgba = img.to_rgba8();
    Some((rgba.into_raw(), jw as usize, jh as usize))
}

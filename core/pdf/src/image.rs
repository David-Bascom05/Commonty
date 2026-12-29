//! Pictures (8.9): image XObjects and inline images read into RGBA. Plain samples of 1, 2, 4, 8 and 16 bits in
//! gray, RGB, CMYK, Indexed and ICC-based spaces; JPEG through the `image` crate; scans in fax coding and JBIG2
//! and JPEG 2000 through our own readers (`fax`, `jbig2`, `jpx`); stencil masks, soft masks. One drawn smaller than it is comes
//! smaller, each sample the mean of those it stands for.
//! The size is checked against the limit before anything is allocated or decoded.
use crate::cancel::Cancel;
use crate::document::Document;
use crate::error::{Error, Result};
use crate::object::{Dict, Name, Object};
use crate::render::cmyk;
use crate::{fax, jbig2, jpx};

#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    /// not premultiplied
    pub rgba: Vec<u8>,
    /// a stencil: only the alpha means anything, painted in the fill colour
    pub stencil: bool,
    /// something of it could not be read
    pub damaged: bool,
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

/// The samples of a picture, before its colours
pub struct Samples {
    pub data: Vec<u8>,
    /// how many bits each has, where the way it was packed says so
    pub bits: Option<usize>,
    /// the filter that is not undone here, of a photo
    pub photo: Option<Name>,
    /// a scan of which something could not be read
    pub damaged: bool,
}

/// A picture's samples, plain ones and those of a scan; a photo's as they are packed
pub fn samples(doc: &Document, obj: &Object, w: usize, h: usize, cancel: &Cancel) -> Result<Samples> {
    let dec = doc.stream_decoded(obj, cancel)?;
    let Some((kind, how)) = dec.image else { return Ok(Samples { data: dec.data, bits: None, photo: None, damaged: false }) };
    let most = doc.limits().picture_pixels;
    let flag = |k: &str| doc.dict_get(&how, k).is_some_and(|o| *o == Object::Bool(true));
    let (mut data, dark, damaged) = match kind.as_str() {
        Some("CCITTFaxDecode" | "CCF") => {
            let num = |k: &str, or: i64| doc.dict_get(&how, k).and_then(|o| o.as_i64()).unwrap_or(or);
            let columns = usize::try_from(num("Columns", 1728)).unwrap_or(0);
            if columns == 0 || (columns as u64).saturating_mul(h as u64) > most {
                return Err(Error::Limit("the size of a picture"));
            }
            let coding = fax::Coding { k: num("K", 0), columns, aligned: flag("EncodedByteAlign"), marked: flag("EndOfLine") };
            let f = fax::decode(&dec.data, coding, h, cancel)?;
            (f.bits, flag("BlackIs1"), f.damaged)
        }
        Some("JBIG2Decode") => {
            let globals = match doc.dict_get(&how, "JBIG2Globals") {
                Some(g) => doc.stream_data(&g, cancel)?,
                None => vec![],
            };
            let (bits, damaged) = jbig2::decode(&dec.data, &globals, w, h, most, cancel)?;
            // black is 0 for every PDF picture, whatever it was in the coding
            (bits, false, damaged)
        }
        _ => return Ok(Samples { data: dec.data, bits: None, photo: Some(kind), damaged: false }),
    };
    if !dark {
        data.iter_mut().for_each(|b| *b = !*b);
    }
    Ok(Samples { data, bits: Some(1), photo: None, damaged })
}

/// An image stream (an XObject, or an inline image with its data as an owned stream) as a picture.
/// `most`: how many of the page's dots it fills across and down; it has at least as many samples, if there are any
pub fn load(doc: &Document, obj: &Object, cancel: &Cancel, depth: usize, most: Option<(f64, f64)>) -> Result<Option<Picture>> {
    let Object::Stream(st) = obj else { return Ok(None) };
    let d = &st.dict;
    let get = |long: &str, short: &str| doc.dict_get(d, long).or_else(|| doc.dict_get(d, short));
    let (Some(w), Some(h)) = (get("Width", "W").and_then(|o| o.as_i64()), get("Height", "H").and_then(|o| o.as_i64())) else { return Ok(None) };
    if w <= 0 || h <= 0 || (w as u64).saturating_mul(h as u64) > doc.limits().picture_pixels {
        return Err(Error::Limit("the size of a picture"));
    }
    let (w, h) = (w as usize, h as usize);
    let dec = samples(doc, obj, w, h, cancel)?;
    let stencil = get("ImageMask", "IM").is_some_and(|o| *o == Object::Bool(true));

    // pictures that are their own format
    let pic = if let Some(name) = &dec.photo {
        if name.as_str() == Some("JPXDecode") {
            let j = jpx::decode(&dec.data, most, doc.limits().picture_pixels, cancel)?;
            return Ok(fine_photo(doc, d, &j, depth, most, cancel)?.map(|p| Picture { damaged: p.damaged || j.damaged, ..p }));
        }
        let Some((px, n, w, h)) = jpeg(&dec.data, doc.limits().picture_pixels) else { return Ok(None) };
        smaller(w, h, most, false, cancel, || |y: usize, out: &mut [u8]| {
            for (o, p) in out.chunks_exact_mut(4).zip(px[y * w * n..][..w * n].chunks_exact(n)) {
                o.copy_from_slice(&if n == 3 { [p[0], p[1], p[2], 255] } else { [p[0], p[0], p[0], 255] });
            }
        })?
    } else {
        match plain(doc, d, &dec, (w, h), stencil, most, cancel)? {
            Some(p) => Picture { damaged: dec.damaged, ..p },
            None => return Ok(None),
        }
    };
    with_mask(doc, d, pic, depth, most, cancel)
}

// a soft mask, or an explicit mask, gives the alpha
fn with_mask(doc: &Document, d: &Dict, pic: Picture, depth: usize, most: Option<(f64, f64)>, cancel: &Cancel) -> Result<Option<Picture>> {
    if depth == 0 && !pic.stencil {
        for (k, soft) in [("SMask", true), ("Mask", false)] {
            let Some(m) = doc.dict_get(d, k).filter(|m| matches!(**m, Object::Stream(_))) else { continue };
            return Ok(Some(match load(doc, &m, cancel, 1, most)? {
                Some(m) => masked(pic, &m, soft),
                None => pic,
            }));
        }
    }
    Ok(Some(pic))
}

// JPEG 2000: its colours are the dictionary's, or else the file's own
fn fine_photo(doc: &Document, d: &Dict, j: &jpx::Jpx, depth: usize, most: Option<(f64, f64)>, cancel: &Cancel) -> Result<Option<Picture>> {
    use jpx::Colours;
    let named = doc.dict_get(d, "ColorSpace").and_then(|c| space(doc, &c, cancel, 0)).filter(|s| s.comps() <= j.planes.len());
    let own = named.is_none();
    let sp = named.or(match (j.colours, j.planes.len()) {
        (Some(Colours::Cmyk), 4..) | (None, 4..) => Some(Space::Cmyk),
        (_, 3..) => Some(Space::Rgb),
        (_, 1..) => Some(Space::Gray),
        _ => None,
    });
    let Some(sp) = sp else { return Ok(None) };
    let indexed = matches!(sp, Space::Indexed(..));
    let planes = &j.planes[..sp.comps()];
    let decode: Option<Vec<f64>> = doc.dict_get(d, "Decode").and_then(|a| a.as_array().map(|a| a.iter().filter_map(|x| doc.resolve(x).as_f64()).collect())).filter(|v: &Vec<f64>| v.len() >= 2 * planes.len() && !indexed);
    let bright = |p: &jpx::Plane, i: usize| f64::from(p.px[i]) / f64::from((1u32 << p.depth) - 1);
    let mixed = own && j.colours == Some(Colours::Ycc) && planes.len() == 3;
    let known: Option<Vec<[u8; 3]>> = (planes.len() == 1 && planes[0].depth <= 8).then(|| (0..1u32 << planes[0].depth).map(|v| {
        let v = if indexed { f64::from(v) } else { f64::from(v) / f64::from((1u32 << planes[0].depth) - 1) };
        sp.rgb(&[decode.as_ref().map_or(v, |d| d[0] + v * (d[1] - d[0]))])
    }).collect());
    // whether what shows through is told by the picture itself
    let alpha = j.alpha.as_ref().filter(|_| doc.dict_get(d, "SMaskInData").and_then(|v| v.as_i64()).unwrap_or(0) > 0);
    let pic = smaller(j.w, j.h, most, false, cancel, || { let mut c = vec![0.0; planes.len()]; let (known, decode, sp, bright) = (&known, &decode, &sp, &bright); move |y: usize, out: &mut [u8]| {
        for (x, o) in out.chunks_exact_mut(4).enumerate() {
            let i = y * j.w + x;
            let rgb = match &known {
                Some(t) => t[usize::from(planes[0].px[i])],
                None => {
                    for (k, (c, p)) in c.iter_mut().zip(planes).enumerate() {
                        *c = if indexed { f64::from(p.px[i]) } else { bright(p, i) };
                        if let Some(d) = &decode {
                            *c = d[2 * k] + *c * (d[2 * k + 1] - d[2 * k]);
                        }
                    }
                    if mixed {
                        let (a, u, v) = (c[0], c[1] - 0.5, c[2] - 0.5);
                        c.copy_from_slice(&[a + 1.402 * v, a - 0.344_136 * u - 0.714_136 * v, a + 1.772 * u]);
                    }
                    sp.rgb(&c)
                }
            };
            o[..3].copy_from_slice(&rgb);
            o[3] = alpha.map_or(255, |a| (bright(a, i) * 255.0 + 0.5) as u8);
        }
    } })?;
    if alpha.is_some() {
        return Ok(Some(pic));
    }
    with_mask(doc, d, pic, depth, most, cancel)
}

fn plain(doc: &Document, d: &Dict, dec: &Samples, (w, h): (usize, usize), stencil: bool, most: Option<(f64, f64)>, cancel: &Cancel) -> Result<Option<Picture>> {
    let get = |long: &str, short: &str| doc.dict_get(d, long).or_else(|| doc.dict_get(d, short));
    let decode: Option<Vec<f64>> = get("Decode", "D").and_then(|a| a.as_array().map(|a| a.iter().filter_map(|x| doc.resolve(x).as_f64()).collect()));
    let bpc = if stencil { 1 } else { dec.bits.unwrap_or_else(|| get("BitsPerComponent", "BPC").and_then(|o| o.as_i64()).unwrap_or(8) as usize) };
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
    let colour = |raw: &[f64], comps: &mut [f64]| -> [u8; 4] {
        if stencil {
            // sample 0 paints with the default decode; 1 with [1 0]
            let paints = if dec_for(0).0 >= 0.5 { raw[0] >= 0.5 } else { raw[0] < 0.5 };
            return [0, 0, 0, if paints { 255 } else { 0 }];
        }
        for (k, c) in comps.iter_mut().enumerate() {
            let (a, b) = dec_for(k);
            *c = a + raw[k] / max * (b - a);
        }
        let c = sp.rgb(comps);
        [c[0], c[1], c[2], 255]
    };
    // one number to a sample, and few of them: each colour is worked out once
    let known: Option<Vec<[u8; 4]>> = (n == 1 && bpc <= 8).then(|| (0..1usize << bpc).map(|v| colour(&[v as f64], &mut [0.0])).collect());
    let picture = smaller(w, h, most, stencil, cancel, || { let (mut raw, mut comps) = (vec![0.0f64; n], vec![0.0f64; n]); let (dec, known, colour) = (&dec, &known, &colour); move |y: usize, out: &mut [u8]| {
        let row = dec.data.get(y * row_bytes..).map(|r| &r[..r.len().min(row_bytes)]).unwrap_or(&[]);
        // the idx-th sample of the row, missing data reads as 0
        let sample = |idx: usize| -> u32 {
            let bit = idx * bpc;
            let byte = |i: usize| u32::from(row.get(i).copied().unwrap_or(0));
            match bpc {
                8 => byte(idx),
                16 => byte(idx * 2) << 8 | byte(idx * 2 + 1),
                _ => byte(bit / 8) >> (8 - bpc - bit % 8) & ((1 << bpc) - 1),
            }
        };
        for (x, o) in out.chunks_exact_mut(4).enumerate() {
            let c = match &known {
                Some(t) => t[sample(x) as usize],
                None => {
                    for (k, r) in raw.iter_mut().enumerate() {
                        *r = f64::from(sample(x * n + k));
                    }
                    colour(&raw, &mut comps)
                }
            };
            o.copy_from_slice(&c);
        }
    } })?;
    Ok(Some(picture))
}

// a picture of `w` by `h`, no larger than `most`: each sample is the mean of all it stands for, with those on
// its edge by the part of them that is its own. `rows` makes what gives the rows, once for each core at work
pub(crate) fn smaller<R: FnMut(usize, &mut [u8])>(w: usize, h: usize, most: Option<(f64, f64)>, stencil: bool, cancel: &Cancel, rows: impl Fn() -> R + Sync) -> Result<Picture> {
    let side = |n: usize, to: f64| if to.is_finite() && to < n as f64 { (to.ceil() as usize).clamp(1, n) } else { n };
    let (nw, nh) = most.map_or((w, h), |(a, b)| (side(w, a), side(h, b)));
    let mut rgba = vec![0u8; nw * nh * 4];
    // where the i-th of `n` goes among `to`, and how much of it to there and to the next
    let share = |i: usize, n: usize, to: usize| -> (usize, f32, f32) {
        let at = i * to / n;
        let over = ((i + 1) * to).saturating_sub((at + 1) * n);
        (at, (to - over) as f32 / n as f32, over as f32 / n as f32)
    };
    let across: Vec<(usize, f32, f32)> = (0..w).map(|x| share(x, w, nw)).collect();
    crate::bands::each(&mut rgba, nw * 4, crate::bands::runs(nh, w * h), |run, out| {
        let mut row = rows();
        if (nw, nh) == (w, h) {
            for (y, o) in run.zip(out.chunks_exact_mut(w * 4)) {
                if y % 64 == 0 && cancel.stopped() {
                    return;
                }
                row(y, o);
            }
            return;
        }
        // whole rows are added up first, which goes many samples at a time, and each sum is gathered across once
        let mut line = vec![0u8; w * 4];
        let (mut now, mut next) = (vec![0f32; w * 4], vec![0f32; w * 4]);
        let mut one = vec![[0f32; 4]; nw + 1];
        // from the row of the picture that this run's first row begins in, which may be the end of the run before
        for y in run.start * h / nh..h {
            if y % 64 == 0 && cancel.stopped() {
                return;
            }
            let (at, a, b) = share(y, h, nh);
            if at >= run.end {
                return;
            }
            let mine = at >= run.start;
            if mine || b > 0.0 {
                row(y, &mut line);
                if mine {
                    now.iter_mut().zip(&line).for_each(|(n, p)| *n += a * f32::from(*p));
                }
                if b > 0.0 {
                    next.iter_mut().zip(&line).for_each(|(n, p)| *n += b * f32::from(*p));
                }
            }
            if (y + 1) * nh / h > at {
                if mine {
                    one.fill([0.0; 4]);
                    for ((at, a, b), p) in across.iter().zip(now.chunks_exact(4)) {
                        let to = &mut one[*at];
                        for k in 0..4 {
                            to[k] += a * p[k];
                        }
                        // most stand for one alone
                        if *b > 0.0 {
                            let to = &mut one[*at + 1];
                            for k in 0..4 {
                                to[k] += b * p[k];
                            }
                        }
                    }
                    for (n, o) in one.iter().zip(out[(at - run.start) * nw * 4..].chunks_exact_mut(4).take(nw)) {
                        for k in 0..4 {
                            o[k] = (n[k] + 0.5) as u8;
                        }
                    }
                }
                std::mem::swap(&mut now, &mut next);
                next.fill(0.0);
            }
        }
    });
    cancel.check()?;
    Ok(Picture { width: nw, height: nh, rgba, stencil, damaged: false })
}

// the picture as its mask lets it through: a soft mask's gray is the alpha, and an explicit mask's painted
// samples are the ones that show. It gets the finer of the two sizes: words in a fine mask over a coarse
// picture of their colour is how many scanners write a page
fn masked(p: Picture, m: &Picture, soft: bool) -> Picture {
    let alpha = |i: usize| if soft { m.rgba[i * 4] } else { m.rgba[i * 4 + 3] };
    let (width, height) = (p.width.max(m.width), p.height.max(m.height));
    let across: Vec<(usize, usize)> = (0..width).map(|x| ((2 * x + 1) * p.width / (2 * width), (2 * x + 1) * m.width / (2 * width))).collect();
    let mut rgba = Vec::with_capacity(width * height * 4);
    for y in 0..height {
        let (py, my) = ((2 * y + 1) * p.height / (2 * height), (2 * y + 1) * m.height / (2 * height));
        for (px, mx) in &across {
            let o = (py * p.width + px) * 4;
            rgba.extend_from_slice(&p.rgba[o..o + 3]);
            rgba.push(alpha(my * m.width + mx));
        }
    }
    Picture { width, height, rgba, stencil: false, damaged: p.damaged || m.damaged }
}

// a photo's samples, how many to a dot (1, gray, or 3), and its size
pub(crate) fn jpeg(data: &[u8], max_pixels: u64) -> Option<(Vec<u8>, usize, usize, usize)> {
    use image::ImageDecoder;
    let dec = image::codecs::jpeg::JpegDecoder::new(std::io::Cursor::new(data)).ok()?;
    let (w, h) = dec.dimensions();
    if (w as u64) * (h as u64) > max_pixels || w == 0 || h == 0 {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    Some(match image::DynamicImage::from_decoder(dec).ok()? {
        image::DynamicImage::ImageLuma8(p) => (p.into_raw(), 1, w, h),
        p => (p.into_rgb8().into_raw(), 3, w, h),
    })
}

/// Samples of 8 bits, gray (1) or RGB (3), as a JPEG that keeps `quality` of 100
pub fn jpeg_of(data: &[u8], width: usize, height: usize, colors: usize, quality: u8) -> Option<Vec<u8>> {
    let kind = if colors == 1 { ::image::ExtendedColorType::L8 } else { ::image::ExtendedColorType::Rgb8 };
    let mut out = vec![];
    let mut e = ::image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    e.encode(data, u32::try_from(width).ok()?, u32::try_from(height).ok()?, kind).ok()?;
    Some(out)
}

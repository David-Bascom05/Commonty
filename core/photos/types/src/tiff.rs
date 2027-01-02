//! TIFF, its first picture, by the tiff crate (Rust): numbers of 1 to 16 bits
//! or floats, packed any of its ways, in strips or tiles, colours together or
//! a plane each, by a palette, as YCbCr (JPEG inside) or in inks.
use crate::open::{Photo, Samples};
use crate::profile::{Reading, Said, Space};
use crate::MOST_PIXELS;
use std::sync::Arc;
use tiff::decoder::{Decoder, DecodingResult, Limits};
use tiff::{tags::Tag, ColorType};

pub(crate) fn decoded(file: &[u8]) -> Result<Photo, String> {
    let bad = |e: tiff::TiffError| e.to_string();
    let mut limits = Limits::default();
    // four numbers of four bytes a pixel, and less for a piece of it
    limits.decoding_buffer_size = usize::try_from(MOST_PIXELS * 16).unwrap_or(usize::MAX / 2);
    limits.intermediate_buffer_size = limits.decoding_buffer_size / 2;
    limits.ifd_value_size = 16 << 20;
    let grey = palette_as_grey(file);
    let mut d = Decoder::new(std::io::Cursor::new(grey.as_deref().unwrap_or(file))).map_err(bad)?.with_limits(limits);
    let (w, h) = d.dimensions().map_err(bad)?;
    if w == 0 || h == 0 { return Err("an empty picture".into()); }
    if u64::from(w) * u64::from(h) > MOST_PIXELS { return Err("a picture too large to show".into()); }
    let kind = d.colortype().map_err(bad)?;
    let n = usize::from(d.find_tag_unsigned::<u16>(Tag::SamplesPerPixel).map_err(bad)?.unwrap_or(1));
    let bits = kind.bit_depth();
    let (colours, clear) = match kind {
        ColorType::Gray(_) => (1, false),
        ColorType::Multiband { .. } | ColorType::GrayA(_) if n == 2 => (1, true),
        ColorType::RGB(_) | ColorType::YCbCr(_) => (3, false),
        ColorType::RGBA(_) => (3, true),
        ColorType::CMYK(_) | ColorType::CMYKA(_) => (4, false),
        _ => return Err("a TIFF in colours that are not read".into()),
    };
    if n < colours + usize::from(clear) || n > 5 { return Err("a TIFF in colours that are not read".into()); }
    // what is beyond the colours: 1 is see-through with its colours weakened,
    // 2 without, and 0 anything
    let extra = d.find_tag_unsigned_vec::<u16>(Tag::ExtraSamples).map_err(bad)?.and_then(|v| v.first().copied()).unwrap_or(0);
    let (clear, weakened) = (clear && matches!(extra, 1 | 2), extra == 1);

    let icc = d.find_tag(Tag::IccProfile).map_err(bad)?.and_then(|v| v.into_u8_vec().ok());
    let turned = d.find_tag_unsigned::<u16>(Tag::Orientation).map_err(bad)?.filter(|o| (1..=8).contains(o)).unwrap_or(1);
    let palette = if grey.is_none() { None } else {
        let map = d.find_tag_unsigned_vec::<u16>(Tag::ColorMap).map_err(bad)?.unwrap_or_default();
        if n != 1 || !(1..=8).contains(&bits) || map.len() != 3 << bits { return Err("a TIFF without its palette".into()); }
        // some programs write it in 8 bits
        let times = if map.iter().all(|v| *v < 256) { 257 } else { 1 };
        Some(map.into_iter().map(|v| v * times).collect::<Vec<u16>>())
    };

    let mut all = DecodingResult::U8(Vec::new());
    let layout = d.read_image_to_buffer(&mut all).map_err(bad)?;
    if all.as_buffer(0).as_bytes().len() < layout.complete_len { return Err("a picture too large to show".into()); }
    let floats = matches!(all, DecodingResult::F16(_) | DecodingResult::F32(_));
    let numbers = Numbers { all, n, bits, width: w as usize, row: layout.row_stride.map_or(0, |r| r.get()), plane: (layout.planes > 1).then(|| layout.plane_stride.map_or(0, |p| p.get())) };
    let have = numbers.len();
    let need = match numbers.plane {
        _ if bits < 8 => if n == 1 { numbers.row * h as usize } else { return Err("a TIFF in colours that are not read".into()) },
        Some(p) => p / numbers.bytes() * (n - 1) + w as usize * h as usize,
        None => w as usize * h as usize * n,
    };
    if have < need { return Err("a picture cut off".into()); }

    let reading = match &icc {
        Some(icc) => Reading::of_icc(icc, colours == 1 && palette.is_none()),
        // floats are light, where nothing says otherwise
        None if floats => Reading::of_codes(1, 8),
        None => Some(Reading::of_space(Space::Srgb)),
    };
    let said = match (&icc, &reading) { (None, _) => Said::Nothing, (_, None) => Said::Unreadable, _ => Said::Profile };
    let mut reading = reading.unwrap_or_else(|| Reading::of_space(Space::Srgb));
    // floats that are light may be brighter than white: kept as square roots
    // of a part of the brightest, which are fine enough in the dark as well
    let mut room = None;
    if let (true, Reading::Curves { curve, matrix, hlg: false }) = (floats, &reading) {
        if (curve(0, 0.5) - 0.5).abs() < 1e-3 {
            let most = numbers.brightest().clamp(1.0, 1000.0);
            room = Some(most);
            reading = Reading::Curves { curve: Arc::new(move |_, v| v * v * most), matrix: *matrix, hlg: false };
        }
    }

    let mut out = vec![0u16; w as usize * h as usize * 3];
    crate::by_rows(&mut out, w as usize * 3, |y, line| for (x, o) in line.chunks_exact_mut(3).enumerate() {
        let at = |c: usize| numbers.at(x, y as usize, c);
        if let Some(map) = &palette {
            let (i, each) = (numbers.whole(x, y as usize), map.len() / 3);
            for c in 0..3 { o[c] = map[c * each + i]; }
            continue;
        }
        let mut v = match kind {
            _ if colours == 1 => [at(0); 3],
            ColorType::YCbCr(_) => ycc([at(0), at(1), at(2)]),
            ColorType::CMYK(_) | ColorType::CMYKA(_) => [0, 1, 2].map(|c| (1.0 - at(c)) * (1.0 - at(3))),
            _ => [at(0), at(1), at(2)],
        };
        if clear {
            let a = at(colours).clamp(0.0, 1.0);
            v = v.map(|v| if weakened { v } else { v * a } + 1.0 - a);
        }
        put(o, v, room);
    });
    Ok(Photo::new((w, h), turned, Samples::Sixteen(out), reading, said))
}

// the library reads no palettes, and gives the places in one where the file
// says its numbers are greys
fn palette_as_grey(file: &[u8]) -> Option<Vec<u8>> {
    let little = file.starts_with(b"II*\0");
    if !little && !file.starts_with(b"MM\0*") { return None; }
    let two = |at: usize| file.get(at..at + 2).map(|b| if little { u16::from_le_bytes([b[0], b[1]]) } else { u16::from_be_bytes([b[0], b[1]]) });
    let first = file.get(4..8).map(|b| if little { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) })? as usize;
    let at = (0..usize::from(two(first)?)).map(|i| first + 2 + i * 12).find(|at| two(*at) == Some(0x0106))? + 8;
    if two(at) != Some(3) { return None; }
    let mut out = file.to_vec();
    out[at..at + 2].copy_from_slice(&if little { 1u16.to_le_bytes() } else { 1u16.to_be_bytes() });
    Some(out)
}

fn put(o: &mut [u16], v: [f32; 3], room: Option<f32>) {
    for (o, v) in o.iter_mut().zip(v) {
        let v = room.map_or(v, |most| (v.max(0.0) / most).sqrt());
        *o = (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
    }
}

// JPEG's (JFIF, Rec. 601, the full range)
fn ycc([y, b, r]: [f32; 3]) -> [f32; 3] {
    let (b, r) = (b - 128.0 / 255.0, r - 128.0 / 255.0);
    [y + 1.402 * r, y - 0.344_136 * b - 0.714_136 * r, y + 1.772 * b]
}

struct Numbers { all: DecodingResult, n: usize, bits: u8, width: usize, row: usize, plane: Option<usize> }

impl Numbers {
    fn bytes(&self) -> usize { match self.all { DecodingResult::U8(_) => 1, DecodingResult::U16(_) | DecodingResult::F16(_) => 2, _ => 4 } }

    fn len(&self) -> usize {
        match &self.all { DecodingResult::U8(v) => v.len(), DecodingResult::U16(v) => v.len(), DecodingResult::F16(v) => v.len(), DecodingResult::F32(v) => v.len(), DecodingResult::U32(v) => v.len(), _ => 0 }
    }

    fn place(&self, x: usize, y: usize, c: usize) -> usize {
        match self.plane { Some(p) => p / self.bytes() * c + y * self.width + x, None => (y * self.width + x) * self.n + c }
    }

    // a number of one colour as it is in the file: a place in a palette
    fn whole(&self, x: usize, y: usize) -> usize {
        let DecodingResult::U8(v) = &self.all else { return 0 };
        let b = usize::from(self.bits);
        if b == 8 { return usize::from(v[self.place(x, y, 0)]); }
        usize::from(v[y * self.row + x * b / 8] >> (8 - b - x * b % 8)) & ((1 << b) - 1)
    }

    // from 0 to 1, or as the float it is
    fn at(&self, x: usize, y: usize, c: usize) -> f32 {
        if self.bits < 8 { return self.whole(x, y) as f32 / ((1 << self.bits) - 1) as f32; }
        let i = self.place(x, y, c);
        let sound = |v: f32| if v.is_finite() { v } else { 0.0 };
        match &self.all {
            DecodingResult::U8(v) => f32::from(v[i]) / 255.0,
            // 10, 12 and 14 bits come as they are, in 16
            DecodingResult::U16(v) => f32::from(v[i]) / ((1u32 << self.bits) - 1) as f32,
            DecodingResult::U32(v) => (f64::from(v[i]) / f64::from(u32::MAX)) as f32,
            DecodingResult::F16(v) => sound(v[i].to_f32()),
            DecodingResult::F32(v) => sound(v[i]),
            _ => 0.0,
        }
    }

    fn brightest(&self) -> f32 {
        let most = |v: &mut dyn Iterator<Item = f32>| v.filter(|v| v.is_finite()).fold(1.0, f32::max);
        match &self.all { DecodingResult::F16(v) => most(&mut v.iter().map(|v| v.to_f32())), DecodingResult::F32(v) => most(&mut v.iter().copied()), _ => 1.0 }
    }
}

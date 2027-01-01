//! Files and profiles made here, byte by byte, so that what reads them is not
//! what wrote them
#![allow(dead_code)]
use image::{DynamicImage, ImageEncoder, RgbImage};

/// A tag's data: an XYZ colour
pub fn xyz(v: [f64; 3]) -> Vec<u8> {
    let mut b = b"XYZ \0\0\0\0".to_vec();
    for n in v { b.extend(((n * 65536.0).round() as i32).to_be_bytes()); }
    b
}

/// A tone curve of these levels (one is a gamma in 256ths, none is straight)
pub fn curve(levels: &[u16]) -> Vec<u8> {
    let mut b = b"curv\0\0\0\0".to_vec();
    b.extend((levels.len() as u32).to_be_bytes());
    for l in levels { b.extend(l.to_be_bytes()); }
    b
}

/// A profile with these tags; `colours` is "RGB " or "GRAY", `pcs`
/// "XYZ " or "Lab "
pub fn icc(colours: &[u8; 4], pcs: &[u8; 4], tags: &[(&[u8; 4], Vec<u8>)]) -> Vec<u8> {
    let mut b = vec![0u8; 128];
    b[8..12].copy_from_slice(&[2, 0x40, 0, 0]);
    b[12..16].copy_from_slice(b"mntr");
    b[16..20].copy_from_slice(colours);
    b[20..24].copy_from_slice(pcs);
    b[24..36].copy_from_slice(&[7, 0xeb, 0, 1, 0, 1, 0, 0, 0, 0, 0, 0]);
    b[36..40].copy_from_slice(b"acsp");
    b[68..80].copy_from_slice(&xyz([0.9642, 1.0, 0.8249])[8..]);
    b.extend((tags.len() as u32).to_be_bytes());
    let mut at = 132 + tags.len() * 12;
    for (name, data) in tags {
        b.extend(*name);
        b.extend((at as u32).to_be_bytes());
        b.extend((data.len() as u32).to_be_bytes());
        at += data.len().next_multiple_of(4);
    }
    for (_, data) in tags {
        b.extend(data);
        b.resize(b.len().next_multiple_of(4), 0);
    }
    let n = b.len() as u32;
    b[..4].copy_from_slice(&n.to_be_bytes());
    b
}

/// Three primaries and one curve
pub fn shaper(r: [f64; 3], g: [f64; 3], b: [f64; 3], levels: &[u16]) -> Vec<u8> {
    icc(b"RGB ", b"XYZ ", &[(b"rXYZ", xyz(r)), (b"gXYZ", xyz(g)), (b"bXYZ", xyz(b)), (b"rTRC", curve(levels)), (b"gTRC", curve(levels)), (b"bTRC", curve(levels)), (b"wtpt", xyz([0.9642, 1.0, 0.8249]))])
}

/// sRGB's primaries as its own profile has them
pub const SRGB: [[f64; 3]; 3] = [[0.43607, 0.22249, 0.01392], [0.38515, 0.71687, 0.09708], [0.14307, 0.06061, 0.71410]];

/// A table of `grid` steps a channel to Lab, as `of` says (L 0..100, a, b)
pub fn table(grid: u8, of: impl Fn(&[f64]) -> [f64; 3]) -> Vec<u8> {
    let n = 3u8;
    let mut b = b"mft2\0\0\0\0".to_vec();
    b.extend([n, 3, grid, 0]);
    for i in 0..9 { b.extend((if i % 4 == 0 { 65536i32 } else { 0 }).to_be_bytes()); }
    b.extend(2u16.to_be_bytes());
    b.extend(2u16.to_be_bytes());
    for _ in 0..n { b.extend([0, 0, 0xff, 0xff]); }
    for i in 0..u32::from(grid).pow(u32::from(n)) {
        let at: Vec<f64> = (0..u32::from(n)).rev().map(|k| f64::from(i / u32::from(grid).pow(k) % u32::from(grid)) / f64::from(grid - 1)).collect();
        let [l, a, bb] = of(&at);
        // version 2's Lab of 16 bits
        for v in [l / 100.0 * 65280.0, (a + 128.0) * 256.0, (bb + 128.0) * 256.0] { b.extend((v.round().clamp(0.0, 65535.0) as u16).to_be_bytes()); }
    }
    for _ in 0..3 { b.extend([0, 0, 0xff, 0xff]); }
    icc(b"RGB ", b"Lab ", &[(b"A2B0", b.clone()), (b"A2B1", b), (b"wtpt", xyz([0.9642, 1.0, 0.8249]))])
}

pub fn png(img: impl Into<DynamicImage>, icc: Option<Vec<u8>>) -> Vec<u8> {
    let (img, mut out) = (img.into(), Vec::new());
    let mut e = image::codecs::png::PngEncoder::new(&mut out);
    if let Some(icc) = icc { e.set_icc_profile(icc).unwrap(); }
    e.write_image(img.as_bytes(), img.width(), img.height(), img.color().into()).unwrap();
    out
}

pub fn jpeg(img: &RgbImage, icc: Option<&[u8]>) -> Vec<u8> {
    let mut out = Vec::new();
    let mut e = jpeg_encoder::Encoder::new(&mut out, 97);
    if let Some(icc) = icc { e.add_icc_profile(icc).unwrap(); }
    e.encode(img.as_raw(), img.width() as u16, img.height() as u16, jpeg_encoder::ColorType::Rgb).unwrap();
    out
}

/// A PNG with a chunk put before its picture
pub fn with_chunk(png: &[u8], name: &[u8; 4], data: &[u8]) -> Vec<u8> {
    let crc = { let mut c = !0u32; for b in name.iter().chain(data) { c ^= u32::from(*b); for _ in 0..8 { c = if c & 1 == 1 { c >> 1 ^ 0xedb8_8320 } else { c >> 1 }; } } !c };
    let mut out = png[..33].to_vec();
    out.extend((data.len() as u32).to_be_bytes());
    out.extend(name);
    out.extend(data);
    out.extend(crc.to_be_bytes());
    out.extend(&png[33..]);
    out
}

/// A JPEG with an EXIF orientation
pub fn turned(jpeg: &[u8], orientation: u8) -> Vec<u8> {
    let mut out = jpeg[..2].to_vec();
    out.extend([0xff, 0xe1, 0, 34]);
    out.extend(b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0");
    out.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
    out.extend(&jpeg[2..]);
    out
}

/// Numbers that are the same on every run
pub struct Random(pub u64);
impl Random {
    pub fn below(&mut self, n: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) % n.max(1) as u64) as usize
    }
}

/// How a made-up camera's sensor sees: three numbers of linear sRGB, each
/// weakened as its filter does (a white wall is `SENSOR` of each)
pub const SENSOR: [f64; 3] = [0.5, 1.0, 0.625];
/// Its levels of black and of white
pub const LEVELS: (u16, u16) = (512, 16383);

/// What a made-up raw file says of itself
pub struct Dng { pub width: u32, pub height: u32, pub orientation: u16, pub make: &'static str, pub matrix: bool, pub exposure: Option<f64>, pub packing: u16, pub inside: Option<Vec<u8>> }
impl Default for Dng { fn default() -> Self { Dng { width: 64, height: 48, orientation: 1, make: "Made up", matrix: true, exposure: None, packing: 1, inside: None } } }
impl Dng {
    /// Written byte by byte: a red, green, green, blue sensor of which each
    /// place saw what `of` says, in linear sRGB. `data` is how many of its
    /// lines are in the file
    pub fn file(&self, data: u32, of: impl Fn(u32, u32) -> [f64; 3]) -> Vec<u8> {
        let ratio = |v: &[f64]| v.iter().flat_map(|v| [((v * 10000.0).round() as i32).to_le_bytes(), 10000i32.to_le_bytes()].concat()).collect::<Vec<u8>>();
        let short = |v: &[u16]| v.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<u8>>();
        let long = |v: u32| v.to_le_bytes().to_vec();
        let text = |s: &str| [s.as_bytes(), b"\0"].concat();
        // XYZ of D65 to linear sRGB (IEC 61966-2-1), then to the sensor
        let to_srgb = [[3.2406, -1.5372, -0.4986], [-0.9689, 1.8758, 0.0415], [0.0557, -0.2040, 1.0570]];
        let matrix: Vec<f64> = (0..9).map(|i| to_srgb[i / 3][i % 3] * SENSOR[i / 3]).collect();
        let bytes = self.width.saturating_mul(self.height).saturating_mul(2);
        let mut tags: Vec<(u16, u16, u32, Vec<u8>)> = vec![
            (254, 4, 1, long(0)), (256, 4, 1, long(self.width)), (257, 4, 1, long(self.height)), (258, 3, 1, short(&[16])), (259, 3, 1, short(&[self.packing])), (262, 3, 1, short(&[32803])),
            (271, 2, self.make.len() as u32 + 1, text(self.make)), (272, 2, 7, text("Camera")), (273, 4, 1, long(0)), (274, 3, 1, short(&[self.orientation])), (277, 3, 1, short(&[1])), (278, 4, 1, long(self.height)), (279, 4, 1, long(bytes)),
            (33421, 3, 2, short(&[2, 2])), (33422, 1, 4, vec![0, 1, 1, 2]), (50706, 1, 4, vec![1, 4, 0, 0]), (50708, 2, 7, text("Camera")), (50714, 3, 1, short(&[LEVELS.0])), (50717, 3, 1, short(&[LEVELS.1])),
        ];
        if self.matrix { tags.push((50721, 10, 9, ratio(&matrix))); }
        tags.push((50728, 5, 3, ratio(&SENSOR)));
        if let Some(e) = self.exposure { tags.push((50730, 10, 1, ratio(&[e]))); }
        if self.matrix { tags.push((50778, 3, 1, short(&[21]))); }
        if let Some(j) = &self.inside { tags.push((330, 4, 1, long(0))); tags.sort_by_key(|t| t.0); assert!(!j.is_empty()); }
        let end = 8 + 2 + tags.len() * 12 + 4;
        let (mut ifd, mut more) = ((tags.len() as u16).to_le_bytes().to_vec(), Vec::new());
        let (mut strip, mut sub) = (0, 0);
        for (tag, kind, count, v) in &tags {
            ifd.extend(tag.to_le_bytes()); ifd.extend(kind.to_le_bytes()); ifd.extend(count.to_le_bytes());
            if *tag == 273 { strip = ifd.len(); }
            if *tag == 330 { sub = ifd.len(); }
            if v.len() <= 4 { let mut v = v.clone(); v.resize(4, 0); ifd.extend(v); } else { ifd.extend(((end + more.len()) as u32).to_le_bytes()); more.extend(v); more.resize(more.len().next_multiple_of(2), 0); }
        }
        ifd.extend([0; 4]);
        let mut b = [b"II*\0\x08\0\0\0".to_vec(), ifd, more].concat();
        if let Some(j) = &self.inside {
            let at = b.len() as u32;
            b[8 + sub..][..4].copy_from_slice(&at.to_le_bytes());
            b.extend(3u16.to_le_bytes());
            for (tag, kind, v) in [(259u16, 3u16, 6u32), (513, 4, at + 42), (514, 4, j.len() as u32)] { b.extend(tag.to_le_bytes()); b.extend(kind.to_le_bytes()); b.extend(1u32.to_le_bytes()); b.extend(v.to_le_bytes()); }
            b.extend([0; 4]);
            b.extend(j);
            b.resize(b.len().next_multiple_of(2), 0);
        }
        let at = b.len() as u32;
        b[8 + strip..][..4].copy_from_slice(&at.to_le_bytes());
        for y in 0..data { for x in 0..self.width {
            let i = (x % 2 + y % 2) as usize;
            let v = of(x, y)[i] * SENSOR[i] * f64::from(LEVELS.1 - LEVELS.0) + f64::from(LEVELS.0);
            b.extend((v.round().clamp(0.0, f64::from(LEVELS.1)) as u16).to_le_bytes());
        } }
        b
    }
}

/// A TIFF of one strip: its tags (number, kind, values), and its data
#[allow(dead_code)]
pub fn tiff(tags: &[(u16, u16, Vec<u32>)], data: &[u8]) -> Vec<u8> {
    let size = |kind: u16| if kind == 3 { 2 } else if kind == 1 { 1 } else { 4 };
    let mut all = tags.to_vec();
    all.extend([(273, 4, vec![8]), (279, 4, vec![data.len() as u32])]);
    all.sort_by_key(|t| t.0);
    let first = (8 + data.len()).next_multiple_of(2);
    let mut beyond = first + 2 + all.len() * 12 + 4;
    let mut out = [&b"II*\0"[..], &(first as u32).to_le_bytes(), data].concat();
    out.resize(first, 0);
    out.extend((all.len() as u16).to_le_bytes());
    let mut rest = Vec::new();
    for (tag, kind, values) in &all {
        let mut v: Vec<u8> = values.iter().flat_map(|v| v.to_le_bytes()[..size(*kind)].to_vec()).collect();
        out.extend(tag.to_le_bytes());
        out.extend(kind.to_le_bytes());
        out.extend((values.len() as u32).to_le_bytes());
        if v.len() <= 4 { v.resize(4, 0); out.extend(v); } else { out.extend((beyond as u32).to_le_bytes()); beyond += v.len(); rest.extend(v); }
    }
    out.extend([0; 4]);
    out.extend(rest);
    out
}
/// A TIFF's tags for its size, bits, colours and numbers a pixel
#[allow(dead_code)]
pub fn sized(w: u32, h: u32, bits: u32, photometric: u32, n: u32) -> Vec<(u16, u16, Vec<u32>)> {
    vec![(256, 4, vec![w]), (257, 4, vec![h]), (258, 3, vec![bits; n as usize]), (259, 3, vec![1]), (262, 3, vec![photometric]), (277, 3, vec![n]), (278, 4, vec![h])]
}

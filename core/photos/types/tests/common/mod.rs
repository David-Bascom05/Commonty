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

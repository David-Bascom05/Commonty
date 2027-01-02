//! A photo's file opened. What a hostile file can do is bounded here: how
//! large a picture it may name (`MOST_PIXELS`) is asked before a byte of it is
//! decoded, the decoder's own memory has a limit, and a decoder that panics
//! says the file cannot be read, and nothing else (`guarded`).
use crate::profile::{self, Reading, Said, Space};
use crate::{by_rows, Light, MOST_PIXELS};
use commonty_photos_core::{exif, kept::{self, Kind}, raw};
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader};
use std::io::Cursor;

/// The file's own numbers, three a pixel
pub(crate) enum Samples { Eight(Vec<u8>), Sixteen(Vec<u16>) }

/// A photo opened: its pixels as they are in the file, and how they are read
/// as light. All sizes and places are of the photo upright.
pub struct Photo {
    // as stored, before it is turned
    width: u32,
    height: u32,
    orientation: u16,
    samples: Samples,
    reading: Reading,
    // each of the file's levels as light, a channel after the other, where
    // the reading is by curves
    levels: Vec<f32>,
    srgb: bool,
    said: Said,
    // (`camera`)
    pub(crate) camera: Option<Vec<f32>>,
}

// whatever a library does with a hostile file, the file is what is refused
pub(crate) fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|_| Err("a file that cannot be read".into()))
}

/// A photo's file opened, or why this device cannot: JPEG, PNG, WebP, the
/// first picture of a GIF or a TIFF, JPEG XL, AVIF, HEIC where the system
/// decodes it, and a camera's raw file
/// developed. See-through parts are laid on white.
pub fn open(file: &[u8]) -> Result<Photo, String> {
    let format = match kept::sniff(file) {
        Kind::Jpeg => ImageFormat::Jpeg,
        Kind::Png => ImageFormat::Png,
        Kind::Webp => ImageFormat::WebP,
        Kind::Gif => ImageFormat::Gif,
        Kind::Tiff => return guarded(|| crate::tiff::decoded(file)),
        Kind::Avif => return guarded(|| crate::avif::decoded(file)),
        Kind::Heic => return guarded(|| crate::heic::decoded(file)),
        Kind::Jxl => return guarded(|| crate::jxl::decoded(file)),
        k if raw::is_raw(k) => return crate::raw::developed(file, k),
        _ => return Err("not a picture this device draws".into()),
    };
    guarded(|| decoded(file, format))
}

/// The same, and where a raw file's own data cannot be developed, the picture
/// the camera put inside it, with why: whoever shows it says which it is.
pub fn open_or_inside(file: &[u8]) -> Result<(Photo, Option<String>), String> {
    match open(file) {
        Ok(p) => Ok((p, None)),
        Err(why) if raw::is_raw(kept::sniff(file)) => crate::raw::inside(file).map(|p| (p, Some(why))),
        Err(why) => Err(why),
    }
}

/// Whether a raw file can be developed here, or why not. Less work than `open`
pub fn can_develop(file: &[u8]) -> Result<(), String> { crate::raw::readable(file, kept::sniff(file)) }

/// The picture a camera put inside its raw file
pub fn open_inside(file: &[u8]) -> Result<Photo, String> { crate::raw::inside(file) }

fn decoded(file: &[u8], format: ImageFormat) -> Result<Photo, String> {
    let reader = || {
        let mut r = ImageReader::with_format(Cursor::new(file), format);
        let mut limits = image::Limits::default();
        // four channels of 16 bits
        limits.max_alloc = Some(MOST_PIXELS * 8);
        r.limits(limits);
        r
    };
    let (width, height) = reader().into_dimensions().map_err(|e| e.to_string())?;
    if width == 0 || height == 0 { return Err("an empty picture".into()); }
    if u64::from(width) * u64::from(height) > MOST_PIXELS { return Err("a picture too large to show".into()); }
    let mut decoder = reader().into_decoder().map_err(|e| e.to_string())?;
    let icc = decoder.icc_profile().ok().flatten();
    let img = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    let grey = !img.color().has_color();
    let png = if format == ImageFormat::Png { png_says(file) } else { None };
    let read = match (png, icc) {
        // a PNG's cICP goes before its profile, and its gamma after
        (Some(Png::Codes(p, t)), _) => Some(Reading::of_codes(p, t)),
        (_, Some(icc)) => Some(Reading::of_icc(&icc, grey)),
        (Some(Png::Gamma(power, xy)), None) => Some(Reading::of_gamma(power, xy)),
        (None, None) => None,
    };
    let (said, reading) = match read {
        None => (Said::Nothing, Reading::of_space(Space::Srgb)),
        Some(None) => (Said::Unreadable, Reading::of_space(Space::Srgb)),
        Some(Some(r)) => (Said::Profile, r),
    };
    let orientation = exif::read(file).orientation.unwrap_or(1);
    Ok(Photo::new((width, height), orientation, samples(img), reading, said))
}

// three channels, laid on white where it is see-through
fn samples(img: DynamicImage) -> Samples {
    let deep = img.color().bytes_per_pixel() / img.color().channel_count() > 1;
    let clear = img.color().has_alpha();
    if deep {
        if !clear { return Samples::Sixteen(img.into_rgb16().into_raw()); }
        let on = |v: u16, a: u16| ((u32::from(v) * u32::from(a) + 65535 * (65535 - u32::from(a)) + 32767) / 65535) as u16;
        Samples::Sixteen(img.into_rgba16().pixels().flat_map(|p| [0, 1, 2].map(|i| on(p.0[i], p.0[3]))).collect())
    } else {
        if !clear { return Samples::Eight(img.into_rgb8().into_raw()); }
        let on = |v: u8, a: u8| ((u32::from(v) * u32::from(a) + 255 * (255 - u32::from(a)) + 127) / 255) as u8;
        Samples::Eight(img.into_rgba8().pixels().flat_map(|p| [0, 1, 2].map(|i| on(p.0[i], p.0[3]))).collect())
    }
}

// what a PNG says of its colours in chunks of its own
enum Png { Codes(u8, u8), Gamma(f64, [[f64; 2]; 4]) }

fn png_says(file: &[u8]) -> Option<Png> {
    let reader = png::Decoder::new(Cursor::new(file)).read_info().ok()?;
    let info = reader.info();
    if let Some(c) = info.coding_independent_code_points { return Some(Png::Codes(c.color_primaries, c.transfer_function)); }
    if info.srgb.is_some() { return None; }
    let power = 1.0 / f64::from(info.gama_chunk?.into_value());
    const SRGB: [[f64; 2]; 4] = [[0.3127, 0.3290], [0.64, 0.33], [0.30, 0.60], [0.15, 0.06]];
    let xy = info.chrm_chunk.map_or(SRGB, |c| [c.white, c.red, c.green, c.blue].map(|(x, y)| [f64::from(x.into_value()), f64::from(y.into_value())]));
    // what programs write for sRGB when they mean it
    let plain = (power - 2.2).abs() < 0.01 && xy.iter().flatten().zip(SRGB.iter().flatten()).all(|(a, b)| (a - b).abs() < 0.002);
    (!plain).then_some(Png::Gamma(power, xy))
}

impl Photo {
    pub(crate) fn new((width, height): (u32, u32), orientation: u16, samples: Samples, reading: Reading, said: Said) -> Photo {
        let levels = match (&reading, &samples) {
            (Reading::Curves { curve, .. }, s) => {
                let n = if matches!(s, Samples::Eight(_)) { 256 } else { 65536 };
                (0..3).flat_map(|i| (0..n).map(move |v| (i, v as f32 / (n - 1) as f32))).map(|(i, v)| curve(i, v)).collect()
            }
            _ => Vec::new(),
        };
        let srgb = matches!(samples, Samples::Eight(_)) && reading.is_srgb();
        Photo { width, height, orientation, samples, reading, levels, srgb, said, camera: None }
    }

    /// Width and height, upright
    pub fn size(&self) -> (u32, u32) { if (5..=8).contains(&self.orientation) { (self.height, self.width) } else { (self.width, self.height) } }

    /// Turned upright by another orientation than the file's own (EXIF's, 1
    /// to 8): a raw file's, for the picture inside it
    pub fn turned(mut self, orientation: u16) -> Photo {
        self.orientation = orientation;
        self
    }

    // all its light times as much
    pub(crate) fn brighter(&mut self, much: f32) { for v in &mut self.levels { *v *= much; } }

    // how bright some 20,000 pixels spread over it are, the darkest first
    pub(crate) fn brightness(&self) -> Vec<f32> {
        let (w, h) = self.size();
        let (across, down) = (w.min(160), h.min(128));
        let mut out = Vec::with_capacity(across as usize * down as usize);
        let mut p = [0f32; 3];
        let at = |n: u32, of: u32, all: u32| ((u64::from(n) * 2 + 1) * u64::from(all) / (u64::from(of) * 2)) as u32;
        for y in 0..down {
            for x in 0..across {
                self.lit(at(x, across, w), at(y, down, h), &mut p);
                out.push((0..3).map(|i| p[i] * crate::LUMINANCE[i]).sum());
            }
        }
        out.sort_by(f32::total_cmp);
        out
    }

    /// Of a raw file developed: how bright the pixels of its camera's own
    /// picture are, some 20,000 spread over it, the darkest first
    pub fn camera(&self) -> Option<&[f32]> { self.camera.as_deref() }

    /// What the file says of its colours
    pub fn said(&self) -> Said { self.said }

    /// Whether its numbers are a screen's own (sRGB, 8 bits), so that `srgb`
    /// gives all there is
    pub fn is_screens(&self) -> bool { self.srgb }

    /// The narrowest space that holds the file's colours: what its copy is
    /// written in
    pub fn space(&self) -> Space { self.reading.space() }

    // where the upright row `y` begins in the file's pixels, and the step
    // from one of its pixels to the next
    fn line(&self, y: u32) -> (isize, isize) {
        let (w, h, y) = (self.width as isize, self.height as isize, y as isize);
        match self.orientation {
            2 => (y * w + w - 1, -1),
            3 => ((h - 1 - y) * w + w - 1, -1),
            4 => ((h - 1 - y) * w, 1),
            5 => (y, w),
            6 => ((h - 1) * w + y, -w),
            7 => ((h - 1) * w + w - 1 - y, -w),
            8 => (w - 1 - y, w),
            _ => (y * w, 1),
        }
    }

    // `out.len() / 3` pixels of the upright row `y` from `x` on, as light
    fn lit(&self, x: u32, y: u32, out: &mut [f32]) {
        let (first, step) = self.line(y);
        let at = |i: usize| (first + (x as isize + i as isize) * step) as usize * 3;
        if let Reading::Curves { matrix, hlg, .. } = &self.reading {
            let n = self.levels.len() / 3;
            let (r, rest) = self.levels.split_at(n);
            let (g, b) = rest.split_at(n);
            for (i, o) in out.chunks_exact_mut(3).enumerate() {
                let p = at(i);
                let v = match &self.samples {
                    Samples::Eight(s) => [r[usize::from(s[p])], g[usize::from(s[p + 1])], b[usize::from(s[p + 2])]],
                    Samples::Sixteen(s) => [r[usize::from(s[p])], g[usize::from(s[p + 1])], b[usize::from(s[p + 2])]],
                };
                o.copy_from_slice(&profile::lit(matrix, *hlg, v));
            }
            return;
        }
        let mut from = vec![0f32; out.len()];
        for (i, f) in from.chunks_exact_mut(3).enumerate() {
            let p = at(i);
            for (k, v) in f.iter_mut().enumerate() {
                *v = match &self.samples { Samples::Eight(s) => f32::from(s[p + k]) / 255.0, Samples::Sixteen(s) => f32::from(s[p + k]) / 65535.0 };
            }
        }
        self.reading.row(&from, out);
    }

    /// The whole photo as light: 12 bytes a pixel. `part` and `fitted` take
    /// less
    pub fn light(&self) -> Light {
        let (w, h) = self.size();
        self.part(0, 0, w, h)
    }

    /// A part of it, cut to what is in the photo
    pub fn part(&self, x: u32, y: u32, width: u32, height: u32) -> Light {
        let (w, h) = self.size();
        let (x, y) = (x.min(w), y.min(h));
        let (width, height) = (width.min(w - x), height.min(h - y));
        let mut pixels = vec![0f32; width as usize * height as usize * 3];
        by_rows(&mut pixels, width as usize * 3, |r, line| self.lit(x, y + r, line));
        Light { width, height, pixels }
    }

    /// The whole photo no larger than `side` either way: each pixel the
    /// average of the light in its place, so fine detail keeps its brightness
    pub fn fitted(&self, side: u32) -> Light {
        let (w, h) = self.size();
        let scale = f64::from(side.max(1)) / f64::from(w.max(h));
        if scale >= 1.0 { return self.light(); }
        let to = |n: u32| ((f64::from(n) * scale).round() as u32).max(1);
        let (width, height) = (to(w), to(h));
        let (kx, ky) = (f64::from(w) / f64::from(width), f64::from(h) / f64::from(height));
        // the pixels under the `n`th place, and how much of each
        let under = |n: u32, k: f64, most: u32| {
            let (a, b) = (f64::from(n) * k, (f64::from(n + 1) * k).min(f64::from(most)));
            (a as u32..(b.ceil() as u32).min(most)).map(move |i| (i, (b.min(f64::from(i + 1)) - a.max(f64::from(i))) as f32)).filter(|p| p.1 > 0.0)
        };
        let columns: Vec<Vec<(u32, f32)>> = (0..width).map(|x| under(x, kx, w).collect()).collect();
        let mut pixels = vec![0f32; width as usize * height as usize * 3];
        let all = (kx * ky) as f32;
        by_rows(&mut pixels, width as usize * 3, |row, out| {
            let mut line = vec![0f32; w as usize * 3];
            for (y, much) in under(row, ky, h) {
                self.lit(0, y, &mut line);
                for (o, c) in out.chunks_exact_mut(3).zip(&columns) {
                    for &(x, part) in c {
                        for i in 0..3 { o[i] += line[x as usize * 3 + i] * part * much / all; }
                    }
                }
            }
        });
        Light { width, height, pixels }
    }

    /// The whole photo in sRGB, three bytes a pixel: for what is shown where
    /// nobody reads a profile. A file that is sRGB keeps its exact numbers.
    pub fn srgb(&self) -> Vec<u8> {
        let (w, h) = self.size();
        let mut out = vec![0u8; w as usize * h as usize * 3];
        let coder = crate::write::Coder::new(Space::Srgb);
        by_rows(&mut out, w as usize * 3, |y, line| {
            if let (true, Samples::Eight(s)) = (self.srgb, &self.samples) {
                let (first, step) = self.line(y);
                for (x, o) in line.chunks_exact_mut(3).enumerate() {
                    let p = (first + x as isize * step) as usize * 3;
                    o.copy_from_slice(&s[p..p + 3]);
                }
                return;
            }
            let mut light = vec![0f32; line.len()];
            self.lit(0, y, &mut light);
            coder.eight(&light, line);
        });
        out
    }
}

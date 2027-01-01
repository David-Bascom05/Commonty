//! How much brighter each place of a photo is on a screen that can show it
//! (photos.md, Pixel phones): a small second picture at the end of a JPEG,
//! called Ultra HDR. Android's files say how it is read in XMP (Google's
//! "Ultra HDR Image Format"), others in ISO 21496-1's own bytes, and what is
//! written here says both. Read is what both forms have in common; the order
//! of ISO's numbers is as libultrahdr writes them.
//!
//! It is a file in the file, as hostile as the first: a size of its own is
//! asked before it is decoded, and numbers that are none, or past what a
//! screen could ever show, make it no HDR photo and nothing worse.
use crate::open::guarded;
use crate::profile::{apply, back, Space};
use crate::Light;
use commonty_photos_core::kept::{sniff, Kind};
use image::{metadata::Orientation, DynamicImage, ImageFormat, ImageReader};
use std::io::Cursor;

// a phone's is a quarter of its photo on each side
pub(crate) const MOST: u64 = 50_000_000;
// how much brighter, in stops: 1,000 times
const STOPS: f32 = 10.0;
// added to both sides before they are divided, so that black has an answer
const LEAST: f32 = 1.0 / 64.0;

const XMP: &[u8] = b"http://ns.adobe.com/xap/1.0/\0";
const ISO: &[u8] = b"urn:iso:std:iso:ts:21496:-1\0";

/// The brighter part of a photo, upright as the photo is
#[derive(Clone, Debug, PartialEq)]
pub struct Gain {
    pub width: u32,
    pub height: u32,
    /// How many stops brighter: red, green and blue a place, in the photo's own colours
    pub stops: Vec<[f32; 3]>,
    /// How much brighter than white a screen is where this begins to show,
    /// and where it shows in full, in stops
    pub room: (f32, f32),
    // what is added before, and taken off after
    add: [f32; 3],
    take: [f32; 3],
    space: Space,
}

/// The HDR part of a photo's file, where it has one that can be read
pub fn gain(file: &[u8]) -> Option<Gain> {
    if sniff(file) == Kind::Heic { return guarded(|| crate::apple::heic(file).ok_or_else(String::new)).ok(); }
    let (first, rest) = parts(file)?;
    let space = first.icc();
    let orientation = commonty_photos_core::exif::read(file).orientation.unwrap_or(1);
    rest.iter().find_map(|p| {
        let Some(how) = p.says(XMP).find_map(xmp).or_else(|| p.says(ISO).find_map(iso)) else {
            if !p.says(XMP).any(crate::apple::says) { return None; }
            let room = crate::apple::room(file)?;
            let levels = || [0, 1, 2].map(|_| (0..256).map(|v| crate::apple::stops(v as f32 / 255.0, room)).collect());
            return guarded(|| decoded(p.bytes, levels(), orientation).map(|(size, stops)| Gain::new(size, stops, room)).ok_or_else(String::new)).ok();
        };
        let how = how.checked()?;
        guarded(|| decoded(p.bytes, how.levels(), orientation).map(|((width, height), stops)| Gain { width, height, stops, room: how.room, add: how.add, take: how.take, space }).ok_or_else(String::new)).ok()
    })
}

// a second picture's size, and what each of its places says
type Places = ((u32, u32), Vec<[f32; 3]>);

// it, upright
fn decoded(jpeg: &[u8], levels: [Vec<f32>; 3], orientation: u16) -> Option<Places> {
    let (w, h) = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg).into_dimensions().ok()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > MOST { return None; }
    let mut reader = ImageReader::with_format(Cursor::new(jpeg), ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MOST * 4);
    reader.limits(limits);
    let mut img: DynamicImage = reader.decode().ok()?;
    img.apply_orientation(Orientation::from_exif(orientation as u8).unwrap_or(Orientation::NoTransforms));
    let img = img.into_rgb8();
    let stops = img.pixels().map(|p| [0, 1, 2].map(|i| levels[i][usize::from(p.0[i])])).collect();
    Some((img.dimensions(), stops))
}

impl Gain {
    // so many times brighter a place, alike in every colour
    pub(crate) fn new((width, height): (u32, u32), stops: Vec<[f32; 3]>, room: f32) -> Gain {
        Gain { width, height, stops, room: (0.0, room), add: [0.0; 3], take: [0.0; 3], space: Space::Srgb }
    }

    /// The same photo with its brighter part: `light` is the whole of it, of any size
    pub fn lit(&self, light: &Light) -> Light {
        let (to, from) = (self.space.light_to_own(), back(&self.space.light_to_own()));
        let mut out = light.clone();
        let (kx, ky) = (self.width as f32 / light.width.max(1) as f32, self.height as f32 / light.height.max(1) as f32);
        crate::by_rows(&mut out.pixels, light.width as usize * 3, |y, row| {
            for (x, p) in row.chunks_exact_mut(3).enumerate() {
                let g = self.at((x as f32 + 0.5) * kx - 0.5, (y as f32 + 0.5) * ky - 0.5);
                let own = apply(&to, [p[0], p[1], p[2]]);
                p.copy_from_slice(&apply(&from, [0, 1, 2].map(|i| (own[i] + self.add[i]) * g[i].exp2() - self.take[i])));
            }
        });
        out
    }

    // between the four places round it
    fn at(&self, x: f32, y: f32) -> [f32; 3] {
        let (w, h) = (self.width as usize - 1, self.height as usize - 1);
        let (x, y) = (x.clamp(0.0, w as f32), y.clamp(0.0, h as f32));
        let (x0, y0) = (x as usize, y as usize);
        let (x1, y1) = ((x0 + 1).min(w), (y0 + 1).min(h));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let p = |x: usize, y: usize| self.stops[y * self.width as usize + x];
        let (a, b, c, d) = (p(x0, y0), p(x1, y0), p(x0, y1), p(x1, y1));
        [0, 1, 2].map(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
    }

    /// What makes `plain` into `bright`, two pictures of one size, to be
    /// written beside `plain` in `space`. Grey where this one is: a colour for
    /// each place only where the photo had it.
    pub fn between(&self, plain: &Light, bright: &Light, space: Space) -> Gain {
        let own = space.light_to_own();
        let grey = self.stops.iter().all(|s| s[0] == s[1] && s[1] == s[2]);
        let stops = plain.pixels.chunks_exact(3).zip(bright.pixels.chunks_exact(3)).map(|(a, b)| {
            let stops = |a: f32, b: f32| { let s = ((b.max(0.0) + LEAST) / (a.max(0.0) + LEAST)).log2(); if s.is_finite() { s.clamp(-STOPS, STOPS) } else { 0.0 } };
            if grey {
                let y = |p: &[f32]| (0..3).map(|i| p[i] * crate::LUMINANCE[i]).sum::<f32>();
                return [stops(y(a), y(b)); 3];
            }
            let (a, b) = (apply(&own, [a[0], a[1], a[2]]), apply(&own, [b[0], b[1], b[2]]));
            [0, 1, 2].map(|i| stops(a[i], b[i]))
        }).collect();
        Gain { width: plain.width, height: plain.height, stops, room: self.room, add: [LEAST; 3], take: [LEAST; 3], space }
    }

    /// The same of another picture: its places framed, turned or hidden as
    /// the photo's were
    pub fn with(&self, width: u32, height: u32, stops: Vec<[f32; 3]>) -> Gain { Gain { width, height, stops, ..self.clone() } }

    /// Of light brighter than white, for a picture that is cut at white: a
    /// photo in a format that holds such light itself. None where it has none.
    pub fn of(light: &Light) -> Option<Gain> {
        // (a hair past white is how a format rounds)
        let own = Space::Srgb.light_to_own();
        let stops: Vec<[f32; 3]> = light.pixels.chunks_exact(3).map(|p| {
            let bright = (0..3).map(|i| p[i] * crate::LUMINANCE[i]).sum::<f32>();
            let cut = apply(&back(&own), apply(&own, [p[0], p[1], p[2]]).map(|v| v.clamp(0.0, 1.0)));
            let cut = (0..3).map(|i| cut[i] * crate::LUMINANCE[i]).sum::<f32>();
            let s = ((bright.max(0.0) + LEAST) / (cut + LEAST)).log2();
            [if s.is_finite() { s.clamp(0.0, STOPS) } else { 0.0 }; 3]
        }).collect();
        let most = stops.iter().map(|s| s[0]).fold(0.0, f32::max);
        (most > 0.1).then_some(Gain { width: light.width, height: light.height, stops, room: (0.0, most), add: [LEAST; 3], take: [LEAST; 3], space: Space::Srgb })
    }

    /// A part of it, in fractions of the photo, `width` by `height` large
    pub fn part(&self, (x, y, w, h): (f32, f32, f32, f32), width: u32, height: u32) -> Gain {
        let (width, height) = (width.max(1), height.max(1));
        let place = |n: u32, of: u32, from: f32, part: f32, all: u32| (from + (n as f32 + 0.5) / of as f32 * part) * all as f32 - 0.5;
        let stops = (0..height).flat_map(|r| (0..width).map(move |c| (c, r))).map(|(c, r)| self.at(place(c, width, x, w, self.width), place(r, height, y, h, self.height))).collect();
        self.with(width, height, stops)
    }

    /// The whole of it, no larger than `side` either way
    pub fn small(&self, side: u32) -> Gain {
        let most = self.width.max(self.height);
        if most <= side { return self.clone(); }
        let to = |n: u32| (u64::from(n) * u64::from(side) / u64::from(most)).max(1) as u32;
        self.part((0.0, 0.0, 1.0, 1.0), to(self.width), to(self.height))
    }

    /// The JPEG with this beside it. One that says nothing is left out.
    pub fn beside(&self, jpeg: &[u8]) -> Result<Vec<u8>, String> {
        let bad = || String::from("no such picture");
        let (Ok(w), Ok(h)) = (u16::try_from(self.width), u16::try_from(self.height)) else { return Err(bad()) };
        if self.stops.len() != usize::from(w) * usize::from(h) { return Err(bad()); }
        let all = || self.stops.iter().flatten().copied().filter(|v| v.is_finite());
        // none is always among them
        let (min, max) = (all().fold(0f32, f32::min).max(-STOPS), all().fold(0f32, f32::max).min(STOPS));
        if max - min < 0.01 { return Ok(jpeg.to_vec()); }
        let how = How { min: [min; 3], max: [max; 3], gamma: [1.0; 3], add: self.add, take: self.take, room: self.room };
        let level = |v: f32| ((v - min) / (max - min) * 255.0 + 0.5) as u8;
        let grey = self.stops.iter().all(|s| s[0] == s[1] && s[1] == s[2]);
        let (numbers, colours): (Vec<u8>, _) = if grey { (self.stops.iter().map(|s| level(s[0])).collect(), jpeg_encoder::ColorType::Luma) }
            else { (self.stops.iter().flatten().map(|v| level(*v)).collect(), jpeg_encoder::ColorType::Rgb) };
        let mut small = Vec::new();
        let mut e = jpeg_encoder::Encoder::new(&mut small, 92);
        e.add_app_segment(1, [XMP, how.as_xmp().as_bytes()].concat()).map_err(|e| e.to_string())?;
        e.add_app_segment(2, [ISO, &how.as_iso()].concat()).map_err(|e| e.to_string())?;
        e.encode(&numbers, w, h, colours).map_err(|e| e.to_string())?;
        joined(jpeg, &small).ok_or_else(bad)
    }
}

/// A picture made smaller, `whole` of it, with the second picture of the one
/// it was made from, as that is: no place of it is read
pub fn carried(from: &[u8], whole: Vec<u8>) -> Vec<u8> {
    let second = parts(from).and_then(|(_, rest)| rest.iter().find(|p| p.says(XMP).find_map(xmp).or_else(|| p.says(ISO).find_map(iso)).and_then(How::checked).is_some()).map(|p| p.bytes));
    second.and_then(|s| joined(&whole, s)).unwrap_or(whole)
}

// a JPEG, and a second after it that the first says of
fn joined(jpeg: &[u8], small: &[u8]) -> Option<Vec<u8>> {
    let first = parts(jpeg)?.0;
    let jpeg = first.bytes;
    // after JFIF's own part, which comes first
    let at = first.says(b"JFIF\0").next().map_or(2, |s| s.as_ptr() as usize - jpeg.as_ptr() as usize + s.len());
    let segment = |app: u8, name: &[u8], rest: &[u8]| [&[0xff, 0xe0 + app][..], &((name.len() + rest.len() + 2) as u16).to_be_bytes(), name, rest].concat();
    let before = [segment(1, XMP, directory(small.len()).as_bytes()), segment(2, ISO, &[0; 4])].concat();
    // where the second begins is counted from the list's own first byte,
    // four after its name begins
    const LIST: usize = 82;
    let total = jpeg.len() + before.len() + 4 + 4 + LIST;
    let begins = at + before.len() + 4 + 4;
    let list = segment(2, b"MPF\0", &pictures(total as u32, small.len() as u32, (total - begins) as u32));
    debug_assert_eq!(list.len(), 8 + LIST);
    Some([&jpeg[..at], &before, &list, &jpeg[at..], small].concat())
}

/// How a second picture is read: its levels as stops, and what is added
struct How { min: [f32; 3], max: [f32; 3], gamma: [f32; 3], add: [f32; 3], take: [f32; 3], room: (f32, f32) }

impl How {
    fn levels(&self) -> [Vec<f32>; 3] {
        [0, 1, 2].map(|i| (0..256).map(|v| {
            let v = (v as f32 / 255.0).powf(1.0 / self.gamma[i]);
            self.min[i] + (self.max[i] - self.min[i]) * v
        }).collect())
    }

    fn checked(self) -> Option<How> {
        let fits = |v: &[f32; 3], a: f32, b: f32| v.iter().all(|v| (a..=b).contains(v));
        let ok = fits(&self.min, -STOPS, STOPS) && fits(&self.max, -STOPS, STOPS) && (0..3).all(|i| self.min[i] <= self.max[i])
            && fits(&self.gamma, 0.01, 100.0) && fits(&self.add, 0.0, 1.0) && fits(&self.take, 0.0, 1.0)
            && (0.0..=STOPS).contains(&self.room.0) && (0.0..=STOPS).contains(&self.room.1) && self.room.0 < self.room.1;
        ok.then_some(self)
    }

    fn as_xmp(&self) -> String {
        format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\" \
            hdrgm:GainMapMin=\"{}\" hdrgm:GainMapMax=\"{}\" hdrgm:Gamma=\"{}\" hdrgm:OffsetSDR=\"{}\" hdrgm:OffsetHDR=\"{}\" hdrgm:HDRCapacityMin=\"{}\" hdrgm:HDRCapacityMax=\"{}\" hdrgm:BaseRenditionIsHDR=\"False\"/></rdf:RDF></x:xmpmeta>",
            self.min[0], self.max[0], self.gamma[0], self.add[0], self.take[0], self.room.0, self.room.1)
    }

    // one channel, and its colours the photo's own
    fn as_iso(&self) -> Vec<u8> {
        const OF: u32 = 1 << 20;
        let n = |v: f32| (f64::from(v) * f64::from(OF)).round() as i32;
        let mut out = vec![0, 0, 0, 0, 0x40];
        for v in [self.room.0, self.room.1, self.min[0], self.max[0], self.gamma[0], self.add[0], self.take[0]] {
            out.extend(n(v).to_be_bytes());
            out.extend(OF.to_be_bytes());
        }
        out
    }
}

fn iso(b: &[u8]) -> Option<How> {
    // a version this was written for, and how the numbers are laid out
    if b.get(..2)? != [0, 0] { return None; }
    let flags = *b.get(4)?;
    // the other way round: the first picture is the brighter one
    if flags & 4 != 0 { return None; }
    let mut words = b[5..].chunks_exact(4).map(|w| u32::from_be_bytes([w[0], w[1], w[2], w[3]]));
    let of = if flags & 8 != 0 { Some(words.next()?) } else { None };
    let mut next = |signed: bool| {
        let n = words.next()?;
        let d = match of { Some(d) => d, None => words.next()? };
        let n = if signed { f64::from(n as i32) } else { f64::from(n) };
        (d != 0).then(|| (n / f64::from(d)) as f32)
    };
    let room = (next(false)?, next(false)?);
    let mut all = [[0f32; 3]; 5];
    let channels = if flags & 0x80 != 0 { 3 } else { 1 };
    for c in 0..channels {
        for (v, signed) in all.iter_mut().zip([true, true, false, true, true]) { v[c] = next(signed)?; }
    }
    if channels == 1 { for v in &mut all { *v = [v[0]; 3]; } }
    let [min, max, gamma, add, take] = all;
    Some(How { min, max, gamma, add, take, room })
}

fn xmp(b: &[u8]) -> Option<How> {
    let text = std::str::from_utf8(b).ok()?;
    // the prefix a file gives the names
    let space = text.split("xmlns:").skip(1).find(|t| t.split(['"', '\'']).nth(1) == Some("http://ns.adobe.com/hdr-gain-map/1.0/"))?;
    let prefix = space.split('=').next()?.trim();
    // `name="1"`, or an element with one number, or a list of three
    let said = |name: &str| -> Option<[f32; 3]> {
        let full = format!("{prefix}:{name}");
        let after = text.match_indices(&full).map(|(i, _)| text[i + full.len()..].trim_start()).find(|t| t.starts_with(['=', '>']))?;
        if let Some(t) = after.strip_prefix('=') {
            let t = t.trim_start();
            let v = t.get(1..)?.split(t.chars().next()?).next()?.trim().parse().ok()?;
            return Some([v; 3]);
        }
        let inside = after[1..].split(&format!("</{full}")).next()?;
        let mut numbers = inside.split(['<', '>']).filter_map(|t| t.trim().parse::<f32>().ok());
        let one = numbers.next()?;
        Some(match (numbers.next(), numbers.next()) { (Some(g), Some(b)) => [one, g, b], _ => [one; 3] })
    };
    if text.contains(&format!("{prefix}:BaseRenditionIsHDR=\"True\"")) || text.contains(&format!("<{prefix}:BaseRenditionIsHDR>True")) { return None; }
    Some(How {
        min: said("GainMapMin").unwrap_or([0.0; 3]), max: said("GainMapMax")?, gamma: said("Gamma").unwrap_or([1.0; 3]),
        add: said("OffsetSDR").unwrap_or([LEAST; 3]), take: said("OffsetHDR").unwrap_or([LEAST; 3]),
        room: (said("HDRCapacityMin").map_or(0.0, |v| v[0]), said("HDRCapacityMax")?[0]),
    })
}

// what the first picture says of the second, for readers that look in XMP
fn directory(len: usize) -> String {
    format!("<x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\"><rdf:Description xmlns:Container=\"http://ns.google.com/photos/1.0/container/\" \
        xmlns:Item=\"http://ns.google.com/photos/1.0/container/item/\" xmlns:hdrgm=\"http://ns.adobe.com/hdr-gain-map/1.0/\" hdrgm:Version=\"1.0\"><Container:Directory><rdf:Seq>\
        <rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"Primary\" Item:Mime=\"image/jpeg\"/></rdf:li>\
        <rdf:li rdf:parseType=\"Resource\"><Container:Item Item:Semantic=\"GainMap\" Item:Mime=\"image/jpeg\" Item:Length=\"{len}\"/></rdf:li>\
        </rdf:Seq></Container:Directory></rdf:Description></rdf:RDF></x:xmpmeta>")
}

// the list of a file's pictures (CIPA DC-007, Multi-Picture Format)
fn pictures(first: u32, second: u32, begins: u32) -> Vec<u8> {
    let mut b = b"MM\0*\0\0\0\x08\0\x03".to_vec();
    b.extend(b"\xb0\x00\0\x07\0\0\0\x040100");
    b.extend(b"\xb0\x01\0\x04\0\0\0\x01\0\0\0\x02");
    b.extend(b"\xb0\x02\0\x07\0\0\0\x20\0\0\0\x32\0\0\0\0");
    for (kind, len, at) in [(0x0003_0000u32, first, 0), (0, second, begins)] {
        for v in [kind, len, at, 0] { b.extend(v.to_be_bytes()); }
    }
    b
}

/// One JPEG of a file, and its parts before the picture
struct Part<'a> { bytes: &'a [u8], segments: Vec<(u8, &'a [u8])> }

impl<'a> Part<'a> {
    fn says<'n>(&'n self, name: &'n [u8]) -> impl Iterator<Item = &'a [u8]> + 'n { self.segments.iter().filter_map(move |s| s.1.strip_prefix(name)) }

    // the narrowest space its profile says; sRGB where it says none
    fn icc(&self) -> Space {
        let mut pieces: Vec<(u8, &[u8])> = self.says(b"ICC_PROFILE\0").filter_map(|s| Some((*s.first()?, s.get(2..)?))).collect();
        pieces.sort_by_key(|p| p.0);
        let icc: Vec<u8> = pieces.iter().flat_map(|p| p.1).copied().collect();
        if icc.is_empty() { return Space::Srgb; }
        guarded(|| crate::profile::Reading::of_icc(&icc, false).ok_or_else(String::new)).map_or(Space::Srgb, |r| r.space())
    }
}

// the first picture, and those that follow it: a file says where, in more
// than one way, and programs that change it break that; where they are they
// still begin and end
fn parts(file: &[u8]) -> Option<(Part<'_>, Vec<Part<'_>>)> {
    let first = part(file)?;
    let mut rest = Vec::new();
    let mut left = &file[first.bytes.len()..];
    // a few, whatever the file holds
    while rest.len() < 8 {
        // (some fill up to a round place; a film follows with no JPEG in front)
        let Some(at) = left.iter().take(1 << 16).position(|b| *b == 0xff).filter(|at| left[*at..].starts_with(&[0xff, 0xd8, 0xff])) else { break };
        let Some(p) = part(&left[at..]) else { break };
        left = &left[at + p.bytes.len()..];
        rest.push(p);
    }
    Some((first, rest))
}

// a JPEG from its first byte to its last, as it says itself
fn part(file: &[u8]) -> Option<Part<'_>> {
    if !file.starts_with(&[0xff, 0xd8]) { return None; }
    let (mut at, mut segments) = (2, Vec::new());
    loop {
        // (a marker may have 0xff before it as often as it likes)
        if *file.get(at)? != 0xff { return None; }
        let marker = *file.get(at + 1)?;
        match marker {
            0xff => at += 1,
            0xd9 => return Some(Part { bytes: &file[..at + 2], segments }),
            0x01 | 0xd0..=0xd8 => at += 2,
            0 => return None,
            _ => {
                let len = usize::from(u16::from_be_bytes([*file.get(at + 2)?, *file.get(at + 3)?]));
                let body = file.get(at + 4..(at + 2).checked_add(len)?)?;
                if (0xe0..=0xef).contains(&marker) { segments.push((marker, body)); }
                at += 2 + len;
                // the picture's own data: up to the next marker that is one
                if marker == 0xda {
                    at += file[at..].windows(2).position(|w| w[0] == 0xff && w[1] != 0 && !(0xd0..=0xd7).contains(&w[1]))?;
                }
            }
        }
    }
}

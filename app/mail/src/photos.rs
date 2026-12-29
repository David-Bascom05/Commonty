//! Photos attached to a draft, smaller if the person wants them so: 1024 or
//! 2048 pixels on the long side, turned upright, with their colours and
//! nothing else of what the camera wrote (the place, the time). Where each
//! came from is kept in memory as long as the app is open, so that the choice
//! can be made again; a draft knows only the files it has now
use crate::drafts;
use commonty_app_core::commands::{DraftFile, PhotoSize, PhotoSizes};
use commonty_app_core::message::{self, Attached};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_shared_take::picked::{read_whole, Picked};
use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::{DynamicImage, ImageDecoder, ImageEncoder, Limits};
use std::io::{Cursor, Read};
use std::sync::Arc;

const SMALL: u32 = 1024;
const MEDIUM: u32 = 2048;
/// smaller ones are sent as they are and nothing is asked
const LARGE: u64 = 1_000_000;
/// of a photo read to be made smaller, and drawn
const MOST_READ: u64 = 80 << 20;
const MOST_PIXELS: u64 = 120_000_000;
/// of photos made smaller, kept to be chosen again
const MOST_MADE: usize = 40 << 20;
const MOST_KNOWN: usize = 200;

/// A file to attach: one the person picked, or its bytes where there is no
/// file (the camera's is gone once it is read)
#[derive(Clone)]
pub enum From {
    Picked(Picked),
    #[cfg(any(test, target_os = "android"))]
    Bytes(String, Arc<Vec<u8>>),
}

impl From {
    fn name(&self) -> &str {
        match self {
            From::Picked(p) => &p.name,
            #[cfg(any(test, target_os = "android"))]
            From::Bytes(name, _) => name,
        }
    }
    fn size(&self) -> Option<u64> {
        match self {
            From::Picked(p) => p.size,
            #[cfg(any(test, target_os = "android"))]
            From::Bytes(_, b) => Some(b.len() as u64),
        }
    }
    fn is_photo(&self) -> bool {
        message::mime_for(&message::safe_file_name(self.name())) == "image/jpeg" && self.size().is_none_or(|s| s >= LARGE)
    }
    fn read(&self) -> Result<Arc<Vec<u8>>, String> {
        match self {
            #[cfg(any(test, target_os = "android"))]
            From::Bytes(_, b) => Ok(b.clone()),
            From::Picked(p) => {
                let mut bytes = Vec::new();
                p.open().and_then(|f| f.take(MOST_READ + 1).read_to_end(&mut bytes)).map_err(|e| format!("{}: {e}", p.name))?;
                if bytes.len() as u64 > MOST_READ {
                    return Err(message::TOO_LARGE.into());
                }
                Ok(Arc::new(bytes))
            }
        }
    }
}

#[derive(Clone)]
struct Made {
    small: Arc<Vec<u8>>,
    medium: Arc<Vec<u8>>,
}

#[derive(Clone)]
struct Photo {
    // the draft's file it is now
    id: String,
    from: From,
    full: u64,
    size: PhotoSize,
    made: Option<Made>,
}

#[derive(Default)]
struct Photos {
    known: Vec<Photo>,
    // files no draft needs any more once the one they were in is saved
    left: Vec<DraftFile>,
}

impl OfSitting for Photos {
    const APP: &'static str = "mail";
}

impl Photos {
    fn trim(&mut self) {
        let over = self.known.len().saturating_sub(MOST_KNOWN);
        self.known.drain(..over);
        let mut held = 0;
        for p in self.known.iter_mut().rev() {
            held += p.made.as_ref().map_or(0, |m| m.small.len() + m.medium.len());
            if held > MOST_MADE {
                p.made = None;
            }
        }
    }
}

fn known<R>(d: &Device, f: impl FnOnce(&mut Photos) -> R) -> Result<R, String> {
    d.this_sitting().and_then(|s| s.memory(f)).ok_or_else(|| "locked".into())
}

// both smaller ones, or none for what is no large photo this device can draw
fn smaller(bytes: &[u8]) -> Option<Made> {
    let mut from = JpegDecoder::new(Cursor::new(bytes)).ok()?;
    let (w, h) = from.dimensions();
    if w.max(h) <= MEDIUM || u64::from(w) * u64::from(h) > MOST_PIXELS {
        return None;
    }
    let mut limits = Limits::default();
    limits.max_alloc = Some(MOST_PIXELS * 4);
    from.set_limits(limits).ok()?;
    let (turn, colours) = (from.orientation().ok()?, from.icc_profile().ok().flatten());
    let mut img = DynamicImage::from_decoder(from).ok()?;
    let mut to = |side: u32, quality: u8| {
        img = img.resize(side, side, image::imageops::FilterType::Triangle);
        let mut up = DynamicImage::ImageRgb8(img.to_rgb8());
        up.apply_orientation(turn);
        let mut out = Vec::new();
        let mut e = JpegEncoder::new_with_quality(&mut out, quality);
        if let Some(c) = &colours {
            e.set_icc_profile(c.clone()).ok()?;
        }
        up.write_with_encoder(e).ok()?;
        Some(Arc::new(out))
    };
    let (medium, small) = (to(MEDIUM, 85)?, to(SMALL, 80)?);
    (medium.len() < bytes.len()).then_some(Made { small, medium })
}

fn of(size: PhotoSize, whole: &Arc<Vec<u8>>, made: Option<&Made>) -> Arc<Vec<u8>> {
    match (size, made) {
        (PhotoSize::Small, Some(m)) => m.small.clone(),
        (PhotoSize::Medium, Some(m)) => m.medium.clone(),
        _ => whole.clone(),
    }
}

fn as_attached(name: &str, bytes: &[u8]) -> Attached {
    let name = message::safe_file_name(name);
    Attached { mime: message::mime_for(&name).into(), name, bytes: bytes.to_vec() }
}

/// `picked` beside `files`, the large photos of them in `size`, or in the
/// largest that a message has room for
pub(crate) fn attach(d: &Device, files: &[DraftFile], picked: &[From], size: PhotoSize) -> Result<Vec<DraftFile>, String> {
    let had = drafts::attached(d, files)?;
    let photos = picked.iter().filter(|p| p.is_photo()).count();
    let said: u64 = picked.iter().filter_map(From::size).sum();
    if photos == 0 && said > message::MOST as u64 {
        return Err(message::TOO_LARGE.into());
    }
    let sizes: &[PhotoSize] = match size {
        PhotoSize::Full if said > message::MOST as u64 => &[PhotoSize::Medium, PhotoSize::Small],
        PhotoSize::Full => &[PhotoSize::Full, PhotoSize::Medium, PhotoSize::Small],
        PhotoSize::Medium => &[PhotoSize::Medium, PhotoSize::Small],
        PhotoSize::Small => &[PhotoSize::Small],
    };
    let mut made: Vec<Option<Option<Made>>> = vec![None; picked.len()];
    let mut whole = vec![0; picked.len()];
    'sizes: for &size in sizes {
        let mut all = had.clone();
        for (i, p) in picked.iter().enumerate() {
            let bytes = match p {
                From::Picked(f) if !p.is_photo() => Arc::new(read_whole(std::slice::from_ref(f), message::MOST as u64, message::TOO_LARGE)?.remove(0).1),
                // made in the size asked for before: not read again
                _ if size != PhotoSize::Full && matches!(made[i], Some(Some(_))) => Arc::default(),
                _ => p.read()?,
            };
            if p.is_photo() && size != PhotoSize::Full && made[i].is_none() {
                made[i] = Some(smaller(&bytes));
            }
            whole[i] = p.size().unwrap_or((bytes.len() as u64).max(whole[i]));
            all.push(as_attached(p.name(), &of(size, &bytes, made[i].as_ref().and_then(Option::as_ref))));
            if !message::fits(&all, "") {
                // what is left is no photo that could be smaller
                if photos == 0 {
                    return Err(message::TOO_LARGE.into());
                }
                continue 'sizes;
            }
        }
        let mut out = files.to_vec();
        for (i, a) in all[had.len()..].iter().enumerate() {
            let file = drafts::keep_file(d, &a.name, &a.bytes)?;
            if picked[i].is_photo() {
                let made = made[i].take();
                // (one that cannot be made smaller is as it is, in any size)
                if made.as_ref().is_none_or(Option::is_some) {
                    let p = Photo { id: file.id.clone(), from: picked[i].clone(), full: whole[i], size, made: made.flatten() };
                    known(d, |k| { k.known.push(p); k.trim(); })?;
                }
            }
            out.push(file);
        }
        return Ok(out);
    }
    Err(message::TOO_LARGE.into())
}

// the photos among `files` that can be smaller, each made so
fn ready(d: &Device, files: &[DraftFile]) -> Result<Vec<Photo>, String> {
    let mut out = vec![];
    for f in files {
        let Some(mut p) = known(d, |k| k.known.iter().find(|p| p.id == f.id).cloned())? else { continue };
        if p.made.is_none() {
            p.made = p.from.read().ok().and_then(|b| smaller(&b));
            let (id, made) = (p.id.clone(), p.made.clone());
            known(d, |k| {
                match made {
                    Some(m) => k.known.iter_mut().filter(|p| p.id == id).for_each(|p| p.made = Some(m.clone())),
                    None => k.known.retain(|p| p.id != id),
                }
                k.trim();
            })?;
        }
        if p.made.is_some() {
            out.push(p);
        }
    }
    Ok(out)
}

/// What the photos of a draft take in each size, if there are any to choose for
pub(crate) fn sizes(d: &Device, files: &[DraftFile]) -> Result<Option<PhotoSizes>, String> {
    let photos = ready(d, files)?;
    let Some(last) = photos.last() else { return Ok(None) };
    let sum = |f: &dyn Fn(&Photo) -> u64| photos.iter().map(f).sum::<u64>();
    let of = |f: fn(&Made) -> usize| sum(&|p| p.made.as_ref().map_or(0, |m| f(m) as u64));
    let full = sum(&|p| p.full);
    let others: u64 = files.iter().filter(|f| photos.iter().all(|p| p.id != f.id)).map(|f| f.size).sum();
    Ok(Some(PhotoSizes { small: of(|m| m.small.len()), medium: of(|m| m.medium.len()), full, now: last.size, full_fits: message::room_for(full + others, files.len()) }))
}

/// The photos among `files` in another size: the files as they are then
pub(crate) fn resize(d: &Device, files: &[DraftFile], size: PhotoSize) -> Result<Vec<DraftFile>, String> {
    let photos = ready(d, files)?;
    let mut all = vec![];
    for f in files {
        let photo = photos.iter().find(|p| p.id == f.id && p.size != size);
        all.push(match photo {
            Some(p) => (Some(p), as_attached(&f.name, &of(size, &if size == PhotoSize::Full { p.from.read()? } else { Arc::default() }, p.made.as_ref()))),
            None => (None, drafts::attached(d, std::slice::from_ref(f))?.remove(0)),
        });
    }
    if !message::fits(&all.iter().map(|a| a.1.clone()).collect::<Vec<_>>(), "") {
        return Err(message::TOO_LARGE.into());
    }
    let mut out = vec![];
    for (f, (photo, a)) in files.iter().zip(all) {
        let Some(photo) = photo else { out.push(f.clone()); continue };
        let now = drafts::keep_file(d, &a.name, &a.bytes)?;
        known(d, |k| {
            k.known.iter_mut().filter(|p| p.id == photo.id).for_each(|p| (p.id, p.size) = (now.id.clone(), size));
            k.left.push(f.clone());
        })?;
        out.push(now);
    }
    Ok(out)
}

/// A draft is saved: the files it had before a size was chosen go, unless a
/// draft names them still
pub(crate) fn saved(d: &Device) {
    let Ok(left) = known(d, |k| std::mem::take(&mut k.left)) else { return };
    if let Err(e) = drafts::let_go(d, &left) {
        eprintln!("mail: photos in another size stay: {e}");
        let _ = known(d, |k| k.left.extend(left));
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A photo as a phone makes it: much in it, on its side, with its place
    pub(crate) fn photo(w: u32, h: u32, orientation: u8) -> Vec<u8> {
        let mut x = 7u32;
        let img = image::RgbImage::from_fn(w, h, |px, py| {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let n = (x >> 27) as u8;
            // the left half red, the right half blue
            if px < w / 2 { image::Rgb([200 + n, (py % 97) as u8, n]) } else { image::Rgb([n, (py % 89) as u8, 200 + n]) }
        });
        let mut out = Vec::new();
        JpegEncoder::new_with_quality(&mut out, 92).encode_image(&img).unwrap();
        let mut exif = b"Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".to_vec();
        exif.extend([orientation, 0, 0, 0, 0, 0, 0]);
        exif.extend(b"GPS 48.1 11.5");
        let mut b = out[..2].to_vec();
        b.extend([0xff, 0xe1]);
        b.extend(((exif.len() + 2) as u16).to_be_bytes());
        b.extend(exif);
        b.extend(&out[2..]);
        b
    }

    #[test]
    fn a_large_photo_is_made_smaller_upright_and_without_its_place() {
        let p = photo(3200, 2400, 6);
        let m = smaller(&p).unwrap();
        assert!(m.small.len() < m.medium.len() && m.medium.len() < p.len(), "{} {} {}", m.small.len(), m.medium.len(), p.len());
        for (b, long) in [(&m.small, SMALL), (&m.medium, MEDIUM)] {
            let img = image::load_from_memory(b).unwrap().to_rgb8();
            // turned a quarter to the right: what was left is at the top
            assert_eq!((img.width(), img.height()), (long * 3 / 4, long));
            let (top, bottom) = (img.get_pixel(long / 4, 9), img.get_pixel(long / 4, long - 9));
            assert!(top[0] > 150 && top[2] < 90 && bottom[2] > 150 && bottom[0] < 90, "{top:?} {bottom:?}");
            assert!(!b.windows(3).any(|w| w == b"GPS"));
        }
        assert!(smaller(&photo(1600, 1200, 1)).is_none());
        assert!(smaller(&p[..p.len() / 100]).is_none() && smaller(b"no picture").is_none());
    }
}

//! What an earlier version left for this one to mend in Photos (photos.md,
//! Browsing): videos and HEIC dated by when their files were copied, read
//! again for their own date, and given grid pictures from a frame of their
//! own; camera raw files with no grid picture given one from the preview
//! they carry, read from storage in two small parts; photos whose grid
//! picture was lost given it again. In the background after an unlock, a few at a time, each read with
//! nothing held but a read of the library and each change written alone,
//! so the window never waits; a lock or a failed read stops it, and the
//! next unlock goes on from what is left (the entries say what is done).
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use commonty_app_device::device::Device;
use std::collections::HashSet;
use std::time::Duration;

// one pass at a time on this computer
// the libraries being mended now, by device folder: one pass at a time each
fn mending() -> &'static std::sync::Mutex<HashSet<std::path::PathBuf>> {
    static M: std::sync::OnceLock<std::sync::Mutex<HashSet<std::path::PathBuf>>> = std::sync::OnceLock::new();
    M.get_or_init(Default::default)
}

/// Whether a pass over the library of the device in `dir` is under way
pub fn mending_now(dir: &std::path::Path) -> bool {
    mending().lock().unwrap_or_else(|e| e.into_inner()).contains(dir)
}
// entries read between pauses, and the pause: the window's own reads and
// changes go between
const BATCH: usize = 16;
const PAUSE: Duration = Duration::from_millis(400);
// the entries no frame could be made of here, by this device's folder:
// asked again only by another device
const TRIED: &str = "frames-not-made";
// the same for raw files with no preview this device draws, under the
// version of the reader that tried: a newer reader asks again
const RAW_TRIED: &str = "raw-tried";
const RAW_READER: &str = "raw reader 1";

struct Done(std::path::PathBuf);
impl Drop for Done {
    fn drop(&mut self) { mending().lock().unwrap_or_else(|e| e.into_inner()).remove(&self.0); }
}

/// What photos_mend.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait PhotosMendExt {
    fn photos_mend(&self);
    fn photos_mend_undrawn(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool;
    fn photos_mend_moments(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool;
    fn photos_mend_raw(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool;
}

impl PhotosMendExt for Device {
    fn photos_mend(&self) {
        if self.photos_unlocked().is_err() || !crate::photos::used_here(self) { return; }
        if !mending().lock().unwrap_or_else(|e| e.into_inner()).insert(self.dir.clone()) { return; }
        let _done = Done(self.dir.clone());
        let Ok(p) = crate::photos::library_of(self) else { return };
        let b = crate::photos::Store(self);
        // dates first: a frame's tiles go into the month it then shows under
        let (mut moved, mut read) = (0usize, 0usize);
        loop {
            let ids: Vec<[u8; 32]> = p.read().undated().into_iter().take(BATCH).collect();
            if ids.is_empty() { break; }
            for id in ids {
                if self.photos_unlocked().is_err() { return; }
                let own = match p.read().own_date(&b, &id) {
                    Ok(own) => own,
                    Err(e) => { eprintln!("photos: dating stopped, {read} read, {moved} moved: {e}"); return; }
                };
                let _one = crate::photos::writer();
                match p.write().redate(&b, &id, own, commonty_app_device::device::now() as i64) {
                    Ok(m) => { read += 1; moved += usize::from(m); }
                    Err(e) => { eprintln!("photos: dating stopped, {read} read, {moved} moved: {e}"); return; }
                }
            }
            std::thread::sleep(PAUSE);
        }
        if read > 0 { eprintln!("photos: {read} videos and HEIC dated from their own files, {moved} moved"); }
        if !self.photos_mend_moments(&p, &b) || !self.photos_mend_undrawn(&p, &b) || !self.photos_mend_raw(&p, &b) { return; }
        let tried_at = self.dir.join("photos").join(TRIED);
        let mut tried: HashSet<String> = std::fs::read_to_string(&tried_at).unwrap_or_default().lines().map(String::from).collect();
        let ids: Vec<[u8; 32]> = p.read().pictureless().into_iter().filter(|i| !tried.contains(&hex::encode(i))).collect();
        let mut made = 0usize;
        for (n, id) in ids.into_iter().enumerate() {
            if self.photos_unlocked().is_err() { return; }
            if n > 0 && n % BATCH == 0 { std::thread::sleep(PAUSE); }
            let (src, total, want, heic) = {
                let lib = p.read();
                let Some(item) = lib.get(&id, true) else { continue };
                let want = (item.width, item.height);
                let heic = item.kind == "heic";
                // (a video waits for a computer that can)
                if !heic && !commonty_storage_ffmpeg::still::available() { continue; }
                match lib.frame_source(&b, &id) { Ok((s, t)) => (s, t, want, heic), Err(e) => { eprintln!("photos: frames stopped: {e}"); return; } }
            };
            let frame = if heic { commonty_photos_render::make(&src).ok().map(|r| r.screen) } else { commonty_storage_ffmpeg::still::frame_of(src, total) }.filter(|j| shaped_like(j, want));
            let Some(jpeg) = frame else {
                tried.insert(hex::encode(id));
                let _ = std::fs::write(&tried_at, tried.iter().cloned().collect::<Vec<_>>().join("\n"));
                continue;
            };
            let _one = crate::photos::writer();
            match p.add_frame(&b, &id, &jpeg) {
                Ok(()) => made += 1,
                Err(e) => { eprintln!("photos: frames stopped, {made} made: {e}"); return; }
            }
        }
        if made > 0 { eprintln!("photos: {made} videos and HEIC given pictures of their own"); }
    }
    // Live Photos that came in as two, each joined: first the films are asked
    // for their mark, then the pictures one may belong to
    fn photos_mend_moments(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool {
        loop {
            let ids: Vec<[u8; 32]> = p.read().library().unasked().into_iter().take(BATCH).collect();
            if ids.is_empty() { return true; }
            for id in ids {
                if self.photos_unlocked().is_err() { return false; }
                let m = match p.read().own_moment(b, &id) { Ok(m) => m, Err(e) => { eprintln!("photos: Live Photos not joined, a file not read: {e}"); return false; } };
                let _one = crate::photos::writer();
                if let Err(e) = p.write().asked(b, &id, &m, commonty_app_device::device::now() as i64) { eprintln!("photos: Live Photos not joined: {e}"); return false; }
            }
            std::thread::sleep(PAUSE);
        }
    }
    // Photos whose grid picture was lost, given it again from their screen
    // picture; whether the pass went to its end
    fn photos_mend_undrawn(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool {
        // one put back after it was deleted for good has no picture at all
        let bare = match p.read().unpictured(b) { Ok(ids) => ids, Err(e) => { eprintln!("photos: pictures not looked at: {e}"); return false; } };
        for (n, id) in bare.into_iter().enumerate() {
            if self.photos_unlocked().is_err() { return false; }
            if n > 0 { std::thread::sleep(PAUSE); }
            let original = match p.read().original(b, &id, true) {
                Ok(o) => o,
                Err(e) => { eprintln!("photos: a picture not made again: {e}"); continue; }
            };
            let _one = crate::photos::writer();
            if let Err(e) = p.add_frame(b, &id, &original) { eprintln!("photos: a picture not made again: {e}"); }
        }
        let ids = match p.read().undrawn(b) { Ok(ids) => ids, Err(e) => { eprintln!("photos: grid pictures not looked at: {e}"); return false; } };
        let mut made = 0usize;
        for (n, id) in ids.into_iter().enumerate() {
            if self.photos_unlocked().is_err() { return false; }
            if n > 0 && n % BATCH == 0 { std::thread::sleep(PAUSE); }
            let screen = match p.read().image(b, commonty_photos_core::pack::Size::Screen, &id, true) {
                Ok(s) => s,
                Err(e) => { eprintln!("photos: grid pictures stopped, {made} made: {e}"); return false; }
            };
            // one that does not draw stays as it is
            let Ok(r) = commonty_photos_render::picture(&screen, 1) else { continue };
            let _one = crate::photos::writer();
            match p.draw_again(b, &id, &r) {
                Ok(()) => made += 1,
                Err(e) => { eprintln!("photos: grid pictures stopped, {made} made: {e}"); return false; }
            }
        }
        if made > 0 { eprintln!("photos: {made} photos given their grid pictures again"); }
        true
    }
    // Raw files with no grid picture, given one from their own preview;
    // whether the pass went to its end (not stopped by a lock or a failed
    // read or write)
    fn photos_mend_raw(&self, p: &commonty_photos_store::Shared, b: &crate::photos::Store) -> bool {
        let tried_at = self.dir.join("photos").join(RAW_TRIED);
        let kept = std::fs::read_to_string(&tried_at).unwrap_or_default();
        let mut lines = kept.lines();
        let mut tried: HashSet<String> = if lines.next() == Some(RAW_READER) { lines.map(String::from).collect() } else { HashSet::new() };
        let ids: Vec<[u8; 32]> = p.read().rawless().into_iter().filter(|i| !tried.contains(&hex::encode(i))).collect();
        let mut made = 0usize;
        for (n, id) in ids.into_iter().enumerate() {
            if self.photos_unlocked().is_err() { return false; }
            if n > 0 && n % BATCH == 0 { std::thread::sleep(PAUSE); }
            let got = p.read().raw_picture(b, &id);
            let picture = match got {
                Ok(Some(pic)) => commonty_photos_render::picture(&pic.jpeg, pic.details.orientation.unwrap_or(1)).ok().map(|r| (pic, r)),
                Ok(None) => None,
                Err(e) => { eprintln!("photos: raw pictures stopped, {made} made: {e}"); return false; }
            };
            let Some((pic, r)) = picture else {
                tried.insert(hex::encode(id));
                let list: Vec<&str> = std::iter::once(RAW_READER).chain(tried.iter().map(String::as_str)).collect();
                let _ = std::fs::write(&tried_at, list.join("\n"));
                continue;
            };
            let _one = crate::photos::writer();
            match p.add_raw(b, &id, &pic, &r, commonty_app_device::device::now() as i64) {
                Ok(()) => made += 1,
                Err(e) => { eprintln!("photos: raw pictures stopped, {made} made: {e}"); return false; }
            }
        }
        if made > 0 { eprintln!("photos: {made} raw files given pictures from their own previews"); }
        true
    }
}



// a frame the shape of the whole picture: never one tile of a HEIC's grid
// when the entry says how large it is
pub(crate) fn shaped_like(jpeg: &[u8], want: (u32, u32)) -> bool {
    if want.0 == 0 || want.1 == 0 { return true; }
    let Some((w, h)) = jpeg_size(jpeg) else { return false };
    let (w, h) = (f64::from(w), f64::from(h));
    let ratio = |a: f64, b: f64| a.max(b) / a.min(b).max(f64::MIN_POSITIVE);
    let (want, got) = (f64::from(want.0) / f64::from(want.1), w / h);
    // turned a quarter by its rotation, or as stored
    (ratio(want, got) < 1.05) || (ratio(1.0 / want, got) < 1.05)
}

// a JPEG's width and height, from its frame header (SOF0 to SOF15, not
// DHT, JPG or DAC)
fn jpeg_size(b: &[u8]) -> Option<(u32, u32)> {
    if b.get(..2)? != [0xff, 0xd8] { return None; }
    let mut i = 2;
    while i + 9 < b.len() {
        if b[i] != 0xff { return None; }
        let m = b[i + 1];
        let len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if (0xc0..=0xcf).contains(&m) && ![0xc4, 0xc8, 0xcc].contains(&m) {
            let h = u16::from_be_bytes([b[i + 5], b[i + 6]]);
            let w = u16::from_be_bytes([b[i + 7], b[i + 8]]);
            return Some((u32::from(w), u32::from(h)));
        }
        i += 2 + len;
    }
    None
}

#[cfg(test)]
mod tests {
    // a frame of a HEIC's whole picture is kept; one tile of its grid
    // (square, where the photo is 4:3) is not
    #[test]
    fn a_frame_is_kept_only_in_the_whole_pictures_shape() {
        let jpeg = |w: u32, h: u32| {
            let mut out = Vec::new();
            image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&image::RgbImage::new(w, h)).unwrap();
            out
        };
        assert_eq!(super::jpeg_size(&jpeg(400, 300)), Some((400, 300)));
        assert!(super::shaped_like(&jpeg(400, 300), (4032, 3024)));
        assert!(super::shaped_like(&jpeg(300, 400), (4032, 3024)), "turned by its rotation");
        assert!(!super::shaped_like(&jpeg(512, 512), (4032, 3024)), "one tile of the grid");
        assert!(super::shaped_like(&jpeg(512, 512), (0, 0)), "nothing known of its size");
        assert!(!super::shaped_like(b"not a jpeg", (4032, 3024)));
    }
}

//! A video cut shorter, saved beside it (docs/design/photos-editor.md): a file
//! and an entry of its own, which needs nothing of the one it is cut from.
use crate::library::{make, make_big, Made, Opener, Ready, Upload, BIG, MOST_READ};
use crate::{Blobs, Given, Photos};
use commonty_photos_core::trim::{Cut, Film};
use commonty_photos_core::{copies, library::Item};
use std::io::{Error, SeekFrom};
use std::sync::Arc;

impl Photos {
    /// The index of a video as it plays, read from storage in parts.
    pub fn film(&self, b: &dyn Blobs, id: &[u8; 32], open: bool) -> Result<Film, String> {
        let item = self.get(id, open).filter(|i| i.media == 1).ok_or("no such video")?;
        Film::read(&mut |at, n| {
            let mut out = Vec::with_capacity(n.min(MOST_READ as usize));
            while out.len() < n {
                let (part, _) = self.video_range(b, id, open, at + out.len() as u64, (n - out.len()) as u64)?;
                if part.is_empty() { return Err("the video ends too soon".into()); }
                out.extend(part);
            }
            Ok(out)
        }, item.bytes)
    }
}

/// A cut video's file, read from the parts of the other as it is asked for.
/// `part(at, n)`: of the other, `n` bytes at most.
pub struct Parts<F> { cut: Arc<Cut>, part: F, at: u64, had: (u64, Vec<u8>) }
impl<F: FnMut(u64, u64) -> Result<Vec<u8>, String>> Parts<F> {
    pub fn new(cut: Arc<Cut>, part: F) -> Self { Parts { cut, part, at: 0, had: (0, Vec::new()) } }

    fn more(&mut self) -> Result<Vec<u8>, String> {
        let head = self.cut.head.len() as u64;
        if self.at < head { return Ok(self.cut.head[self.at as usize..].to_vec()); }
        let mut before = head;
        for &(from, n) in &self.cut.parts {
            let into = self.at - before;
            if into < n {
                let got = (self.part)(from + into, (n - into).min(MOST_READ))?;
                return if got.is_empty() || got.len() as u64 > n - into { Err("the video does not read".into()) } else { Ok(got) };
            }
            before += n;
        }
        Ok(Vec::new())
    }
}
impl<F: FnMut(u64, u64) -> Result<Vec<u8>, String>> std::io::Read for Parts<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let held = |h: &(u64, Vec<u8>), at: u64| at.checked_sub(h.0).filter(|i| *i < h.1.len() as u64);
        if held(&self.had, self.at).is_none() { self.had = (self.at, self.more().map_err(Error::other)?); }
        let Some(i) = held(&self.had, self.at) else { return Ok(0) };
        let n = buf.len().min(self.had.1.len() - i as usize);
        buf[..n].copy_from_slice(&self.had.1[i as usize..i as usize + n]);
        self.at += n as u64;
        Ok(n)
    }
}
impl<F> std::io::Seek for Parts<F> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to { SeekFrom::Start(n) => Some(n), SeekFrom::End(n) => self.cut.len.checked_add_signed(n), SeekFrom::Current(n) => self.at.checked_add_signed(n) };
        self.at = at.ok_or_else(|| Error::other("before its start"))?;
        Ok(self.at)
    }
}

/// Its file made ready to be stored: held whole where it is small, else read
/// in parts each time. `frame`: a picture of it.
pub fn made<'a>(fp_key: &[u8; 32], of: &Item, len: u64, open: Opener<'a>, frame: Option<&[u8]>) -> Result<Made<'a>, String> {
    let mut up = Upload { name: of.name.clone(), bytes: Vec::new(), from: of.from.clone(), modified: of.taken, given: Given::default() };
    let mut m = if len < BIG {
        std::io::Read::read_to_end(&mut open().map_err(|e| e.to_string())?, &mut up.bytes).map_err(|e| e.to_string())?;
        if up.bytes.len() as u64 != len { return Err("the video does not read".into()); }
        make(fp_key, up)
    } else { make_big(fp_key, open, up)? };
    // (without one it gets its picture as any video does, photos_mend.rs)
    if let Some(r) = frame.and_then(|f| commonty_photos_render::picture(f, 1).ok()) { m.pictured(r); }
    Ok(m)
}

/// Its entry: all that is known of the other, hidden where that is.
pub fn entry(ready: Ready, of: &Item) -> Ready {
    let n = ready.item;
    let was = copies::apart(of, n.id);
    Ready { item: Item { fp: n.fp, content: n.content, bytes: n.bytes, kind: n.kind, media: n.media, duration_ms: n.duration_ms, ..was }, ..ready }
}

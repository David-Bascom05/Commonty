//! A collage that moves, as a video (photos.md, Collages: the spec): its
//! videos and motion photos play in their places, its other photos stand
//! still, and its pages come one after another. Every picture of it is the
//! one the page is drawn as (commonty-photos-collage's `draw`), so it looks
//! as the collage does.
use crate::photos::{library_of, PhotosExt, Store};
use crate::photos_collage::{sticker, From};
use commonty_app_device::device::Device;
use commonty_fonts::Shelf;
use commonty_photos_collage::{self as collage, Collage, Page, RgbImage, Sources, Tile};
use commonty_photos_core::{fingerprint, library::Item, recipe::Recipe};
use commonty_photos_pieces::Kept;
use commonty_photos_store::library::read_original;
use commonty_storage_ffmpeg::{clip::{Clip, Want}, film::{self, Shape}, serve::Ranges};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// How many play at once: the largest; the others stand still.
pub const MOST: usize = 12;
// how long a page is, in seconds: as its longest video, within these
const LONG: (f32, f32) = (4.0, 30.0);
// a motion photo's film is about this long
const MOTION: f32 = 3.0;
const FPS: u32 = 30;
// the shorter and the longer side at most
const SIDES: (f32, f32) = (1080.0, 1920.0);
/// Said for a collage of photos alone.
pub const STILL: &str = "nothing in this collage moves";

pub struct Film { pub page: Option<u64>, pub music: Option<Vec<u8>>, /// a small one to look at
    pub small: bool }

// a photo whose film may be in its file, by its entry; none is opened for this
fn may_move(i: &Item) -> bool {
    let n = i.name.to_ascii_uppercase();
    i.media == 1 || i.media == 4 || (i.media == 0 && (n.contains(".MP.") || n.contains("MVIMG") || n.ends_with(".MP")))
}
/// The film inside a motion photo's file, until Photos knows motion photos
/// of its own ("Live Photos and motion photos: the spec"): an MP4 that stands
/// behind the picture.
fn film_in(file: &[u8]) -> Option<&[u8]> {
    let at = file.windows(4).enumerate().skip(8).find(|(n, w)| *w == b"ftyp" && {
        let size = u32::from_be_bytes([file[n - 4], file[n - 3], file[n - 2], file[n - 1]]);
        (16..=128).contains(&size) && size % 4 == 0 && file.get(n + 4..n + 8).is_some_and(|b| b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b' '))
    })?.0;
    // (a HEIC is such a file itself, from its first byte)
    file.get(at - 4..)
}
// What hides something in the picture hides it there alone: in the film it
// moves. Nothing of such a photo plays.
fn plays(t: &Tile, own: Option<&Recipe>) -> bool { t.kept.is_none() && !t.edit.as_ref().is_some_and(Recipe::blurs) && !own.is_some_and(Recipe::blurs) }

fn entry(d: &Device, t: &Tile, open: bool) -> Option<Item> { library_of(d).ok()?.read().get(&fingerprint::parse(&t.photo)?, open).filter(|i| i.trashed.is_none()).cloned() }

/// How many of its photos may play, and whether this device can make the video.
pub fn moves(d: &Device, c: &Collage, open: bool) -> (usize, bool) {
    (c.pages.iter().flat_map(|p| &p.tiles).filter(|t| plays(t, None) && entry(d, t, open).is_some_and(|i| may_move(&i))).count(), commonty_storage_ffmpeg::still::available())
}

// the bytes of a tile's film, a part at a time, each asked of the library anew
fn film_of(d: &Device, i: &Item, open: bool) -> Result<Option<(u64, Ranges)>, String> {
    let (d2, id) = (d.clone(), i.id);
    if i.media == 1 {
        let read: Ranges = Arc::new(move |at, len| {
            let (p, b) = (library_of(&d2)?, Store(&d2));
            let (mut out, mut total) = (Vec::new(), at + len);
            while (out.len() as u64) < len && at + (out.len() as u64) < total {
                let from = at + out.len() as u64;
                let got = p.read().video_range(&b, &id, open && d2.hidden_open(), from, len - out.len() as u64)?;
                if got.0.is_empty() { break; }
                total = got.1;
                out.extend(got.0);
            }
            Ok(out)
        });
        return Ok(Some((i.bytes, read)));
    }
    let name = library_of(d)?.read().original_at(&id, open)?;
    let file = read_original(&Store(d), &name)?;
    let Some(film) = film_in(&file).map(<[u8]>::to_vec) else { return Ok(None) };
    let read: Ranges = { let film = film.clone(); Arc::new(move |at, len| {
        let at = usize::try_from(at).unwrap_or(usize::MAX);
        film.get(at..at.saturating_add(len as usize).min(film.len())).map(<[u8]>::to_vec).ok_or_else(|| "past its end".into())
    }) };
    Ok(Some((film.len() as u64, read)))
}

// the pictures a page is drawn of now
struct Now<'a> { d: &'a Device, photos: HashMap<String, RgbImage> }
impl Shelf for Now<'_> { fn read(&self, id: &str, file: &str) -> Option<Arc<[u8]>> { self.d.read(id, file) } }
impl Kept for Now<'_> { fn sticker(&self, of: &str) -> Option<Arc<[u8]>> { sticker(self.d, of) } }
impl Sources for Now<'_> { fn photo(&self, t: &Tile, _: u32) -> Result<RgbImage, String> { self.photos.get(&t.id).cloned().ok_or_else(|| "no such photo".into()) } }

// the same as the collage draws them, and how large each is drawn
struct First<'a> { from: &'a From<'a>, got: Mutex<HashMap<String, (RgbImage, u32)>> }
impl Shelf for First<'_> { fn read(&self, id: &str, file: &str) -> Option<Arc<[u8]>> { self.from.read(id, file) } }
impl Kept for First<'_> { fn sticker(&self, of: &str) -> Option<Arc<[u8]>> { self.from.sticker(of) } }
impl Sources for First<'_> {
    fn photo(&self, t: &Tile, long: u32) -> Result<RgbImage, String> {
        let img = collage::smaller(self.from.photo(t, long)?, long.max(16));
        self.got.lock().unwrap_or_else(|e| e.into_inner()).insert(t.id.clone(), (img.clone(), long));
        Ok(img)
    }
}

struct Playing { tile: Tile, clip: Clip, size: (u32, u32), whole: (u32, u32) }

// what plays on a page, as far as can be told before it is drawn, and for how long
fn plan(d: &Device, p: &Page, open: bool) -> (Vec<(Tile, Item)>, f32) {
    let all: Vec<_> = p.tiles.iter().filter_map(|t| {
        let i = entry(d, t, open).filter(may_move)?;
        // one whose edit cannot be read now counts as one that hides something
        let own = match crate::photos::whole_edit(d, &i) { Ok(r) => r, Err(e) => { eprintln!("photos: a photo in a collage stands still: {e}"); return None } };
        plays(t, own.as_ref()).then(|| (t.clone(), i))
    }).collect();
    let long = all.iter().map(|(_, i)| if i.media == 1 { i.duration_ms as f32 / 1000.0 } else { MOTION }).fold(0.0, f32::max);
    (all, long.clamp(LONG.0, LONG.1))
}

fn page<'a>(d: &'a Device, c: &Collage, p: &Page, plan: &[(Tile, Item)], s: Shape, open: bool) -> Result<(Now<'a>, Vec<Playing>), String> {
    // (the library is let go before anything plays)
    let (first, sizes) = {
        let from = From::new(d, open)?;
        from.may(c)?;
        let first = First { from: &from, got: Mutex::default() };
        collage::draw(c, p, s.wide, false, &first)?;
        let sizes = plan.iter().map(|(_, i)| from.sized(i)).collect::<Result<Vec<_>, _>>()?;
        (first.got.into_inner().unwrap_or_else(|e| e.into_inner()), sizes)
    };
    let mut play: Vec<_> = plan.iter().zip(sizes).filter_map(|((t, i), size)| Some((first.get(&t.id)?.1, t, i, size))).collect();
    play.sort_by_key(|(long, ..)| std::cmp::Reverse(*long));
    play.truncate(MOST);
    let mut out = Vec::new();
    for (long, t, i, whole) in play {
        // as much of the whole as leaves `long` of what is not cut away
        let (_, _, cw, ch) = t.edit.as_ref().map_or((0, 0, whole.0, whole.1), |e| e.frame(whole.0, whole.1));
        let k = (f64::from(long) / f64::from(cw.max(ch).max(1))).min(SIDES.1 as f64 / f64::from(whole.0.max(whole.1).max(1))).min(1.0);
        let side = |v: u32| ((f64::from(v) * k / 2.0).round() as u32 * 2).max(16);
        let size = (side(whole.0), side(whole.1));
        let clip = film_of(d, i, open).and_then(|f| f.map(|(total, read)| Clip::open(total, read, Want { wide: size.0, high: size.1, fps: s.fps, pictures: s.pictures })).transpose());
        match clip {
            Ok(Some(clip)) => out.push(Playing { tile: t.clone(), clip, size, whole }),
            Ok(None) => {}
            Err(e) => eprintln!("photos: a photo in a collage stands still: {e}"),
        }
    }
    Ok((Now { d, photos: first.into_iter().map(|(id, (img, _))| (id, img)).collect() }, out))
}

// one is made at a time
#[derive(Default)]
struct One(Arc<Mutex<()>>);
impl commonty_app_device::sitting::OfSitting for One { const APP: &'static str = "photos"; }

/// The video, as an MP4's bytes.
pub fn make(d: &Device, c: &Collage, f: Film, open: bool) -> Result<Vec<u8>, String> {
    let one = d.this_sitting().and_then(|s| s.memory(|o: &mut One| o.0.clone())).ok_or("locked")?;
    let _one = match one.try_lock() { Ok(g) => g, Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(), Err(_) => return Err("a video is being made already".into()) };
    if !commonty_storage_ffmpeg::still::available() { return Err(film::NOT_HERE.into()); }
    let pages: Vec<&Page> = match f.page { Some(n) => vec![c.pages.get((n.max(1) - 1) as usize).ok_or("no such page")?], None => c.pages.iter().collect() };
    let (short, most, fps) = if f.small { (SIDES.0 / 2.0, SIDES.1 / 2.0, FPS / 2) } else { (SIDES.0, SIDES.1, FPS) };
    let aspect = c.size.aspect();
    let (w, h) = if aspect < 1.0 { (short, short / aspect) } else { (short * aspect, short) };
    let width = (w * (most / w.max(h)).min(1.0)).max(16.0) as u32 / 2 * 2;
    let (_, high, _) = collage::drawn_size(c, width);
    // a video's sides are even
    let high = (high / 2 * 2).max(16);
    let plans: Vec<_> = pages.iter().map(|p| { let (all, long) = plan(d, p, open); (all, (long * fps as f32).round() as u32) }).collect();
    if plans.iter().all(|(all, _)| all.is_empty()) { return Err(STILL.into()); }
    let total = plans.iter().map(|(_, n)| n).sum();
    let (mut at, mut left, mut moved) = (0, 0, false);
    // the page being played, and its picture where nothing on it moves
    let mut on: Option<(Now, Vec<Playing>)> = None;
    let mut still: Option<Vec<u8>> = None;
    let made = film::film(Shape { wide: width, high, fps, pictures: total }, f.music, |_| {
        d.photos_unlocked()?;
        if left == 0 {
            if on.take().is_some() { at += 1; }
            left = plans[at].1;
            still = None;
            on = Some(page(d, c, pages[at], &plans[at].0, Shape { wide: width, high, fps, pictures: left }, open)?);
        }
        left -= 1;
        let (now, play) = on.as_mut().ok_or("no such page")?;
        if let Some(s) = &still { return Ok(s.clone()); }
        moved |= !play.is_empty();
        // one that ends before its time stays as it is
        let next: Vec<_> = play.iter_mut().map(|p| p.clip.picture().and_then(|b| RgbImage::from_raw(p.size.0, p.size.1, b))).collect();
        for (p, img) in play.iter().zip(next) {
            let Some(img) = img else { continue };
            let img = match &p.tile.edit { Some(r) => commonty_photos_render::drawn_on(img, r, Some(p.whole), now)?, None => img };
            now.photos.insert(p.tile.id.clone(), img);
        }
        let mut img = collage::draw(c, pages[at], width, false, now)?.into_raw();
        img.truncate(width as usize * high as usize * 3);
        if play.is_empty() { still = Some(img.clone()); }
        Ok(img)
    })?;
    // what its name promised was in no file
    if !moved { return Err(STILL.into()); }
    // a photo in it was hidden, or Hidden closed, while it was made
    From::new(d, open && d.hidden_open())?.may(c)?;
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_film_is_found_behind_a_picture_and_not_in_one() {
        let film = [&24u32.to_be_bytes()[..], b"ftypisom\0\0\x02\0isommp42", b"rest"].concat();
        assert_eq!(film_in(&[b"\xff\xd8 a picture that says ftyp and no more \xff\xd9", &film[..]].concat()).unwrap(), film);
        assert!(film_in(b"\xff\xd8 a picture ftypisom \xff\xd9").is_none() && film_in(b"ftyp").is_none() && film_in(&[]).is_none());
    }
}

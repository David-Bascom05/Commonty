//! Portrait on a video (photos.md, Portrait: the spec): drawn anew, picture
//! by picture, and saved beside the one it is from, which stays as it is.
//! Nothing of it is on the disk while it is made: its bytes are read a part at
//! a time and the new one is in memory until it is stored.
use crate::photos::{library_of, writer, PhotosExt, Sending, Store};
use commonty_app_device::device::{now, Device};
use commonty_photos_core::library::Item;
use commonty_photos_portrait::find::{Finder, Seen as Looked};
use commonty_photos_portrait::follow::{small, Follow, Here};
use commonty_photos_render::{ask::Seen, portrait::film::{still as still_of, Film}, RgbImage};
use commonty_photos_store::{library::{beside, store}, Added};
use commonty_storage_ffmpeg::{clip::{Clip, Want}, film::{self, Shape}, remake, serve::Ranges, still};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

const FPS: u32 = 30;
// the shorter and the longer side at most
const SIDES: (u32, u32) = (1080, 1920);
/// How long one may be: it takes some times as long to make.
pub const LONGEST_MS: u32 = 60_000;
// so many pictures may be missing at its end, where its sound goes on
const MISSING: u32 = 2 * FPS;

struct Source { total: u64, read: Ranges, size: (u32, u32), pictures: u32 }

// its bytes, each part asked of the library anew: none of them once it is
// hidden, or Hidden closed
fn source(d: &Device, i: &Item, open: bool) -> Result<Source, String> {
    if !still::available() { return Err(film::NOT_HERE.into()); }
    if i.duration_ms > LONGEST_MS { return Err(format!("Portrait takes a video of up to {} seconds: trim it first", LONGEST_MS / 1000)); }
    let (d2, id) = (d.clone(), i.id);
    let read: Ranges = Arc::new(move |at, len| {
        d2.photos_unlocked()?;
        let (p, b) = (library_of(&d2)?, Store(&d2));
        let (mut out, mut total) = (Vec::new(), at + len);
        while (out.len() as u64) < len && at + (out.len() as u64) < total {
            let got = p.read().video_range(&b, &id, open && d2.hidden_open(), at + out.len() as u64, len - out.len() as u64)?;
            if got.0.is_empty() { break; }
            total = got.1;
            out.extend(got.0);
        }
        Ok(out)
    });
    let whole = remake::size(i.bytes, read.clone()).ok_or("this video could not be read")?;
    let k = [f64::from(SIDES.0) / f64::from(whole.0.min(whole.1)), f64::from(SIDES.1) / f64::from(whole.0.max(whole.1)), 1.0].into_iter().fold(1.0, f64::min);
    let side = |v: u32| ((f64::from(v) * k / 2.0).round() as u32 * 2).max(16);
    Ok(Source { total: i.bytes, read, size: (side(whole.0), side(whole.1)), pictures: (u64::from(i.duration_ms) * u64::from(FPS)).div_ceil(1000).max(1) as u32 })
}
impl Source {
    fn clip(&self, pictures: u32) -> Result<Clip, String> { Clip::once(self.total, self.read.clone(), Want { wide: self.size.0, high: self.size.1, fps: FPS, pictures }) }
    fn next(&self, c: &mut Clip) -> Option<RgbImage> { c.picture().and_then(|b| RgbImage::from_raw(self.size.0, self.size.1, b)) }
}

fn item(d: &Device, id: &[u8; 32], open: bool) -> Result<Item, String> { library_of(d)?.read().get(id, open).filter(|i| i.media == 1).cloned().ok_or_else(|| "no such video".into()) }

/// Its first picture: who is in it has the numbers that are asked for.
pub fn first(d: &Device, id: &[u8; 32], open: bool) -> Result<RgbImage, String> {
    let s = source(d, &item(d, id, open)?, open)?;
    let mut c = s.clip(1)?;
    s.next(&mut c).ok_or_else(|| "this video could not be read".into())
}

/// `set` on its first picture, as a JPEG, and what was set.
pub fn preview(d: &Device, id: &[u8; 32], open: bool, set: &Value, others: &dyn Seen) -> Result<(Vec<u8>, Value), String> {
    let (img, here) = (first(d, id, open)?, crate::photos_portrait::people(d, id, open)?);
    let (mut f, said) = Film::of(set, &img, &here.people, others)?;
    let all: Vec<_> = here.people.iter().enumerate().map(|(n, p)| (n as u32 + 1, p.clone(), 1.0)).collect();
    Ok((still_of(&f.draw(&img, &all))?, said))
}

// each picture with who is in it, looked for while the ones before are drawn
type Next = Result<(RgbImage, Vec<Here>), String>;
fn follow(s: &Source, finder: &dyn Finder, to: &std::sync::mpsc::SyncSender<Next>) -> Result<(), String> {
    let (mut clip, mut f) = (s.clip(s.pictures)?, Follow::new(s.size.1 as f32 / s.size.0 as f32));
    let (mut held, mut ended) = (VecDeque::new(), false);
    loop {
        while let Some(here) = f.take(ended) {
            let Some(img) = held.pop_front() else { break };
            // (nobody waits for it any more)
            if to.send(Ok((img, here))).is_err() { return Ok(()); }
        }
        if ended { return Ok(()); }
        let Some(img) = s.next(&mut clip) else { ended = true; continue };
        let (w, h) = (s.size.0 as usize, s.size.1 as usize);
        let tiny = small(w, h, img.as_raw());
        let found = if f.wants(&tiny) { let found = finder.find(&Looked { w, h, rgb: img.as_raw() })?; found.check()?; Some(found) } else { None };
        f.add(found, tiny);
        held.push_back(img);
    }
}

// one is made at a time, and how far it is
#[derive(Default)]
struct One(Arc<Mutex<()>>);
impl commonty_app_device::sitting::OfSitting for One { const APP: &'static str = "photos"; }

/// The video drawn with `set` and saved beside it: the new one's id, and what
/// was set. `may` is asked before each picture and before it is saved, and
/// told how many are made, of how many.
pub fn save(d: &Device, id: &[u8; 32], open: bool, set: &Value, others: &dyn Seen, may: &(dyn Fn(u32, u32) -> Result<(), String> + Sync)) -> Result<Value, String> {
    let one = d.this_sitting().and_then(|s| s.memory(|o: &mut One| o.0.clone())).ok_or("locked")?;
    let _one = match one.try_lock() { Ok(g) => g, Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(), Err(_) => return Err("a video is being made already".into()) };
    let of = item(d, id, open)?;
    let s = source(d, &of, open)?;
    let here = crate::photos_portrait::people(d, id, open)?;
    let finder = crate::photos_portrait::finder(d)?;
    let img = { let mut c = s.clip(1)?; s.next(&mut c).ok_or("this video could not be read")? };
    let (mut drawn, said) = Film::of(set, &img, &here.people, others)?;
    let (mut last, mut seen_by, mut missing) = (img, None, 0);
    let made = std::thread::scope(|t| {
        let (to, from) = std::sync::mpsc::sync_channel::<Next>(2);
        let (s, finder) = (&s, &*finder);
        t.spawn(move || { if let Err(e) = follow(s, finder, &to) { let _ = to.send(Err(e)); } });
        film::film(Shape { wide: s.size.0, high: s.size.1, fps: FPS, pictures: s.pictures }, None, |n| {
            may(n, s.pictures)?;
            match from.recv() {
                Ok(next) => { let (img, here) = next?; last = drawn.draw(&img, &here.into_iter().map(|h| (h.number, h.person, h.sure)).collect::<Vec<_>>()); }
                // its pictures end before its sound: the last one stays
                Err(_) => { missing += 1; if missing > MISSING { return Err("this video could not be read to its end".into()); } }
            }
            if seen_by.is_none() { seen_by = Some(still_of(&last)?); }
            Ok(last.as_raw().clone())
        })
    })?;
    let made = remake::sound(&made, f64::from(s.pictures) / f64::from(FPS), s.total, s.read.clone())?;
    let new = keep(d, &of, made, &seen_by.unwrap_or_default(), &|| may(s.pictures, s.pictures))?;
    Ok(json!({ "id": hex::encode(new), "portrait": said }))
}

fn keep(d: &Device, of: &Item, made: Vec<u8>, picture: &[u8], may: &dyn Fn() -> Result<(), String>) -> Result<[u8; 32], String> {
    let p = library_of(d)?;
    let key = p.read().fp_key();
    let one = |here: bool, made: Vec<u8>| -> Result<(Added, bool), String> {
        let mut b = Sending::new(d);
        if here { b.kept_here(); }
        let _one = writer();
        let mut m = beside::made(&key, of, made, picture);
        // (a comparison reads what is stored, which may be on the boxes only)
        m.compared_with_none();
        let placed = p.read().place(&b, &mut m)?;
        let failed = |b: &Sending| b.boxes_failed.load(SeqCst);
        let ready = match store(&b, m, placed) { Ok(r) => r, Err(e) => return if failed(&b) { Ok((Added::Failed(e), true)) } else { Err(e) } };
        // as the other is now: it may have been hidden meanwhile, or be gone
        may()?;
        let of = p.read().get(&of.id, true).cloned().ok_or("no such video")?;
        let added = p.finish(&b, vec![ready.beside(&of)], now() as i64)?.pop().ok_or("nothing saved")?;
        Ok((added, failed(&b)))
    };
    // on this device where no box takes it: the next sync sends it
    let mut done = one(d.online.offline(), made.clone())?;
    if matches!(done, (Added::Failed(_), true)) { done = one(true, made)?; }
    match done.0 { Added::Entry { id, .. } => Ok(id), Added::Failed(e) => Err(e) }
}

// what the window's own is at
#[derive(Default)]
struct Job { of: [u8; 32], made: Arc<AtomicU32>, pictures: Arc<AtomicU32>, stop: Arc<std::sync::atomic::AtomicBool>, done: Option<Result<Value, String>>, on: bool }
impl commonty_app_device::sitting::OfSitting for Job { const APP: &'static str = "photos"; }

/// `{ id, portrait }` begins it; `{ id }` says how far it is, and what it
/// made; `stop` ends it. `{ id, portrait, preview }` is its first picture.
pub(crate) fn window(d: &Device, action: &Value, open: bool) -> Result<Value, String> {
    let (id, s) = (crate::photos::id(action)?, d.this_sitting().ok_or("locked")?);
    let grant = commonty_agent::proto::Grant::all();
    let set = &action["portrait"];
    if action["stop"] == true { s.memory(|j: &mut Job| if j.of == id { j.stop.store(true, SeqCst); }); }
    else if action["preview"] == true {
        use base64::Engine;
        let p = library_of(d)?;
        let (jpeg, _) = preview(d, &id, open, set, &crate::photos_agent::Screen::of(&p.read(), Store(d), &grant, id))?;
        return Ok(json!({ "jpeg": base64::engine::general_purpose::STANDARD.encode(jpeg) }));
    } else if !set.is_null() {
        item(d, &id, open)?;
        let (made, pictures, stop) = s.memory(|j: &mut Job| {
            if j.on { return None; }
            *j = Job { of: id, on: true, ..Job::default() };
            Some((j.made.clone(), j.pictures.clone(), j.stop.clone()))
        }).ok_or("locked")?.ok_or("a video is being made already")?;
        let set = set.clone();
        let began = d.behind("photos", move |s| {
            let d = s.device();
            let may = |n: u32, of: u32| {
                made.store(n, SeqCst);
                pictures.store(of, SeqCst);
                if stop.load(SeqCst) { return Err("stopped".into()); }
                d.photos_unlocked()?;
                library_of(d)?.read().check(&[id], open && d.hidden_open())
            };
            // (the window is told of a fault too, and is not left waiting)
            let work = || library_of(d).and_then(|p| { let lib = p.read(); save(d, &id, open, &set, &crate::photos_agent::Screen::of(&lib, Store(d), &commonty_agent::proto::Grant::all(), id), &may) });
            let done = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)).unwrap_or_else(|_| Err("the video could not be made".into()));
            s.memory(|j: &mut Job| { j.on = false; j.done = Some(done); });
        });
        if !began { s.memory(|j: &mut Job| j.on = false); return Err("locked".into()); }
    }
    s.memory(|j: &mut Job| {
        if j.of != id { return Ok(json!({ "making": false })); }
        if let Some(Err(e)) = &j.done { return Err(e.clone()); }
        Ok(json!({ "making": j.on, "made": j.made.load(SeqCst), "of": j.pictures.load(SeqCst), "id": j.done.as_ref().and_then(|d| d.as_ref().ok()).map(|v| v["id"].clone()) }))
    }).ok_or("locked")?
}

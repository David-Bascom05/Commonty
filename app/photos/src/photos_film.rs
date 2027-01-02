//! A memory as a short video (photos.md, Memories: the spec), made on this
//! computer and put into the library. Each photo is looked up again just
//! before it is drawn, and all of them once more when it is done: one that
//! was hidden, deleted or put away meanwhile is in none, so it is made again
//! without it. Nothing of it is on a disk but the video itself, sealed as
//! every photo is.
use crate::photos::{library_of, Bring, PhotosExt, Store};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::pack::Size;
use commonty_photos_render::show;
use commonty_photos_store::library::Upload;
use commonty_photos_store::{Added, Given};
use commonty_storage_ffmpeg::film;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

type Id = [u8; 32];

const FPS: u32 = 25;
// each photo's time, and how long it takes to go over into the next
const EACH: u32 = 80;
const OVER: u32 = 20;
/// The most photos of one video
pub const MOST: usize = 60;
// what became of a photo while the video was made
const GONE: &str = "a photo is no longer there";

#[derive(Clone, Default)]
struct Job { running: bool, stopped: bool, done: usize, total: usize, made: Option<String>, failed: Option<String> }
#[derive(Default)]
struct Making(Arc<Mutex<Job>>);
impl OfSitting for Making { const APP: &'static str = "photos"; }

/// What is asked for: these photos in this order, its name, and its music.
pub struct Asked { pub ids: Vec<Id>, pub title: String, pub music: Option<Vec<u8>>, pub size: (u32, u32) }

/// 1080 lines, lying or standing as most of its photos do.
pub fn size_for(device: &Device, ids: &[Id]) -> Result<(u32, u32), String> {
    let lib = library_of(device)?;
    let lib = lib.read();
    let tall = ids.iter().filter_map(|i| lib.get(i, false)).filter(|i| i.height > i.width).count();
    Ok(if tall * 2 > ids.len() { (1080, 1920) } else { (1920, 1080) })
}

// the photo as the person sees it: with its edits, and where those cannot be
// read not at all, never its original instead
pub(crate) fn drawn(device: &Device, id: &Id, size: (u32, u32)) -> Result<show::Slide, String> {
    let (lib, b) = (library_of(device)?, Store(device));
    let item = lib.read().get(id, false).cloned().ok_or(GONE)?;
    let picture = match crate::photos::whole_edit(device, &item)? {
        Some(edits) => crate::photos::edited_file(device, &item, &device.photos_original(&json!({ "id": hex::encode(id) }))?.1, &edits)?,
        None => lib.read().image(&b, Size::Screen, id, false)?,
    };
    show::slide(&picture, size.0, size.1)
}

/// Makes it and puts it into the library: its id. `go(photos done)` says
/// whether to go on.
pub fn make(device: &Device, asked: Asked, go: impl Fn(usize) -> bool) -> Result<Id, String> {
    let Asked { ids, title, music, size } = asked;
    let (wide, high) = size;
    let mut left_out: Vec<Id> = Vec::new();
    let made = loop {
        let there = crate::photos_memories::may_show(device)?;
        let now: Vec<Id> = ids.iter().filter(|i| there.contains(*i) && !left_out.contains(i)).copied().take(MOST).collect();
        if now.is_empty() { return Err("none of these photos can be in a video".into()); }
        let mut on: Option<(usize, show::Slide)> = None;
        let mut next: Option<show::Slide> = None;
        // the photo that stopped it
        let mut out: Option<Id> = None;
        let mut slide = |n: usize| -> Result<show::Slide, String> {
            if !go(n) { return Err("stopped".into()); }
            let r = if crate::photos_memories::may_show(device)?.contains(&now[n]) { drawn(device, &now[n], size) } else { Err(GONE.into()) };
            r.inspect_err(|_| out = Some(now[n]))
        };
        let shape = film::Shape { wide, high, fps: FPS, pictures: now.len() as u32 * EACH };
        let r = film::film(shape, music.clone(), |f| {
            let (n, t) = ((f / EACH) as usize, f % EACH);
            if on.as_ref().is_none_or(|(at, _)| *at != n) { on = Some((n, match next.take() { Some(s) => s, None => slide(n)? })); }
            let long = (EACH + OVER) as f32;
            // it came over the one before for OVER pictures already
            let coming = (t + OVER).checked_sub(EACH).filter(|_| n + 1 < now.len());
            if coming.is_some() && next.is_none() { next = Some(slide(n + 1)?); }
            let (_, s) = on.as_ref().ok_or("no photo")?;
            let over = coming.and_then(|c| next.as_ref().map(|s| (s, c as f32 / long, (c + 1) as f32 / (OVER + 1) as f32)));
            Ok(show::frame(s, (t + if n > 0 { OVER } else { 0 }) as f32 / long, over, wide, high))
        });
        match (r, out) {
            // one that cannot be shown is left out, and it begins again
            (Err(e), Some(i)) if go(0) => { eprintln!("photos: a video is made without a photo: {e}"); left_out.push(i); }
            (r, _) => {
                let bytes = r?;
                if !go(now.len()) { return Err("stopped".into()); }
                let there = crate::photos_memories::may_show(device)?;
                if now.iter().all(|i| there.contains(i)) { break bytes; }
            }
        }
    };
    let name: String = title.chars().map(|c| if c.is_control() || "/\\:*?\"<>|".contains(c) { ' ' } else { c }).take(80).collect();
    let name = if name.trim().is_empty() { "Memory" } else { name.trim() };
    let at = now() as i64;
    let up = Upload { name: format!("{name}.mp4"), bytes: made, from: Some("Memories".into()), modified: at, given: Given { taken: Some(at), ..Given::default() } };
    match device.photos_bring(vec![Bring::Whole(up)])?.0.pop().ok_or("the video was not added")?.0 {
        Added::Entry { id, .. } => Ok(id),
        Added::Failed(e) => Err(e),
    }
}

/// One under way for the window; `music` is a file the person picked in the
/// system's own dialog, never one the window names.
pub fn start(device: &Device, action: &Value, music: Option<PathBuf>) -> Result<Value, String> {
    device.photos_unlocked()?;
    let ids = action["ids"].as_array().ok_or("say its ids")?.iter().map(|i| i.as_str().and_then(commonty_photos_core::fingerprint::parse).ok_or("not a photo's id")).collect::<Result<Vec<Id>, _>>()?;
    let music = match music {
        None => None,
        Some(p) => {
            if std::fs::metadata(&p).map_err(|e| e.to_string())?.len() > film::MUSIC_MOST as u64 { return Err("that music is too long for a video".into()); }
            Some(std::fs::read(&p).map_err(|e| e.to_string())?)
        }
    };
    let asked = Asked { size: size_for(device, &ids)?, ids, title: action["title"].as_str().unwrap_or_default().into(), music };
    let job = jobs(device)?;
    {
        let mut j = job.lock().unwrap_or_else(|e| e.into_inner());
        if j.running { return Err("a video is being made already".into()); }
        *j = Job { running: true, total: asked.ids.len().min(MOST), ..Job::default() };
    }
    device.behind("photos", move |s| {
        let held = || job.lock().unwrap_or_else(|e| e.into_inner());
        let r = make(s.device(), asked, |n| { let mut j = held(); j.done = n; s.now() && !j.stopped });
        let mut j = held();
        j.running = false;
        match r { Ok(id) => j.made = Some(hex::encode(id)), Err(e) if !j.stopped => j.failed = Some(e), Err(_) => {} }
    });
    Ok(json!({ "started": true }))
}
/// A program's: of the best photos of these days.
pub fn program(device: &Device, from: &str, to: &str, title: Option<String>, music: Option<Vec<u8>>, go: impl Fn() -> bool) -> Result<Id, String> {
    use crate::photos_memories::{between, day, days_named};
    let (from, to) = (day(from)?, day(to)?);
    let ids = between(device, from, to, |_| true)?;
    if ids.is_empty() { return Err("no photos of those days".into()); }
    make(device, Asked { size: size_for(device, &ids)?, ids, title: title.unwrap_or_else(|| days_named(from, to)), music }, |_| go())
}
fn jobs(device: &Device) -> Result<Arc<Mutex<Job>>, String> { device.this_sitting().and_then(|s| s.memory(|m: &mut Making| m.0.clone())).ok_or_else(|| "locked".into()) }

/// The window's: make one with no music, how far it is, and stop it.
pub fn ask(device: &Device, action: &Value) -> Result<Value, String> {
    match action["do"].as_str() {
        Some("memoryVideo") => start(device, action, None),
        Some("memoryVideoStop") => { jobs(device)?.lock().unwrap_or_else(|e| e.into_inner()).stopped = true; Ok(json!({ "ok": true })) }
        _ => {
            let j = jobs(device)?.lock().unwrap_or_else(|e| e.into_inner()).clone();
            Ok(json!({ "can": commonty_storage_ffmpeg::still::available(), "running": j.running, "done": j.done, "total": j.total, "made": j.made, "failed": j.failed }))
        }
    }
}

//! Finding the people in a photo for Portrait (photos.md, Portrait: the spec):
//! for the editor's tab, `photos.faces` and `photos.edit`. It is done on this
//! device, by models it fetched once. What was found is in memory for the last
//! photos looked at, until the editor leaves, Hidden closes or the app locks;
//! it is stored only inside an edit the person saves. It says where somebody
//! is and never who.
use crate::photos::{library_of, PhotosExt, Store};
use commonty_ai_runtime::{fetch::{Fetch, Https}, list::ModelFile, store};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::found::{At, Person};
use commonty_photos_core::{pack::Size, portrait};
use commonty_photos_portrait::{find::{Finder, Models, Seen}, models::{File, ALL}};
use serde_json::{json, Value};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

type Key = [u8; 32];
type Once<T> = Arc<OnceLock<Result<T, String>>>;

/// How many photos' people are held at once: the oldest go
const MOST: usize = 2;

/// Who is in a photo, from the left, and what may be a blemish on each
pub struct Here { pub people: Vec<Person>, marks: Vec<Vec<[f32; 4]>> }

#[derive(Default)]
struct Looked {
    photos: VecDeque<(Key, Once<Arc<Here>>)>,
    // a test's, in the place of the models
    #[cfg(test)]
    finder: Option<Arc<dyn Finder>>,
}
impl OfSitting for Looked {
    const APP: &'static str = "photos";
}

/// The people in a photo the caller may see: who asks has checked that.
/// Looked for once, by one caller, while the others wait for the answer.
pub fn people(device: &Device, id: &Key, hidden: bool) -> Result<Arc<Here>, String> {
    let s = device.this_sitting().ok_or("locked")?;
    let one = s.memory(|m: &mut Looked| {
        if let Some((_, o)) = m.photos.iter().find(|(k, _)| k == id) { return o.clone(); }
        if m.photos.len() >= MOST { m.photos.pop_front(); }
        let o = Once::default();
        m.photos.push_back((*id, Once::clone(&o)));
        o
    }).ok_or("locked")?;
    let got = one.get_or_init(|| look(device, id, hidden)).clone();
    // one that failed is tried again
    if got.is_err() { s.memory(|m: &mut Looked| m.photos.retain(|(_, o)| !Arc::ptr_eq(o, &one))); }
    got
}

fn look(device: &Device, id: &Key, hidden: bool) -> Result<Arc<Here>, String> {
    // the models first: without them the photo is not read
    let finder = finder(device)?;
    // (a video's first picture, as it is made from)
    let film = library_of(device)?.read().get(id, hidden).is_some_and(|i| i.media == 1);
    let img = if film { crate::photos_portrait_film::first(device, id, hidden)? } else { commonty_photos_render::source(&library_of(device)?.read().image(&Store(device), Size::Screen, id, hidden)?)? };
    let found = finder.find(&Seen { w: img.width() as usize, h: img.height() as usize, rgb: img.as_raw() })?;
    found.check()?;
    let light = commonty_photos_render::light::Picture::of(&img);
    let marks = found.people.iter().map(|p| commonty_photos_render::portrait::marks(&light, p)).collect();
    Ok(Arc::new(Here { people: found.people, marks }))
}

/// The people in a picture of another photo, as it is shown: nothing of them
/// is held. Who asks has checked that the caller may see it.
pub fn people_in(device: &Device, img: &commonty_photos_render::RgbImage) -> Result<Vec<Person>, String> {
    let found = finder(device)?.find(&Seen { w: img.width() as usize, h: img.height() as usize, rgb: img.as_raw() })?;
    found.check()?;
    Ok(found.people)
}

// read for one photo and let go: 31 MB of files, a tenth of a second
pub(crate) fn finder(device: &Device) -> Result<Arc<dyn Finder>, String> {
    #[cfg(test)]
    if let Some(f) = device.this_sitting().and_then(|s| s.memory(|m: &mut Looked| m.finder.clone())).flatten() { return Ok(f); }
    let st = models(device)?;
    if !ALL.iter().all(|f| st.path(&file(f)).is_some()) { return Err("finding people needs a download first: open Portrait in the editor of Photos".into()); }
    // (each is checked against its hash as it is opened, and again as it is read)
    let bytes = ALL.iter().map(|f| std::fs::read(st.checked(&file(f)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())).collect::<Result<Vec<_>, String>>()?;
    let [faces, face, parts, body] = &bytes[..] else { return Err("a model is missing".into()) };
    Ok(Arc::new(Models::read([faces, face, parts, body])?))
}

fn file(f: &File) -> ModelFile { ModelFile { quant: "F32".into(), url: f.url.into(), sha256: f.sha256.into(), size: f.size, projector: None } }
fn models(device: &Device) -> Result<store::Store, String> { store::Store::new(&device.dir.join("models")).map_err(|e| e.to_string()) }

static GETTING: AtomicBool = AtomicBool::new(false);

/// Whether the models are here, and how much of them
fn state(device: &Device) -> Result<Value, String> {
    let st = models(device)?;
    let here = |f: &File| if st.path(&file(f)).is_some() { f.size } else { st.partial_len(&file(f)).min(f.size) };
    let ready = ALL.iter().all(|f| st.path(&file(f)).is_some());
    Ok(json!({ "ready": ready, "size": ALL.iter().map(|f| f.size).sum::<u64>(), "got": ALL.iter().map(here).sum::<u64>(), "getting": GETTING.load(Ordering::SeqCst) }))
}

// every file, each kept only if its bytes are the ones named
fn fetched(device: &Device, from: &dyn Fetch) -> Result<(), String> {
    let st = models(device)?;
    for f in &ALL { st.fetch(&file(f), from, &mut |_| {}).map_err(|e| e.to_string())?; }
    Ok(())
}

fn get(device: &Device) -> Result<(), String> {
    if GETTING.swap(true, Ordering::SeqCst) { return Ok(()); }
    let began = device.behind("photos", |s| {
        let done = fetched(s.device(), &Https::default());
        GETTING.store(false, Ordering::SeqCst);
        if let Err(e) = done { eprintln!("Photos: the models for Portrait: {e}"); }
    });
    if began { Ok(()) } else { GETTING.store(false, Ordering::SeqCst); Err("locked".into()) }
}

/// The editor left the photo, or Hidden closed (None: every photo)
pub fn leave(device: &Device, photo: Option<&Key>) {
    if let Some(s) = device.this_sitting() { s.memory(|m: &mut Looked| m.photos.retain(|(k, _)| photo.is_some_and(|p| p != k))); }
}

// the box round some places, as far as it is in the photo
fn round<'a>(at: impl Iterator<Item = &'a At>) -> Option<Value> {
    let (lo, hi) = at.fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), p| ([lo[0].min(p.x), lo[1].min(p.y)], [hi[0].max(p.x), hi[1].max(p.y)]));
    let n = |v: f32| (f64::from(v.clamp(0.0, 1.0)) * 10_000.0).round() / 10_000.0;
    let (x, y, w, h) = (n(lo[0]), n(lo[1]), n(hi[0]) - n(lo[0]), n(hi[1]) - n(lo[1]));
    let whole = |v: f64| (v * 10_000.0).round() / 10_000.0;
    (w > 0.0 && h > 0.0).then(|| json!({ "x": x, "y": y, "w": whole(w), "h": whole(h) }))
}
fn box_of(p: &Person) -> Value {
    json!({ "face": p.face.as_ref().and_then(|f| round(f.at.iter())), "body": p.body.as_ref().and_then(|b| round(b.at.iter().zip(&b.seen).filter(|(_, s)| **s > 0.5).map(|(a, _)| a))) })
}

/// `photos.faces`: each person's number, and where the face and body are
pub fn faces(here: &Here) -> Value {
    json!({ "people": here.people.iter().enumerate().map(|(i, p)| { let mut v = box_of(p); v["person"] = (i + 1).into(); v }).collect::<Vec<_>>() })
}

/// What the editor's tab asks; None where it is not about Portrait.
/// "portrait": the models' state, and the sliders there are. "portraitGet":
/// fetches the models. "portraitPeople": who is in the photo. "portraitLook":
/// the makeup in another photo, `id`, as a look. "portraitFilm": a video.
pub(crate) fn window(device: &Device, what: &str, action: &Value, hidden: bool) -> Option<Result<Value, String>> {
    matches!(what, "portrait" | "portraitGet" | "portraitPeople" | "portraitLook" | "portraitFilm").then(|| {
        if what == "portraitFilm" { return crate::photos_portrait_film::window(device, action, hidden); }
        if what == "portraitPeople" {
            let (i, p) = (crate::photos::id(action)?, library_of(device)?);
            let may = || p.read().check(&[i], device.hidden_open());
            may()?;
            let here = people(device, &i, hidden)?;
            // Hidden closed while they were looked for
            if let Err(e) = may() { leave(device, Some(&i)); return Err(e); }
            let all: Vec<Value> = here.people.iter().zip(&here.marks).enumerate().map(|(n, (p, marks))| { let mut v = box_of(p); v["person"] = (n + 1).into(); v["found"] = json!(p); v["marks"] = json!(marks); v }).collect();
            return Ok(json!({ "people": all }));
        }
        if what == "portraitLook" {
            let (id, lib) = (crate::photos::id(action)?, library_of(device)?);
            let grant = commonty_agent::proto::Grant::all();
            // as a program that was given them all: nothing of Hidden or Trash
            let img = commonty_photos_render::ask::Seen::other(&crate::photos_agent::Screen::of(&lib.read(), Store(device), &grant, id), &hex::encode(id))?;
            return commonty_photos_render::portrait::look_of(&img, &people_in(device, &img)?, None);
        }
        if what == "portraitGet" { get(device)?; }
        let mut said = state(device)?;
        #[cfg(test)]
        if device.this_sitting().and_then(|s| s.memory(|m: &mut Looked| m.finder.is_some())) == Some(true) { said["ready"] = true.into(); }
        said["sliders"] = portrait::SLIDERS.iter().map(portrait::Slider::said).collect();
        said["auto"] = json!(portrait::auto(50.0));
        said["shapes"] = commonty_photos_core::portrait_shapes::all().map(|(name, of, set)| json!({ "name": name, "of": of, "set": set })).collect();
        said["points"] = commonty_photos_core::portrait_points::all();
        said["looks"] = commonty_photos_core::portrait_looks::all().map(|(name, set)| json!({ "name": name, "set": set })).collect();
        Ok(said)
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use commonty_ai_runtime::fetch::FromFn;

    /// `f` in the place of the models, for this sitting
    #[cfg(unix)]
    pub fn finds(device: &Device, f: Arc<dyn Finder>) { device.this_sitting().unwrap().memory(|m: &mut Looked| m.finder = Some(f)).unwrap(); }
    /// The real models, from a folder that has them, in place of what `finds` put there
    #[cfg(unix)]
    pub fn real(device: &Device, folder: &std::path::Path) {
        device.this_sitting().unwrap().memory(|m: &mut Looked| { m.finder = None; m.photos.clear(); }).unwrap();
        let (st, from) = (models(device).unwrap(), folder.to_path_buf());
        for f in &ALL { st.fetch(&file(f), &FromFn(|_: &str| std::fs::read(from.join(f.name))), &mut |_| {}).unwrap(); }
    }
    /// Whether anything found is still in memory
    #[cfg(unix)]
    pub fn held(device: &Device) -> usize { device.this_sitting().map_or(0, |s| s.memory(|m: &mut Looked| m.photos.len()).unwrap_or(0)) }

    // a server that answers with other bytes: nothing is kept, so nothing is opened
    #[test]
    fn a_model_that_is_not_the_one_named_is_not_kept() {
        let dir = tempfile::tempdir().unwrap();
        let st = store::Store::new(dir.path()).unwrap();
        let f = file(&ALL[0]);
        let other = FromFn(|_: &str| Ok(vec![7u8; ALL[0].size as usize]));
        assert!(st.fetch(&f, &other, &mut |_| {}).is_err());
        assert!(st.path(&f).is_none() && st.checked(&f).is_err());
    }
}

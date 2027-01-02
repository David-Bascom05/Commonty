//! Selecting in a photo (photos.md, Selecting: the spec): the selections being
//! made in this sitting, by the editor and by programs, and the model that
//! finds things. One is held in memory until the app locks, belongs to who made
//! it and to the photo it was made on, and changes nothing of the photo.
use crate::photos::{library_of, PhotosExt};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_photos_core::{pack::Size, recipe::Point};
use commonty_photos_select::{Ask, Finder, How, Mask, Picture, Plain, Reading, Selecting, Texted, Why};
use serde_json::{json, Map, Value};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

type Key = [u8; 32];

/// Who makes a selection: the window, or a program by its path.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum By { Window, Program(String) }

/// The most selections, and photos read, held at once: the oldest go.
const MOST_MADE: usize = 32;
const MOST_READ: usize = 2;

struct Photo { picture: Picture, reading: Box<dyn Reading> }
type Once<T> = Arc<OnceLock<Result<T, String>>>;
struct Made { id: String, by: By, photo: Key, now: Arc<Mutex<Selecting>> }

#[derive(Default)]
struct Selections {
    made: VecDeque<Made>,
    read: VecDeque<(Key, Once<Arc<Photo>>)>,
    finder: Once<Arc<dyn Finder>>,
}
impl OfSitting for Selections {
    const APP: &'static str = "photos";
}

fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }
fn said(e: Why) -> String { e.to_string() }

// run by one caller, the others wait for its answer; one that failed is tried again
fn once<T: Clone>(device: &Device, slot: impl Fn(&mut Selections) -> Once<T>, again: impl Fn(&mut Selections, &Once<T>), make: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    let s = device.this_sitting().ok_or("locked")?;
    let one = s.memory(|m: &mut Selections| slot(m)).ok_or("locked")?;
    let got = one.get_or_init(make).clone();
    if got.is_err() { s.memory(|m: &mut Selections| again(m, &one)); }
    got
}

fn finder(device: &Device) -> Result<Arc<dyn Finder>, String> {
    once(device, |m| m.finder.clone(), |m, was| if Arc::ptr_eq(&m.finder, was) { m.finder = Once::default(); }, || Ok(model::open(device).unwrap_or_else(|| Arc::new(Plain))))
}

// the photo's screen picture, read once for all that is asked of it
fn read(device: &Device, id: &Key, hidden: bool) -> Result<Arc<Photo>, String> {
    let finder = finder(device)?;
    once(device, |m| {
        if let Some((_, r)) = m.read.iter().find(|(k, _)| k == id) { return r.clone(); }
        if m.read.len() >= MOST_READ { m.read.pop_front(); }
        let r = Once::default();
        m.read.push_back((*id, Once::clone(&r)));
        r
    }, |m, was| m.read.retain(|(_, r)| !Arc::ptr_eq(r, was)), || {
        let bytes = library_of(device)?.read().image(&crate::photos::Store(device), Size::Screen, id, hidden)?;
        let picture = commonty_photos_render::worked_on(&commonty_photos_render::source(&bytes)?)?;
        let reading = finder.read(&picture).map_err(said)?;
        Ok(Arc::new(Photo { picture, reading }))
    })
}

/// The editor opened the tool: the photo is read before anything is tapped.
fn begin(device: &Device, id: &Key, hidden: bool) -> Result<Arc<Photo>, String> { read(device, id, hidden) }

/// Whether text can be found here.
// (`photos_reader`, #2579, answers both of these once it is in)
fn reads_text(_device: &Device) -> bool { false }
// where the lines of text are in the photo as taken, read when they are asked for
fn lines(_device: &Device, _id: &Key, _hidden: bool) -> Result<Vec<[Point; 4]>, Why> { Err(Why::NeedsModel) }

// what a program or the window may say beside what photos-select asks for
// (`lines`: where the text is)
fn step(s: &mut Selecting, photo: &Photo, lines: &(dyn Fn() -> Result<Vec<[Point; 4]>, Why> + Sync), name: &str, v: &Value, how: How) -> Result<usize, String> {
    let yes = || if *v == true { Ok(()) } else { Err(format!("{name} takes true")) };
    let number = || v.as_f64().map(|n| n as f32).ok_or_else(|| format!("{name} takes a number"));
    match name {
        "invert" => { yes()?; s.invert() }
        "grow" => s.grow(number()?),
        "soften" => s.soften(number()?),
        "undo" => { yes()?; s.undo(); Ok(()) }
        _ => {
            let ask: Ask = serde_json::from_value(json!({ name: v })).map_err(|_| "say one of point, circle, box, outline, brush, ready, words, invert, grow, soften or undo")?;
            return s.ask(&Texted { reading: &*photo.reading, picture: &photo.picture, lines }, ask, how).map_err(said);
        }
    }.map_err(said)?;
    Ok(0)
}

/// What is asked done to `selection`, or to a new one. The photo is one the
/// caller may see: who asks has checked that. The answer, the mask, and the
/// shadow Remove takes with it.
pub fn select(device: &Device, by: &By, id: &Key, hidden: bool, selection: Option<&str>, how: Option<&str>, asked: &Map<String, Value>) -> Result<(Value, Mask, Option<Mask>), String> {
    let how = match how { None | Some("new") => How::New, Some("add") => How::Add, Some("take") => How::Take, _ => return Err("how is new, add or take".into()) };
    let mut all = asked.iter();
    let (Some((name, v)), None) = (all.next(), all.next()) else { return Err("one thing at a time".into()) };
    let (photo, s) = (read(device, id, hidden)?, device.this_sitting().ok_or("locked")?);
    let now = match selection {
        Some(n) => one(device, by, id, n)?,
        None => Arc::new(Mutex::new(Selecting::new(&hex::encode(id), photo.picture.clone()).map_err(said)?)),
    };
    let (found, mask) = {
        let mut now = held(&now);
        let found = step(&mut now, &photo, &|| lines(device, id, hidden), name, v, how)?;
        (found, now.mask().clone())
    };
    let name = match selection {
        Some(n) => n.to_string(),
        None => {
            let mut b = [0u8; 16];
            getrandom::getrandom(&mut b).map_err(|e| e.to_string())?;
            let name = hex::encode(b);
            s.memory(|m: &mut Selections| {
                if m.made.len() >= MOST_MADE { m.made.pop_front(); }
                m.made.push_back(Made { id: name.clone(), by: by.clone(), photo: *id, now });
            }).ok_or("locked")?;
            name
        }
    };
    let (w, h) = mask.size();
    let bounds = mask.bounds().map(|(x, y, bw, bh)| json!({ "x": x as f32 / w as f32, "y": y as f32 / h as f32, "w": bw as f32 / w as f32, "h": bh as f32 / h as f32 }));
    let shade = if mask.is_empty() { None } else { commonty_photos_render::shadow_of(&photo.picture, &mask)? };
    Ok((json!({ "selection": name, "found": found, "part": mask.part(), "box": bounds, "shadow": shade.is_some() }), mask, shade))
}

/// What the editor asks; None where it is not about a selection. `hidden`:
/// whether Hidden is open.
pub(crate) fn window(device: &Device, what: &str, action: &Value, hidden: bool) -> Option<Result<Value, String>> {
    matches!(what, "select" | "selecting" | "selectCut" | "selectModel" | "selectGet" | "asked").then(|| {
        if what == "selectGet" { model_get(device, action["words"] == true)?; }
        if matches!(what, "selectModel" | "selectGet") { return Ok(model_state(device)); }
        let i = crate::photos::id(action)?;
        let p = library_of(device)?;
        let may = || p.read().check(&[i], device.hidden_open());
        may()?;
        let said = match what {
            // `words`: what they need is read too, while the person types
            "selecting" => { let p = begin(device, &i, hidden)?; if action["words"] == true { p.reading.ahead(); } json!({ "ok": true }) }
            "select" => {
                let ask = action["ask"].as_object().ok_or("say what to select")?;
                let (mut said, mask, shade) = select(device, &By::Window, &i, hidden, action["selection"].as_str(), action["how"].as_str(), ask)?;
                said["mask"] = json!(mask);
                said["shadow"] = json!(shade);
                said
            }
            "selectCut" => {
                let r = crate::photos::recipe(&action["recipe"])?.unwrap_or_default();
                let mask = match action["selection"].as_str() { Some(n) => selected(device, &By::Window, &i, n)?, None => commonty_photos_render::stays(&r)? };
                let item = p.read().get(&i, hidden).cloned().ok_or("no such photo")?;
                // a new photo is in the library for everyone who sees it
                if item.hidden { return Err("take it out of Hidden first: the cut-out would not be hidden".into()); }
                let bytes = cut(device, &item, &mask, &r)?;
                may()?;
                let stem = item.name.rsplit_once('.').map_or(item.name.as_str(), |(s, _)| s);
                let up = || commonty_photos_store::library::Upload { name: format!("{stem} cut-out.png"), bytes: bytes.clone(), from: Some("added".into()), modified: item.taken, given: commonty_photos_store::Given { taken: Some(item.taken), ..Default::default() } };
                match crate::photos::added_whatever_answers(device, || Ok(crate::photos::Bring::Whole(up())))? {
                    commonty_photos_store::Added::Entry { id, .. } => json!({ "id": hex::encode(id) }),
                    commonty_photos_store::Added::Failed(e) => return Err(e),
                }
            }
            // what photos.edit would do, done to the editor's edit and not saved
            _ => {
                let mut r = crate::photos::recipe(&action["recipe"])?.unwrap_or_default();
                let said = crate::photos_agent::ask_window(device, &i, hidden, &mut r, action["tools"].as_object().ok_or("say what to do")?)?;
                json!({ "recipe": r, "said": said })
            }
        };
        // Hidden closed while it was looked for
        may()?;
        Ok(said)
    })
}

/// What is selected in a photo by itself, a PNG as large as the original has
/// it, with the edit's tools; of the screen's picture where this device cannot
/// draw the original.
pub(crate) fn cut(device: &Device, item: &commonty_photos_core::library::Item, mask: &Mask, r: &commonty_photos_core::recipe::Recipe) -> Result<Vec<u8>, String> {
    let (p, b) = (library_of(device)?, crate::photos::Store(device));
    let lib = p.read();
    let img = lib.original(&b, &item.id, false).and_then(|o| commonty_photos_render::source(&o)).or_else(|_| commonty_photos_render::source(&lib.image(&b, Size::Screen, &item.id, false)?))?;
    commonty_photos_render::cutout(&img, (item.width, item.height), r, mask)
}

// its maker's, on this photo; nobody else learns that there is one
fn one(device: &Device, by: &By, photo: &Key, id: &str) -> Result<Arc<Mutex<Selecting>>, String> {
    let s = device.this_sitting().ok_or("locked")?;
    let (of, now) = s.memory(|m: &mut Selections| m.made.iter().find(|o| o.id == id && o.by == *by).map(|o| (o.photo, o.now.clone()))).ok_or("locked")?.ok_or("no such selection: select again")?;
    if of != *photo { return Err(said(Why::OtherPhoto)); }
    Ok(now)
}

/// The mask of a selection, for the photo it was made on and no other.
pub fn selected(device: &Device, by: &By, photo: &Key, id: &str) -> Result<Mask, String> {
    let now = one(device, by, photo, id)?;
    let kept = held(&now).done();
    kept.mask(&hex::encode(photo)).cloned().map_err(said)
}

/// The editor left the photo, or Hidden closed (None: every photo): what was
/// read of it and the window's selections on it are let go.
pub fn leave(device: &Device, photo: Option<&Key>) {
    let Some(s) = device.this_sitting() else { return };
    s.memory(|m: &mut Selections| {
        m.read.retain(|(k, _)| photo.is_some_and(|p| p != k));
        m.made.retain(|o| photo.is_some_and(|p| *p != o.photo) || (photo.is_some() && o.by != By::Window));
    });
}

/// What the window shows of the model: whether this device can run it, and
/// how much of it is here.
pub fn model_state(device: &Device) -> Value { let mut s = model::state(device); s["text"] = json!(reads_text(device)); s }
/// Its download, or that of the one for words, begun behind the window or gone
/// on with.
pub fn model_get(device: &Device, words: bool) -> Result<(), String> { model::get(device, words) }

// on computers; a phone has no engine for it yet and finds by colour alone
#[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
mod model {
    use super::*;
    use commonty_ai_runtime::{fetch::Https, list::ModelFile, store::Store};
    use commonty_photos_look::{words::{self, Words}, Model, SHA256, SIZE, URL};
    use std::sync::atomic::{AtomicBool, Ordering};

    fn one(url: &str, sha256: &str, size: u64) -> ModelFile { ModelFile { quant: "F32".into(), url: url.into(), sha256: sha256.into(), size, projector: None } }
    fn file() -> ModelFile { one(URL, SHA256, SIZE) }
    // what finds by words comes by itself: it is four times as large, and a tap does without
    fn for_words() -> [ModelFile; 2] { [one(words::PIECES_URL, words::PIECES_SHA256, words::PIECES_SIZE), one(words::URL, words::SHA256, words::SIZE)] }
    fn files(words: bool) -> Vec<ModelFile> { if words { for_words().into() } else { vec![file()] } }
    fn store(d: &Device) -> Result<Store, String> { Store::new(&d.dir.join("models")).map_err(|e| e.to_string()) }
    fn threads() -> usize { std::thread::available_parallelism().map_or(1, |n| n.get()) }

    // only a file whose bytes were checked against its hash is opened
    fn opened<T>(s: &Store, files: &[ModelFile], open: impl FnOnce(&[std::path::PathBuf]) -> Result<T, Why>) -> Option<T> {
        for f in files { s.path(f)?; }
        let paths = files.iter().map(|f| s.checked(f).map_err(|e| e.to_string())).collect::<Result<Vec<_>, _>>();
        match paths.and_then(|p| open(&p).map_err(said)) {
            Ok(m) => Some(m),
            Err(e) => { eprintln!("Photos: the model for selecting: {e}"); None }
        }
    }
    fn open_words(s: &Store) -> Option<Words> { opened(s, &for_words(), |p| Words::open(&p[1], &p[0], threads())) }
    pub fn open(d: &Device) -> Option<Arc<dyn Finder>> {
        let (s, w) = (store(d).ok()?, store(d).ok()?);
        opened(&s, &[file()], |p| Model::open(&p[0], threads(), Box::new(move || open_words(&w)))).map(|m| Arc::new(m) as Arc<dyn Finder>)
    }

    // the one for taps, and the one for words
    static GETTING: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

    fn state_of(d: &Device, words: bool) -> Value {
        let (s, all) = (store(d).ok(), files(words));
        let here = |f: &ModelFile| s.as_ref().is_some_and(|s| s.path(f).is_some());
        let got: u64 = all.iter().map(|f| if here(f) { f.size } else { s.as_ref().map_or(0, |s| s.partial_len(f)) }).sum();
        json!({ "offered": true, "ready": all.iter().all(here), "size": all.iter().map(|f| f.size).sum::<u64>(), "got": got, "getting": GETTING[usize::from(words)].load(Ordering::SeqCst) })
    }
    pub fn state(d: &Device) -> Value {
        let mut v = state_of(d, false);
        v["words"] = state_of(d, true);
        v
    }

    pub fn get(d: &Device, words: bool) -> Result<(), String> {
        // words say where a thing is, and the other model where it ends
        if words && !state_of(d, false)["ready"].as_bool().unwrap_or(false) { get(d, false)?; }
        let getting = &GETTING[usize::from(words)];
        if getting.swap(true, Ordering::SeqCst) { return Ok(()); }
        let began = d.behind("photos", move |s| {
            let done = store(s.device()).and_then(|st| files(words).iter().try_for_each(|f| st.fetch(f, &Https::default(), &mut |_| {}).map(|_| ()).map_err(|e| e.to_string())));
            getting.store(false, Ordering::SeqCst);
            match done {
                // photos are read anew, with it
                Ok(()) => drop(s.memory(|m: &mut Selections| { m.finder = Once::default(); m.read.clear(); })),
                Err(e) => eprintln!("Photos: the model for selecting: {e}"),
            }
        });
        if began { Ok(()) } else { getting.store(false, Ordering::SeqCst); Err("locked".into()) }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        // as large as the model and under its name, but not the model
        #[test]
        fn a_model_file_that_does_not_match_its_hash_is_never_opened() {
            let dir = tempfile::tempdir().unwrap();
            let d = commonty_app_device::testing::alone(dir.path());
            let at = { store(&d).unwrap(); d.dir.join("models").join(SHA256) };
            std::fs::File::create(&at).unwrap().set_len(SIZE).unwrap();
            assert!(store(&d).unwrap().path(&file()).is_some(), "it is where the model is looked for");
            assert!(open(&d).is_none());
        }
        #[test]
        fn nor_is_one_for_words() {
            let dir = tempfile::tempdir().unwrap();
            let d = commonty_app_device::testing::alone(dir.path());
            let s = store(&d).unwrap();
            for f in for_words() { std::fs::File::create(d.dir.join("models").join(&f.sha256)).unwrap().set_len(f.size).unwrap(); }
            assert_eq!(state(&d)["words"]["ready"], true, "they are where the model is looked for");
            // (neither is read: a file of nothing but zeros would be refused by the engine, a list of them by its reader)
            let mut opened_any = false;
            assert!(opened(&s, &for_words(), |_| { opened_any = true; Ok(()) }).is_none() && !opened_any);
        }
    }
}
#[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
mod model {
    use super::*;
    pub fn open(_: &Device) -> Option<Arc<dyn Finder>> { None }
    pub fn state(_: &Device) -> Value { json!({ "offered": false, "ready": false, "words": { "offered": false, "ready": false } }) }
    pub fn get(_: &Device, _: bool) -> Result<(), String> { Err("this device cannot run it yet".into()) }
}

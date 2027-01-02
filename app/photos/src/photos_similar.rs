//! Finding series and copies on this device (docs/design/photos-similar.md):
//! a look of every photo, made once from the tiles behind the window, and a
//! closer look at those that may be one picture. Kept sealed on this device,
//! never in storage; gone once the person turns it off. It says which photos
//! belong together and changes none of them.
use crate::photos::Store;
use commonty_app_device::device::Device;
use commonty_photos_core::pack::{self, Size};
use commonty_photos_core::similar::{self, Closer, Copies, Look, Pair, Series, LOOK};
use commonty_photos_store::library::Locals;
use commonty_photos_store::{switches::SWITCHES, Blobs, Photos, Shared};
use serde_json::{json, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

type Id = [u8; 32];
const SWITCH: &str = "similar";
const LOOKS: &str = "looks";
const CLOSER: &str = "looks-closer";
// a screen picture is looked at this large: a blink is some pixels wide then
const LONG: u32 = 1024;
// kept this often while it goes on, and at the end
const KEEP_EACH: Duration = Duration::from_secs(60);
// a phone spends no data on it: it goes by the pictures it has here
const READS: bool = !cfg!(any(target_os = "android", target_os = "ios"));

/// What is known of the photos' looks; gone from memory with the library at a lock.
#[derive(Default)]
pub struct Looks {
    of: Mutex<Option<Known>>,
    making: AtomicBool,
    // counts what was looked at
    turn: AtomicU64,
    // the library and the looks that what shows as one was worked out from;
    // held while it is, so that an older answer never comes after a newer
    closed: Mutex<Option<(u64, u64)>>,
    // how alike two are, with the stamps of the looks it is of
    alike: Mutex<Alike>,
}
type Alike = HashMap<Pair, (Stamp, Stamp, f32)>;
#[derive(Default)]
struct Known { looks: HashMap<Id, (Look, Stamp)>, closer: BTreeMap<Pair, Closer> }
// of the pack its tile was in: another tile, another look
type Stamp = u64;

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }
fn stamp(name: &str, of: &str) -> Stamp {
    // FNV-1a: two that differ are told apart, by nobody who would fake one
    name.bytes().chain([0]).chain(of.bytes()).fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3))
}

const EACH: usize = 32 + 8 + LOOK;
const PAIR: usize = 64 + 1;

fn read(l: &Locals) -> Known {
    // one that does not read is made again
    let bytes = |name| l.get(name).ok().flatten().unwrap_or_default();
    let looks = bytes(LOOKS).as_chunks::<EACH>().0.iter().filter_map(|c| {
        Some((c[..32].try_into().ok()?, (Look::read(c[40..].try_into().ok()?)?, u64::from_le_bytes(c[32..40].try_into().ok()?))))
    }).collect();
    let closer = bytes(CLOSER).as_chunks::<PAIR>().0.iter().filter_map(|c| {
        let is = match c[64] { 0 => Closer::Same, 1 => Closer::Maybe, 2 => Closer::Other, _ => return None };
        Some(((c[..32].try_into().ok()?, c[32..64].try_into().ok()?), is))
    }).collect();
    Known { looks, closer }
}

fn keep(l: &Locals, k: &Known) -> Result<(), String> {
    l.put(LOOKS, &k.looks.iter().flat_map(|(id, (look, stamp))| id.iter().copied().chain(stamp.to_le_bytes()).chain(look.bytes()).collect::<Vec<_>>()).collect::<Vec<_>>())?;
    l.put(CLOSER, &k.closer.iter().flat_map(|((a, b), is)| a.iter().chain(b).copied().chain([*is as u8]).collect::<Vec<_>>()).collect::<Vec<_>>())
}

fn left(lib: &Photos, known: &Known) -> usize { lib.grid_packs().values().flat_map(|p| &p.1).filter(|id| !known.looks.contains_key(*id)).count() }

pub(crate) struct Seen<'a> { looks: &'a HashMap<Id, (Look, Stamp)>, alike: &'a Mutex<Alike> }
impl similar::Seen for Seen<'_> {
    fn look(&self, id: &Id) -> Option<&Look> { self.looks.get(id).map(|l| &l.0) }
    fn like(&self, a: &Id, b: &Id) -> f32 {
        let (Some((x, s)), Some((y, t))) = (self.looks.get(a), self.looks.get(b)) else { return 0.0 };
        if let Some((_, _, much)) = held(self.alike).get(&(*a, *b)).filter(|k| (k.0, k.1) == (*s, *t)) { return *much; }
        let much = similar::close(x, y);
        held(self.alike).insert((*a, *b), (*s, *t, much));
        much
    }
}

/// The groups there are by what is known now.
pub struct Found {
    pub series: Vec<Series>,
    pub copies: Vec<Copies>,
    /// photos not looked at yet
    pub left: usize,
}

impl Looks {
    // those of photos hidden, in Trash or gone are dropped, here and from the disk
    fn tidy(&self, lib: &Photos) -> Result<(), String> {
        // nor is one named in what shows as one
        lib.close(lib.closed().only(|id| lib.library().get(id).is_some_and(|i| !i.hidden)))?;
        let mut known = held(&self.of);
        let known = known.get_or_insert_with(|| read(&lib.locals()));
        let had = (known.looks.len(), known.closer.len());
        let there = |id: &Id| lib.library().get(id).is_some_and(|i| !i.hidden && i.trashed.is_none());
        known.looks.retain(|id, _| there(id));
        known.closer.retain(|(a, b), _| there(a) && there(b));
        held(&self.alike).retain(|(a, b), _| there(a) && there(b));
        if (known.looks.len(), known.closer.len()) != had { self.turn.fetch_add(1, Ordering::SeqCst); }
        if (known.looks.len(), known.closer.len()) == had { Ok(()) } else { keep(&lib.locals(), known) }
    }

    /// Looks at what it has not looked at, one pack and then one pair at a
    /// time. One such pass at a time; `on` says whether to go on, and `quiet`
    /// waits while the window asks for pictures.
    pub fn make(&self, lib: &Shared, b: &dyn Blobs, reads: bool, on: impl Fn() -> bool, quiet: impl Fn()) -> Result<(), String> {
        if self.making.swap(true, Ordering::SeqCst) { return Ok(()); }
        let done = self.missing(lib, b, reads, &on, &quiet);
        self.making.store(false, Ordering::SeqCst);
        done
    }

    fn missing(&self, lib: &Shared, b: &dyn Blobs, reads: bool, on: &impl Fn() -> bool, quiet: &impl Fn()) -> Result<(), String> {
        let lib = || lib.read();
        self.tidy(&lib())?;
        let mut kept = Instant::now();
        let mut keep_now = |last: bool| -> Result<(), String> {
            if !last && kept.elapsed() < KEEP_EACH { return Ok(()); }
            kept = Instant::now();
            // one hidden meanwhile is not among what is kept
            self.tidy(&lib())?;
            held(&self.of).as_ref().map_or(Ok(()), |k| keep(&lib().locals(), k))
        };
        let packs = lib().grid_packs();
        let mut new = false;
        for (name, (of, ids)) in packs.iter().rev() {
            let stamp = stamp(name, of);
            let wanted: Vec<&Id> = match held(&self.of).as_ref() {
                Some(k) => ids.iter().filter(|id| k.looks.get(*id).is_none_or(|l| l.1 != stamp)).collect(),
                None => return Ok(()),
            };
            if wanted.is_empty() { continue; }
            quiet();
            if !on() { return Ok(()); }
            // a slow box holds up nobody: this is the library as it was, held by none
            let as_was = lib();
            let bytes = match as_was.pack_held(name) {
                Some(b) => b,
                None if reads => match as_was.pack_ahead(b, name) { Ok(b) => b, Err(_) => continue }, // asked again at the next pass
                None => continue,
            };
            let Ok(table) = pack::table(&bytes) else { continue };
            let made: Vec<(Id, Look)> = table.into_iter().filter(|(id, _)| wanted.contains(&id)).filter_map(|(id, r)| Some((id, commonty_photos_render::look(&bytes[r])?))).collect();
            if !on() { return Ok(()); }
            if let Some(k) = held(&self.of).as_mut() {
                // a tile made again is another picture: its pairs are looked at again
                k.closer.retain(|(a, b), _| !made.iter().any(|(id, _)| id == a || id == b));
                k.looks.extend(made.into_iter().map(|(id, l)| (id, (l, stamp))));
            }
            new = true;
            self.turn.fetch_add(1, Ordering::SeqCst);
            keep_now(false)?;
        }
        let pairs = {
            let as_was = lib();
            let known = held(&self.of).as_ref().map(|k| (k.looks.clone(), k.closer.clone()));
            let Some((looks, closer)) = known else { return Ok(()) };
            similar::pairs(as_was.library(), &Seen { looks: &looks, alike: &self.alike }).into_iter().filter(|p| !closer.contains_key(p)).collect::<Vec<_>>()
        };
        let mut last: Option<(Id, commonty_photos_core::alike::Grey)> = None;
        for (a, z) in pairs {
            quiet();
            if !on() { return Ok(()); }
            let as_was = lib();
            let grey = |id: &Id| {
                let screen = match as_was.screen_local(id, Size::Screen) { Some(s) => s.to_vec(), None if reads => as_was.image(b, Size::Screen, id, false).ok()?, None => return None };
                commonty_photos_render::grey(&screen, LONG).ok()
            };
            let first = match last.take() { Some((id, g)) if id == a => Some(g), _ => grey(&a) };
            let Some(first) = first else { continue };
            if let Some(other) = grey(&z) {
                let is = similar::same(&first, &other);
                if let Some(k) = held(&self.of).as_mut() { k.closer.insert((a, z), is); }
                new = true;
                keep_now(false)?;
            }
            last = Some((a, first));
        }
        if new { keep_now(true)?; }
        Ok(())
    }

    pub fn found(&self, lib: &Photos) -> Found {
        let mut known = held(&self.of);
        let known = known.get_or_insert_with(|| read(&lib.locals()));
        let seen = Seen { looks: &known.looks, alike: &self.alike };
        let left = left(lib, known);
        Found { series: similar::series(lib.library(), &seen), copies: similar::copies(lib.library(), &known.closer), left }
    }

    /// How many photos were not looked at yet.
    pub(crate) fn found_left(&self, lib: &Photos) -> usize { left(lib, held(&self.of).get_or_insert_with(|| read(&lib.locals()))) }

    /// `f` with what is known now: the looks, and which pairs are one picture.
    pub(crate) fn known<T>(&self, lib: &Photos, f: impl FnOnce(&Seen, &BTreeMap<Pair, Closer>) -> T) -> T {
        let mut known = held(&self.of);
        let known = known.get_or_insert_with(|| read(&lib.locals()));
        f(&Seen { looks: &known.looks, alike: &self.alike }, &known.closer)
    }

    /// `f` once for each library and looks there are, one at a time, while
    /// it is `wanted`. False where nothing is another.
    pub(crate) fn closing(&self, lib: &Shared, wanted: impl Fn() -> bool, f: impl FnOnce(&Photos, &Seen) -> Result<bool, String>) -> Result<bool, String> {
        let mut last = held(&self.closed);
        let p = lib.read();
        let now = (p.turn(), self.turn.load(Ordering::SeqCst));
        if *last == Some(now) || !wanted() { return Ok(false); }
        let looks = held(&self.of).get_or_insert_with(|| read(&p.locals())).looks.clone();
        let did = f(&p, &Seen { looks: &looks, alike: &self.alike })?;
        *last = Some(now);
        Ok(did)
    }

    /// All of it, here and from the disk, and the timeline is as it was.
    pub fn forget(&self, lib: &Photos) -> Result<(), String> {
        let mut last = held(&self.closed);
        *last = None;
        lib.close(Default::default())?;
        let l = &lib.locals();
        *held(&self.of) = None;
        held(&self.alike).clear();
        for name in [LOOKS, CLOSER] { if l.get(name)?.is_some_and(|b| !b.is_empty()) { l.put(name, &[])?; } }
        Ok(())
    }
}

/// Whether the person wants it: never by itself before its switch is on the page.
pub(crate) fn wanted(device: &Device) -> bool { SWITCHES.iter().any(|s| s.key == SWITCH && s.built) && crate::photos_switches::on(device, SWITCH) }

/// The pass behind the window, for this sitting.
pub fn pass(device: &Device, lib: &Shared, looks: &Looks, quiet: impl Fn()) {
    let Some(s) = device.this_sitting() else { return };
    if !wanted(device) { return; }
    crate::photos_series::close(device, lib, looks);
    // asked now and then: a switch is a read of its own
    let asked = Mutex::new((Instant::now(), true));
    let on = || {
        if !s.now() { return false; }
        let mut a = held(&asked);
        if a.0.elapsed() > Duration::from_secs(5) { *a = (Instant::now(), wanted(device)); }
        a.1
    };
    if let Err(e) = looks.make(lib, &Store(device), READS, on, quiet) { eprintln!("photos: looks not kept: {e}"); }
    if s.now() && !wanted(device) { if let Err(e) = looks.forget(&lib.read()) { eprintln!("photos: looks not deleted: {e}"); } }
    crate::photos_series::close(device, lib, looks);
}

/// Turned off: nothing of it stays, and the timeline shows every photo.
pub fn off(device: &Device) -> Result<(), String> {
    if !crate::photos::used_here(device) { return Ok(()); }
    crate::photos::with_looks(device, |lib, looks| looks.forget(&lib.read()))?;
    device.tell_page("photos");
    Ok(())
}

/// The groups there are, for the window.
pub fn groups(looks: &Looks, lib: &Photos) -> Value {
    let hex = |ids: &[Id]| ids.iter().map(hex::encode).collect::<Vec<_>>();
    let f = looks.found(lib);
    json!({
        "series": f.series.iter().map(|s| json!({ "ids": hex(&s.ids), "top": hex::encode(s.best), "sure": s.sure })).collect::<Vec<_>>(),
        "copies": f.copies.iter().map(|c| json!({ "ids": hex(&c.ids), "top": hex::encode(c.ids[0]), "sure": c.sure })).collect::<Vec<_>>(),
        "left": f.left,
    })
}

/// What follows a change to photos: nothing is kept of one that is not shown.
pub(crate) fn after(a: &crate::photos_after::After) -> Result<(), String> { crate::photos::parts(a.device)?.of::<Looks>().tidy(&a.lib.read()) }

impl crate::photos_parts::Part for Looks {
    fn locked(&self) { *held(&self.of) = None; }
    // (never of a hidden one)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, id: &[u8; 32]) -> bool { held(&self.of).as_ref().is_some_and(|k| k.looks.contains_key(id) || k.closer.keys().any(|(a, b)| a == id || b == id)) }
}

#[cfg(all(test, unix, not(target_os = "android")))]
pub(crate) mod tests {
    use commonty_photos_store::facts::Facts;
    use super::*;
    use commonty_photos_store::{library::Upload, Added};
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    pub(crate) struct Mem(Mutex<BTreeMap<String, Vec<u8>>>, AtomicUsize);
    impl Blobs for Mem {
        fn get(&self, n: &str) -> Result<Vec<u8>, String> { self.1.fetch_add(1, Ordering::SeqCst); held(&self.0).get(n).cloned().ok_or(format!("no {n}")) }
        fn put(&self, n: &str, b: &[u8]) -> Result<(), String> { held(&self.0).insert(n.into(), b.to_vec()); Ok(()) }
        fn delete(&self, n: &str) -> Result<(), String> { held(&self.0).remove(n); Ok(()) }
        fn list(&self, p: &str) -> Result<Vec<(String, String)>, String> { Ok(held(&self.0).iter().filter(|(n, _)| n.starts_with(p)).map(|(n, b)| (n.clone(), b.len().to_string())).collect()) }
        fn age(&self) -> Option<i64> { Some(0) }
    }
    pub(crate) const T: i64 = 1_790_000_000;

    // a made-up view of soft hills, seen from `x` further on
    fn view(seed: u32, x: u32, w: u32, h: u32, quality: u8) -> Vec<u8> {
        let img = image::RgbImage::from_fn(1600, 1200, |px, py| {
            let (fx, fy) = ((px + x) as f32, py as f32);
            let s = seed as f32;
            let hill = 500.0 + 160.0 * (fx / (170.0 + 40.0 * s) + s).sin() + 60.0 * (fx / 61.0 + 2.0 * s).cos();
            let grain = ((px + x) / 9 * 31 + py / 9 * 17) % 23;
            let v = if fy < hill { [90 + (fy / 12.0) as u8, 130, 200 - (20.0 * s) as u8] } else { [60 + (40.0 * s) as u8, 150 - (fy / 14.0) as u8, 70] };
            image::Rgb(v.map(|c: u8| c.saturating_add(grain as u8)))
        });
        let img = image::imageops::resize(&img, w, h, image::imageops::FilterType::Triangle);
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality).encode_image(&img).unwrap();
        out
    }
    pub(crate) fn open(dir: &std::path::Path, facts: &Facts) -> Photos { Photos::open(dir, [1; 32], [2; 32], facts.clone()).unwrap() }
    pub(crate) struct World { pub dir: tempfile::TempDir, pub facts: Facts, pub p: Shared, pub b: Mem, pub ids: Vec<Id> }
    // three of one moment, another view, and the first again as a chat sends it
    pub(crate) fn world() -> World {
        let (dir, b) = (tempfile::tempdir().unwrap(), Mem::default());
        let facts = Facts::alone(&dir.path().join("records")).unwrap();
        let mut p = open(dir.path(), &facts);
        let ups: Vec<Upload> = [(view(1, 0, 1600, 1200, 92), T), (view(1, 30, 1600, 1200, 92), T + 2), (view(1, 55, 1600, 1200, 92), T + 4), (view(3, 0, 1600, 1200, 92), T + 5), (view(1, 0, 1000, 750, 75), T + 90_000)]
            .into_iter().enumerate().map(|(n, (bytes, at))| Upload { name: format!("{n}.jpg"), bytes, from: None, modified: at, given: Default::default() }).collect();
        let ids = p.add(&b, ups, T).unwrap().iter().map(|a| match a { Added::Entry { id, .. } => *id, _ => panic!("not added") }).collect();
        World { dir, facts, p: Shared::new(p), b, ids }
    }
    impl World {
        pub(crate) fn make(&self, l: &Looks) { l.make(&self.p, &self.b, true, || true, || ()).unwrap(); }
        pub(crate) fn is(&self, ids: &[Id]) -> Vec<usize> { ids.iter().map(|i| self.ids.iter().position(|j| i == j).unwrap()).collect() }
    }

    #[test]
    fn a_series_and_a_copy_are_found_once_and_known_after_a_restart() {
        let w = world();
        let l = Looks::default();
        assert_eq!(l.found(&w.p.read()).left, 5);
        w.make(&l);
        let f = l.found(&w.p.read());
        assert_eq!(f.series.iter().map(|s| w.is(&s.ids)).collect::<Vec<_>>(), [vec![0, 1, 2]]);
        assert_eq!(f.copies.iter().map(|s| w.is(&s.ids)).collect::<Vec<_>>(), [vec![0, 4]], "the one with more pixels first");
        assert_eq!(f.left, 0);
        // nothing is read or made a second time, nor after a restart
        let asked = w.b.1.load(Ordering::SeqCst);
        w.make(&l);
        let (again, l) = (Shared::new(open(w.dir.path(), &w.facts)), Looks::default());
        l.make(&again, &w.b, true, || true, || ()).unwrap();
        assert_eq!(w.b.1.load(Ordering::SeqCst), asked);
        assert_eq!(l.found(&again.read()).series, f.series);
        assert_eq!(l.found(&again.read()).copies, f.copies);
    }

    #[test]
    fn nothing_known_of_a_hidden_photo_stays() {
        let w = world();
        let l = Looks::default();
        w.make(&l);
        w.p.write().change(&w.b, &w.ids[0], T + 1, |l| l.hide(&w.ids[0], true)).unwrap();
        // even before it is tidied it is in no group
        let f = l.found(&w.p.read());
        assert_eq!(f.series.iter().map(|s| w.is(&s.ids)).collect::<Vec<_>>(), [vec![1, 2]]);
        assert!(f.copies.is_empty());
        w.make(&l);
        let kept = read(&open(w.dir.path(), &w.facts).locals());
        assert!(!kept.looks.contains_key(&w.ids[0]) && !kept.closer.keys().any(|p| p.0 == w.ids[0] || p.1 == w.ids[0]));
        assert_eq!(kept.looks.len(), 4);
        assert!(!held(&l.alike).is_empty() && !held(&l.alike).keys().any(|p| p.0 == w.ids[0] || p.1 == w.ids[0]));
    }

    #[test]
    fn how_alike_two_are_is_worked_out_once_for_the_looks_they_have() {
        let w = world();
        let l = Looks::default();
        w.make(&l);
        let first = l.found(&w.p.read()).series;
        // what is kept is what is answered
        for v in held(&l.alike).values_mut() { v.2 = 0.0; }
        assert!(l.found(&w.p.read()).series.is_empty());
        // another look of one of them, and it is worked out again
        for k in held(&l.of).as_mut().unwrap().looks.values_mut() { k.1 ^= 1; }
        assert_eq!(l.found(&w.p.read()).series, first);
    }

    #[test]
    fn forgotten_nothing_of_it_is_left_and_a_phone_reads_nothing_for_it() {
        let w = world();
        let l = Looks::default();
        w.make(&l);
        l.forget(&w.p.read()).unwrap();
        let kept = read(&open(w.dir.path(), &w.facts).locals());
        assert!(kept.looks.is_empty() && kept.closer.is_empty());
        assert_eq!(l.found(&w.p.read()).left, 5);
        // a device that has none of the pictures
        let other = tempfile::tempdir().unwrap();
        let mut p = open(other.path(), &Facts::alone(&other.path().join("records")).unwrap());
        p.refresh(&w.b).unwrap();
        let (p, asked) = (Shared::new(p), w.b.1.load(Ordering::SeqCst));
        Looks::default().make(&p, &w.b, false, || true, || ()).unwrap();
        assert_eq!(w.b.1.load(Ordering::SeqCst), asked);
    }
}

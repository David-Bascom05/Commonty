//! The look at the library behind the window (docs/design/photos-search.md):
//! the one runner of Photos. It looks at each photo's tile for what it
//! shows, the newest first, then takes a few pictures out of each video, and
//! then gives the text in them (photos_reader.rs) and People
//! (photos_people_look.rs) their turns. What it learns is an
//! index in storage, sealed as the photos are, which the person's other
//! devices read: each photo is looked at once. It rests as long as it works,
//! gives way while the window asks for pictures, and ends with the lock.
use crate::photos::{library_of, parts, tile, shown_as, Store};
use crate::photos_after::{After, Now};
use crate::photos_glance::Glances;
use crate::photos_parts::Part;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_app_looks as looks;
use commonty_looks::index::{self, Index, Model, Row, FULL};
use commonty_photos_core::library::Item;
use commonty_photos_core::pack::Size;
use commonty_photos_store::{Blobs, Photos};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

type Id = [u8; 32];

/// Its switch (the store's switches.rs)
pub const KEY: &str = "looks";
/// Where its index is, in storage
const AT: &str = "photos/l";
/// Who looks at the library now, of the person's devices
const WHO: &str = "photos/looking";

/// How often it is asked whether there is a new photo
const EVERY: Duration = Duration::from_secs(20);
#[cfg(not(test))]
fn every() -> Duration { EVERY }
#[cfg(test)]
fn every() -> Duration { if crate::e2e_look::AS_IN_THE_APP.load(Ordering::SeqCst) { EVERY } else { Duration::from_millis(50) } }
/// What was learned is kept at least this often
const KEPT: Duration = Duration::from_secs(20);
/// The window asked for no picture for so long: the person looks at none come in
pub(crate) const QUIET: Duration = Duration::from_millis(400);
/// People's turn is this long before new photos are asked after again
pub(crate) const PEOPLE: Duration = Duration::from_secs(60);
/// So many new photos one device looks at without asking who looks: a few at once cost nothing twice
pub(crate) const FEW: usize = 64;
/// How long a device says it looks, each time
const SAID: u64 = 10 * 60;
/// Below this much battery nothing is looked at, in percent
const LOW: u8 = 30;
/// How long it rests once the processor had to slow down
const COOL: Duration = Duration::from_secs(60);
/// Pictures taken out of a video, beside its first: in the middle of as many equal parts
const FRAMES: u64 = 4;
/// So many marks of the state: a video that was looked at through those, not by its first picture alone
const THROUGH: u64 = 1;

#[derive(Default)]
pub(crate) struct Here {
    /// what searches use, as it was last learned; None: nothing is known
    shown: Mutex<Option<Arc<Index>>>,
    /// what the runner changes, held while it does
    work: Mutex<Option<Index>>,
    going: AtomicBool,
}

fn held<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(PoisonError::into_inner) }

impl Part for Here {
    fn locked(&self) { *held(&self.shown) = None; *held(&self.work) = None; }
    // (never Hidden's)
    fn hidden_closed(&self) {}
    #[cfg(test)]
    fn holds(&self, id: &Id) -> bool { held(&self.shown).as_ref().is_some_and(|i| i.any(id)) }
}

impl Here {
    /// What searches find in
    pub(crate) fn index(&self) -> Option<Arc<Index>> { held(&self.shown).clone() }
}

fn model() -> Model { looks::files().model() }
pub(crate) fn on(device: &Device) -> bool { crate::photos_switches::on(device, KEY) }

/// Which picture of it is looked at: another once it is edited
fn state_of(i: &Item) -> u64 { shown_as(i).map_or(0, |t| t as u64) }
fn seen(index: &Index, i: &Item) -> bool { index.has(&i.id, state_of(i)) || (i.media == 1 && index.has(&i.id, THROUGH)) }
/// What may be looked at: never what is hidden or in Trash, and only what has a picture
fn may(lib: &Photos) -> Vec<&Item> { of_these(lib, |_| true) }
// (whether there is a picture is asked last: it is the slow one, and most were looked at long ago)
fn of_these(lib: &Photos, which: impl Fn(&Item) -> bool) -> Vec<&Item> { lib.timeline().into_iter().filter(|i| !i.hidden && which(i) && lib.has_tile(&i.id)).collect() }

fn newest(mut all: Vec<&Item>) -> Vec<Item> {
    all.sort_unstable_by_key(|i| std::cmp::Reverse((i.taken, i.id)));
    all.into_iter().cloned().collect()
}

/// Begun at an unlock; it goes on until the lock, and asks now and then whether there is something new
pub fn watch(device: &Device) {
    if !looks::possible(device) { return; }
    let Ok(here) = parts(device).map(|p| p.of::<Here>()) else { return };
    if here.going.swap(true, Ordering::SeqCst) { return; }
    let mine = here.clone();
    let began = device.behind("photos", move |s| {
        let mut said = String::new();
        while s.now() {
            // once each: a computer without a network says so all day
            match turn(s, &mine) {
                Err(e) if s.now() && e != said => { eprintln!("photos: the look at the library waits: {e}"); said = e; }
                Err(_) => {}
                // (new ones came in between, and the rest is still to be looked at)
                Ok(true) => { said.clear(); continue; }
                Ok(false) => said.clear(),
            }
            rest(s, every());
        }
        mine.going.store(false, Ordering::SeqCst);
    });
    if !began { here.going.store(false, Ordering::SeqCst); }
}

// asleep, but no longer than the sitting
fn rest(s: &Sitting, long: Duration) {
    let until = Instant::now() + long;
    while s.now() {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() { return; }
        std::thread::sleep(left.min(Duration::from_millis(200)));
    }
}

/// One turn: what there is to look at now. Whether there is more
pub(crate) fn turn(s: &Sitting, here: &Here) -> Result<bool, String> {
    let d = s.device();
    let mut more = false;
    if on(d) {
        refresh(d, here)?;
        // (the first time all of them, with the library whole: what was hidden on a device that did not say)
        sweep(d, here)?;
        more = photos(s, here)?;
        if !more { videos(s, here)?; }
    }
    // (the person's own come first)
    let family = if more { Ok(()) } else { crate::photos_family_find::pass(s, on(d)) };
    let text = if more { Ok(()) } else { crate::photos_reader::turn(s) };
    people(s)?;
    text?;
    family?;
    Ok(more)
}

/// With the index as storage has it, and `shown` after it
fn with<T>(device: &Device, here: &Here, f: impl FnOnce(&mut Index, &dyn Blobs) -> Result<T, String>) -> Result<T, String> {
    let b = Store(device);
    let mut work = held(&here.work);
    let index = work.get_or_insert_with(|| Index::new(AT, model()));
    let done = f(index, &b);
    *held(&here.shown) = device.this_sitting().map(|_| Arc::new(index.clone()));
    done
}

fn refresh(device: &Device, here: &Here) -> Result<(), String> {
    let b = Store(device);
    let first = here.index().is_none();
    let changed = {
        let mut work = held(&here.work);
        let index = work.get_or_insert_with(|| Index::new(AT, model()));
        index.renew(&b)?
    };
    if first {
        index::retired(&b, AT, commonty_looks::models::RETIRED)?;
    }
    if first || changed { with(device, here, |_, _| Ok(()))?; }
    Ok(())
}

/// Numbers are kept of photos that may be found alone, as they are now. Nothing is taken away while some of the library is not read
fn sweep(device: &Device, here: &Here) -> Result<(), String> {
    let lib = library_of(device)?.read();
    if lib.unread() > 0 { return Ok(()); }
    let there: std::collections::HashMap<Id, (u64, bool)> = lib.timeline().into_iter().filter(|i| !i.hidden).map(|i| (i.id, (state_of(i), i.media == 1))).collect();
    let keep = |id: &Id, state: u64| there.get(id).is_some_and(|(now, video)| *now == state || (*video && state == THROUGH));
    let stale = here.index().is_some_and(|i| i.each().any(|(id, state)| !keep(id, state)));
    if stale { with(device, here, |i, b| i.sweep(b, &keep).map(drop))?; }
    Ok(())
}

/// Photos that were hidden, deleted or taken to Trash are found no more at once, and their numbers go from storage
pub(crate) fn after(a: &After) -> Result<(), String> {
    let here = parts(a.device)?.of::<Here>();
    if matches!(a.now, Now::Shown | Now::Restored) { return Ok(()); }
    {
        let mut shown = held(&here.shown);
        let Some(now) = shown.as_mut() else { return Ok(()) };
        let ids: BTreeSet<Id> = a.ids.iter().copied().filter(|i| now.any(i)).collect();
        if ids.is_empty() { return Ok(()); }
        Arc::make_mut(now).without(&ids);
    }
    let ids: BTreeSet<Id> = a.ids.iter().copied().collect();
    a.device.behind("photos", move |s| {
        let gone = |i: &mut Index, b: &dyn Blobs| i.sweep(b, &|id, _| !ids.contains(id)).map(drop);
        if let Err(e) = with(s.device(), &here, gone) { eprintln!("photos: what was learned of photos that are gone is not all deleted yet: {e}"); }
    });
    Ok(())
}

/// The switch is off: nothing is found by its looks, on any device, and the model goes from this one
pub(crate) fn forget(device: &Device) -> Result<(), String> {
    let here = parts(device)?.of::<Here>();
    *held(&here.shown) = None;
    looks::remove(device)?;
    crate::photos_family_find::forget(device);
    let mut work = held(&here.work);
    *work = None;
    index::clear(&Store(device), AT)?;
    Ok(())
}

// ---- who looks ----

#[derive(Serialize, Deserialize, Default)]
struct Who { by: String, until: u64 }

/// Whether this device is the one that looks, and says so. Another's word holds until its time is over, and a device
/// whose clock is wrong for no longer than that either
pub(crate) fn mine(device: &Device) -> Result<bool, String> {
    let (me, now) = (device_mark(device)?, commonty_app_device::device::now());
    let mut is = false;
    Store(device).update(WHO, |_, _, mine| Some(mine.to_vec()), &mut |was| {
        let w: Who = was.and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        is = w.by == me || w.until <= now || w.until > now + SAID;
        // said again once half of it is over
        let again = is && (w.by != me || w.until < now + SAID / 2);
        Ok(again.then(|| serde_json::to_vec(&Who { by: me.clone(), until: now + SAID }).unwrap_or_default()))
    })?;
    Ok(is)
}
// known to nobody else: what it is called is not said in storage
fn device_mark(device: &Device) -> Result<String, String> {
    device.with_client(|c| Ok(hex::encode(&blake3::derive_key("commonty photos who looks", &c.device_key().public())[..8])))
}

// ---- when ----

/// Waits while the person looks at photos, the battery is low or the processor hot. An error: not now
pub(crate) fn calm(s: &Sitting, heat: &mut Heat) -> Result<(), String> {
    let p = parts(s.device())?.of::<Glances>();
    while s.now() && !p.quiet_for(QUIET) { rest(s, QUIET / 4); }
    if !heat.plugged() { return Err(UNPLUGGED.into()); }
    if battery().is_some_and(|b| b.percent.is_some_and(|p| p < LOW)) { return Err("the battery is low".into()); }
    if heat.rose() { rest(s, COOL); }
    if s.now() { Ok(()) } else { Err("locked".into()) }
}
fn battery() -> Option<commonty_power::OnBattery> { commonty_power::on_battery(std::path::Path::new("/sys/class/power_supply")) }

/// Half as long as it worked, and it has the lowest priority; on a battery three times as long
pub(crate) fn breathe(s: &Sitting, worked: Duration) {
    if cfg!(test) { return; }
    rest(s, if battery().is_some() { worked * 3 } else { worked / 2 }.min(Duration::from_secs(10)));
}

/// How often the processor had to slow down since it was last asked, as Linux counts it
#[derive(Default)]
pub(crate) struct Heat { at: Option<Instant>, n: Option<u64>, phone: Option<(Instant, Phone)> }
/// What a phone says of itself
#[derive(Clone, Copy, Default)]
pub(crate) struct Phone { pub charging: bool, pub hot: bool }
const UNPLUGGED: &str = "the phone is not charging";

/// None: this is no phone. One that does not say does not charge
#[cfg(target_os = "android")]
fn phone() -> Option<Phone> { Some(commonty_app_device::android::power().map(|p| Phone { charging: p.charging, hot: p.hot }).unwrap_or_default()) }
#[cfg(all(test, target_os = "linux"))]
use crate::e2e_look::phone;
#[cfg(not(any(target_os = "android", all(test, target_os = "linux"))))]
fn phone() -> Option<Phone> { None }

impl Heat {
    /// As the phone says it, asked every few seconds
    fn phone(&mut self) -> Option<Phone> {
        if let Some((_, p)) = self.phone.filter(|(t, _)| t.elapsed() < if cfg!(test) { Duration::ZERO } else { Duration::from_secs(5) }) { return Some(p); }
        let now = phone()?;
        self.phone = Some((Instant::now(), now));
        Some(now)
    }
    /// A phone looks only while it charges
    pub(crate) fn plugged(&mut self) -> bool { self.phone().is_none_or(|p| p.charging) }
    fn rose(&mut self) -> bool {
        if let Some(p) = self.phone() { return p.hot; }
        if self.at.is_some_and(|t| t.elapsed() < Duration::from_secs(5)) { return false; }
        self.at = Some(Instant::now());
        let now = std::fs::read_to_string("/sys/devices/system/cpu/cpu0/thermal_throttle/package_throttle_count").ok().and_then(|n| n.trim().parse().ok());
        let was = std::mem::replace(&mut self.n, now);
        was.zip(now).is_some_and(|(was, now)| now > was)
    }
}

// ---- looking ----

/// What is learned, kept together: a photo is found once it is kept
struct Learned<'a> { s: &'a Sitting, here: &'a Here, rows: Vec<Row>, since: Instant }
impl Learned<'_> {
    fn add(&mut self, row: Row) -> Result<(), String> {
        if self.rows.is_empty() { self.since = Instant::now(); }
        self.rows.push(row);
        if self.rows.len() >= FULL || self.since.elapsed() >= KEPT { self.keep()?; }
        Ok(())
    }
    fn keep(&mut self) -> Result<(), String> {
        let d = self.s.device();
        if self.rows.is_empty() || !self.s.now() { return Ok(()); }
        let rows = std::mem::take(&mut self.rows);
        if !on(d) { return Ok(()); }
        let lib = library_of(d)?.read();
        // asked again: one may have been hidden or edited while it was looked at
        let still = |r: &Row| lib.get(&r.id, false).is_some_and(|i| !i.hidden && i.trashed.is_none() && (r.state == state_of(i) || (i.media == 1 && r.state == THROUGH)));
        let rows: Vec<Row> = rows.into_iter().filter(still).collect();
        // a video by its first picture, where there are more of it now
        let more: BTreeSet<Id> = rows.iter().filter(|r| r.state == THROUGH).map(|r| r.id).collect();
        with(d, self.here, |i, b| {
            i.write(b, &rows)?;
            if !more.is_empty() { i.sweep(b, &|id, state| !more.contains(id) || state == THROUGH)?; }
            i.tidy(b)
        })?;
        // one hidden just now was not in it yet when `after` was told
        sweep(d, self.here)
    }
}

// a tile that is no picture, for a test
#[cfg(all(test, target_os = "linux"))]
use crate::e2e_look::broken;
#[cfg(not(all(test, target_os = "linux")))]
fn broken(_: &Id) -> Option<Vec<u8>> { None }

/// The photos not looked at yet, by their tiles: small, of the grid, and mostly on this device. On a first look at a large
/// library those that come in meanwhile go first, and then it ends with more to do: the others' turn is next, so that a new
/// photo has all of it soon
fn photos(s: &Sitting, here: &Here) -> Result<bool, String> {
    let d = s.device();
    let wanted = || -> Result<Vec<Item>, String> {
        let (lib, index) = (library_of(d)?.read(), here.index().ok_or("locked")?);
        Ok(newest(of_these(&lib, |i| !seen(&index, i))))
    };
    let all = wanted()?;
    if all.is_empty() { return Ok(false); }
    if !looks::here(d) { return looks::get(d, on, watch).map(|()| false); }
    // (before the model is opened, and before it says to the others that it looks)
    if !Heat::default().plugged() { return Ok(false); }
    if all.len() > FEW && !mine(d)? { return Ok(false); }
    let Some(eyes) = looks::eyes(s)? else { return Ok(false) };
    let (mut heat, mut learned, mut since) = (Heat::default(), Learned { s, here, rows: Vec::new(), since: Instant::now() }, Instant::now());
    let mut dear = Dear::default();
    let (mut away, mut said) = (0, String::new());
    let mut known: BTreeSet<Id> = all.iter().map(|i| i.id).collect();
    let mut all: std::collections::VecDeque<Item> = all.into();
    // how many are left once those that came in meanwhile are done
    let mut then = None;
    while let Some(i) = all.pop_front() {
        if then.is_some_and(|t| all.len() < t) { learned.keep()?; return Ok(true); }
        if let Err(e) = calm(s, &mut heat) { learned.keep()?; return Err(e); }
        // what came in meanwhile goes first. And the others are told that this device still looks
        if since.elapsed() > every() {
            learned.keep()?;
            if !on(d) || !mine(d)? { return Ok(false); }
            all.push_front(i);
            let before = all.len();
            for new in wanted()?.into_iter().rev().filter(|n| !known.contains(&n.id)) { all.push_front(new); }
            if all.len() > before { then = then.or(Some(before)); }
            known.extend(all.iter().map(|i| i.id));
            since = Instant::now();
            continue;
        }
        let lib = library_of(d)?;
        if !lib.read().held(Size::Grid, &i.id) && dear.now() { continue; }
        let began = Instant::now();
        let picture = match broken(&i.id).map_or_else(|| tile(d, &lib, Size::Grid, &i.id, false), Ok) {
            Ok(p) => p,
            // no box has it now, or it was hidden just now: asked for again at the next turn
            Err(e) => { away += 1; said = e; if away == FEW { break; } continue; }
        };
        let of = match eyes.look(&picture) {
            Ok(v) => vec![v],
            Err(looks::Blind::Gone(e)) => { learned.keep()?; return Err(e); }
            // it stops nothing, and is not tried for ever
            Err(looks::Blind::This(_)) => Vec::new(),
        };
        learned.add(Row { id: i.id, state: state_of(&i), looks: of })?;
        breathe(s, began.elapsed());
    }
    learned.keep()?;
    if away > 0 { Err(format!("{away} pictures could not be read: {said}")) } else { Ok(false) }
}

/// Whether the network costs money, asked now and then
#[derive(Default)]
pub(crate) struct Dear(Option<(Instant, bool)>);
impl Dear {
    pub(crate) fn now(&mut self) -> bool {
        match self.0 {
            Some((t, is)) if t.elapsed() < Duration::from_secs(10) => is,
            _ => self.0.insert((Instant::now(), commonty_app_device::metered::metered())).1,
        }
    }
}

/// Videos through a few pictures of them, where this computer can take them out. Until then one is found by its first
fn videos(s: &Sitting, here: &Here) -> Result<(), String> {
    use commonty_storage_ffmpeg::still;
    let d = s.device();
    let all = {
        let (lib, index) = (library_of(d)?.read(), here.index().ok_or("locked")?);
        newest(of_these(&lib, |i| i.media == 1 && i.duration_ms >= 2_000 && !index.has(&i.id, THROUGH)))
    };
    if all.is_empty() || !still::available() || !looks::here(d) || !Heat::default().plugged() || Dear::default().now() || (all.len() > FEW && !mine(d)?) { return Ok(()); }
    let Some(eyes) = looks::eyes(s)? else { return Ok(()) };
    let (mut heat, mut learned, began) = (Heat::default(), Learned { s, here, rows: Vec::new(), since: Instant::now() }, Instant::now());
    for i in all {
        // new photos come before the rest of these
        if began.elapsed() > PEOPLE { break; }
        if let Err(e) = calm(s, &mut heat) { learned.keep()?; return Err(e); }
        let at = Instant::now();
        let lib = library_of(d)?;
        let mut pictures: Vec<Vec<u8>> = tile(d, &lib, Size::Grid, &i.id, false).into_iter().collect();
        for n in 0..FRAMES {
            let (dev, lib, id) = (d.clone(), lib.clone(), i.id);
            let read = Arc::new(move |from, len| lib.read().video_range(&Store(&dev), &id, false, from, len).map(|(b, _)| b));
            pictures.extend(still::still_at("mov", i.bytes, read, u64::from(i.duration_ms) * (2 * n + 1) / (2 * FRAMES)));
        }
        let mut of = Vec::new();
        for p in &pictures {
            match eyes.look(p) {
                Ok(v) => of.push(v),
                Err(looks::Blind::This(_)) => {}
                Err(looks::Blind::Gone(e)) => { learned.keep()?; return Err(e); }
            }
        }
        learned.add(Row { id: i.id, state: THROUGH, looks: of })?;
        breathe(s, at.elapsed());
    }
    learned.keep()
}

/// People's turn: the photos it has not seen, by their screen pictures
fn people(s: &Sitting) -> Result<(), String> {
    use crate::photos_people_look::Step;
    // (its model is fetched by itself too: never for a test)
    if !looks::BY_ITSELF.load(Ordering::SeqCst) { return Ok(()); }
    let d = s.device();
    let Some(mut step) = Step::begin(d)? else { return Ok(()) };
    let all = step.wants(d)?;
    if all.is_empty() || !Heat::default().plugged() || (all.len() > FEW && !mine(d)?) { return Ok(()); }
    let Some(mut eyes) = crate::photos_people_model::eyes(d, &step.model.clone())? else { return Ok(()) };
    let (mut heat, mut dear, began) = (Heat::default(), Dear::default(), Instant::now());
    let mut told = Ok(());
    for id in all {
        if began.elapsed() > PEOPLE { break; }
        if let Err(e) = calm(s, &mut heat) { told = Err(e); break; }
        let lib = library_of(d)?.read();
        if !lib.held(Size::Screen, &id) && dear.now() { continue; }
        let at = Instant::now();
        // (one no box has now is asked for again at the next turn)
        let Ok(jpeg) = lib.image(&Store(d), Size::Screen, &id, false) else { continue };
        let Ok(p) = commonty_looks::picture::decode(&jpeg) else { continue };
        let (w, h) = (p.width() as usize, p.height() as usize);
        if let Err(e) = step.look(d, &id, w, h, &p, eyes.as_mut()) {
            if !s.now() { break; }
            told = Err(e);
        }
        breathe(s, at.elapsed());
    }
    step.keep(d)?;
    told
}

/// So alike at least are a photo and words that mean it: fewer are shown, and three of four rightly (photos-search.md, Accuracy)
const ALIKE: f32 = 0.06;
/// Processors that compare
const THREADS: usize = 4;

/// The photos that look like these words, the nearest first, and how near. None while nothing is known, or for too little typed: one
/// or two letters mean nothing, one Chinese sign does
pub(crate) fn like(s: &Sitting, words: &str) -> Vec<(Id, f32)> {
    if words.is_ascii() && words.trim().len() < 3 { return Vec::new(); }
    let Some(index) = parts(s.device()).ok().and_then(|p| p.of::<Here>().index()).filter(|i| !i.is_empty()) else { return Vec::new() };
    match looks::words(s, words) {
        Ok(Some(v)) => index.near(&v, ALIKE, THREADS),
        Ok(None) => Vec::new(),
        Err(e) => { if s.now() { eprintln!("photos: nothing found by its looks: {e}"); } Vec::new() }
    }
}

/// How far it is, for the page: photos looked at, and all there are
pub(crate) fn state(device: &Device) -> Result<Value, String> {
    let here = parts(device)?.of::<Here>();
    let on = on(device);
    let (mut of, mut done) = (0, 0);
    if on {
        let (lib, index) = (library_of(device)?.read(), here.index());
        for i in may(&lib) {
            of += 1;
            done += usize::from(index.as_ref().is_some_and(|x| seen(x, i)));
        }
    }
    let (wifi, failed) = match looks::why(device) { looks::Why::Nothing => (false, None), looks::Why::Wifi => (true, None), looks::Why::Failed(e) => (false, Some(e)) };
    Ok(json!({ "on": on, "looks": looks::can(), "here": looks::here(device), "charge": !Heat::default().plugged(), "seen": done, "of": of, "wifi": wifi, "failed": failed,
        "getting": looks::getting(device).map(|(got, size)| json!({ "got": got, "size": size })) }))
}

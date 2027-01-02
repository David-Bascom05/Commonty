//! What a picture shows, for every app on this device (docs/design/photos-search.md):
//! Photos, Files and Mail ask here, so there is one model on the disk and
//! one process that reads words. Its two files are fetched by hash behind the
//! window; a picture is looked at, and a line read, in processes of their
//! own, shut in, which end with the lock. A phone has none and looks within
//! the app (within.rs). Elsewhere there is nothing to look with yet, and an
//! app finds by names alone.
use commonty_ai_runtime::bring::{bring, lacking, Not};
use commonty_ai_runtime::fetch::{Fetch, Https};
use commonty_ai_runtime::store::{self, Store};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::{OfSitting, Sitting};
use commonty_looks::models::Files;
use commonty_looks::vectors::Small;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
#[path = "process.rs"]
mod by;
#[cfg(all(target_os = "android", target_pointer_width = "64"))]
#[path = "within.rs"]
mod by;
// for its tests
#[cfg(all(test, target_os = "linux"))]
mod within;
#[cfg(not(any(target_os = "linux", all(target_os = "android", target_pointer_width = "64"))))]
#[path = "nothing.rs"]
mod by;
pub use by::Eyes;
pub mod kept;
#[cfg(all(feature = "testing", target_os = "linux"))]
pub mod testing;

const APP: &str = "looks";
/// Left free on the disk beside the model
const SPARE: u64 = 500_000_000;
/// How long what the system said of the network is taken as so
const NETWORK_FOR: Duration = Duration::from_secs(10);
/// Lines read and kept, as the same is looked for again on the way back
const LINES: usize = 256;

/// Whether a picture is opened in a process of its own. Where it is not, only the library's are looked at, which the
/// person's own devices made: none that came with mail or lies in a folder
pub const APART: bool = cfg!(target_os = "linux");
/// A phone with less memory than this finds by names alone: what reads words takes some 100 MB, and what looks as much again
#[cfg(target_os = "android")]
const MEMORY: u64 = 2_500_000_000;

/// Whether this device has what looks: nothing is fetched where it has not
pub fn can() -> bool {
    #[cfg(target_os = "android")]
    if commonty_app_device::android::is_tv() || commonty_app_device::android::memory().is_none_or(|m| m < MEMORY) {
        return false;
    }
    APART || cfg!(all(target_os = "android", target_pointer_width = "64"))
}

/// Whether this program fetches the model by itself: the window says so, and no test
pub static BY_ITSELF: AtomicBool = AtomicBool::new(false);

/// Whether there is something to look with here, or will be
pub fn possible(device: &Device) -> bool {
    (here(device) || BY_ITSELF.load(Ordering::SeqCst)) && can()
}

/// Another model in place of the real one (feature `testing`)
#[cfg(feature = "testing")]
pub static INSTEAD: std::sync::OnceLock<Files> = std::sync::OnceLock::new();

/// The model every app's numbers are made by
pub fn files() -> Files {
    #[cfg(feature = "testing")]
    if let Some(f) = INSTEAD.get() {
        return f.clone();
    }
    commonty_looks::models::files()
}

/// Why a picture was not looked at
#[derive(Clone, Debug, PartialEq)]
pub enum Blind {
    /// this one cannot be: the next may
    This(String),
    /// nothing looks any more: the picture is still to be looked at
    Gone(String),
}

/// What a person is told of a model that did not come: one that is not
/// published yet is nothing they can mend
fn why_not(e: &store::Error) -> Why {
    match e {
        store::Error::Io(e) if e.kind() == std::io::ErrorKind::NotFound => Why::Failed("Finding pictures by what is in them comes with a later version".into()),
        e => Why::Failed(e.to_string()),
    }
}

/// Why the model is not here
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Why {
    #[default]
    Nothing,
    /// the network costs money
    Wifi,
    Failed(String),
}

/// What the device holds of it while it is unlocked
#[derive(Default)]
struct Here {
    processes: Arc<by::Processes>,
    /// one download at a time
    getting: AtomicBool,
    got: AtomicU64,
    why: Mutex<Why>,
    lines: Mutex<HashMap<String, Arc<Small>>>,
}

/// Dropped by the lock, which ends the processes whoever still waits for them
#[derive(Default)]
struct Held(Arc<Here>);
impl OfSitting for Held {
    const APP: &'static str = APP;
}
impl Drop for Held {
    fn drop(&mut self) {
        self.0.processes.end();
    }
}

fn of<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

fn held(s: &Sitting) -> Result<Arc<Here>, String> {
    s.memory(|h: &mut Held| h.0.clone()).ok_or_else(|| "locked".into())
}

fn store(device: &Device) -> Result<Store, String> {
    Store::new(&device.dir.join("models")).map_err(|e| e.to_string())
}

/// Whether both files are on this device
pub fn here(device: &Device) -> bool {
    let f = files();
    store(device).is_ok_and(|s| s.path(&f.pictures).is_some() && s.path(&f.words).is_some())
}

/// How far the download is, for whoever shows it: bytes here, of all. None: none is under way
pub fn getting(device: &Device) -> Option<(u64, u64)> {
    let h = held(&device.this_sitting()?).ok()?;
    let f = files();
    h.getting.load(Ordering::SeqCst).then(|| (h.got.load(Ordering::SeqCst), f.pictures.size + f.words.size))
}

pub fn why(device: &Device) -> Why {
    device.this_sitting().and_then(|s| held(&s).ok()).map_or(Why::Nothing, |h| of(&h.why).clone())
}

/// The files still to come are fetched behind the window while `wanted`, over a network that costs nothing; asked for
/// again, it goes on from what came. `after` is called once both are here
pub fn get(device: &Device, wanted: fn(&Device) -> bool, after: fn(&Device)) -> Result<(), String> {
    get_from(device, || Box::new(Https::default()), commonty_app_device::metered::metered, wanted, after)
}

/// As `get`, from `source`, asking `metered` whether the network costs money
pub fn get_from(device: &Device, source: fn() -> Box<dyn Fetch>, metered: fn() -> bool, wanted: fn(&Device) -> bool, after: fn(&Device)) -> Result<(), String> {
    if !can() {
        return Ok(());
    }
    let sitting = device.this_sitting().ok_or("locked")?;
    let h = held(&sitting)?;
    if h.getting.swap(true, Ordering::SeqCst) {
        return Ok(());
    }
    let mine = h.clone();
    let began = device.behind(APP, move |s| {
        let ask = || (Instant::now(), metered(), wanted(s.device()));
        let asked = Mutex::new(ask());
        let now = || {
            let mut n = of(&asked);
            if n.0.elapsed() > NETWORK_FOR {
                *n = ask();
            }
            (n.1, n.2)
        };
        *of(&mine.why) = Why::Nothing;
        let go = || s.now() && now() == (false, true);
        let done = fetch(s.device(), &*source(), &go, &mut |n| mine.got.store(n, Ordering::SeqCst));
        *of(&mine.why) = match &done {
            Err(Not::Now) if now().0 => Why::Wifi,
            Err(Not::Failed(e)) => why_not(e),
            _ => Why::Nothing,
        };
        mine.getting.store(false, Ordering::SeqCst);
        if done.is_ok() && s.now() {
            after(s.device());
        }
    });
    if !began {
        h.getting.store(false, Ordering::SeqCst);
        return Err("locked".into());
    }
    Ok(())
}

fn fetch(device: &Device, source: &dyn Fetch, go: &(dyn Fn() -> bool + Sync), told: &mut dyn FnMut(u64)) -> Result<(), Not> {
    let other = |e: String| Not::Failed(store::Error::Io(std::io::Error::other(e)));
    let s = store(device).map_err(other)?;
    let f = files();
    let both = [f.pictures, f.words];
    let more = lacking(&s, &both);
    if more > 0 && commonty_storage::boxes::disk_space(s.dir()).is_ok_and(|(free, _)| free < more + SPARE) {
        return Err(other(format!("{} MB more free space is needed", (more + SPARE) / 1_000_000)));
    }
    bring(&s, &both, source, go, told)
}

/// Nobody wants it any more: its processes end and its files go
pub fn remove(device: &Device) -> Result<(), String> {
    if let Some(s) = device.this_sitting() {
        let h = held(&s)?;
        of(&h.lines).clear();
        h.processes.end();
    }
    let (s, f) = (store(device)?, files());
    for f in [f.pictures, f.words] {
        s.remove(&f.sha256).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// What a line of words looks for. None: the model is not here, or the line says nothing, and then nothing is found by
/// its looks. The same line again is not read again
pub fn words(s: &Sitting, line: &str) -> Result<Option<Arc<Small>>, String> {
    let line = line.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    if line.is_empty() || !here(s.device()) {
        return Ok(None);
    }
    let h = held(s)?;
    if let Some(v) = of(&h.lines).get(&line) {
        return Ok(Some(v.clone()));
    }
    let Some(v) = by::read(s, &h.processes, &line)?.map(Arc::new) else { return Ok(None) };
    let mut lines = of(&h.lines);
    if lines.len() >= LINES {
        lines.clear();
    }
    lines.insert(line, v.clone());
    Ok(Some(v))
}

/// The process that reads words, started behind the window: the first key then waits for nothing
pub fn ready(device: &Device) {
    if !here(device) {
        return;
    }
    device.behind(APP, |s| {
        if let Err(e) = held(s).and_then(|h| by::open(s, &h.processes)) {
            eprintln!("looks: what reads words is not ready: {e}");
        }
    });
}

/// What looks at pictures, ready; its process ends when the last of these is dropped. None: not on this device, or not yet
pub fn eyes(s: &Sitting) -> Result<Option<Eyes>, String> {
    if !here(s.device()) {
        return Ok(None);
    }
    by::eyes(s, held(s)?.processes.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_model_that_is_not_published_is_said_in_words_and_not_as_a_number() {
        let said = |k| match why_not(&store::Error::Io(std::io::Error::new(k, "http status: 404"))) { Why::Failed(s) => s, w => panic!("{w:?}") };
        assert!(said(std::io::ErrorKind::NotFound).ends_with("comes with a later version"));
        assert_eq!(said(std::io::ErrorKind::TimedOut), "http status: 404");
    }
}

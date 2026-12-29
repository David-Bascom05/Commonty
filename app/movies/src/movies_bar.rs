//! The small pictures over the player's bar (docs/design/movies.md, Pictures
//! on the bar): made on this device, of films that are wholly on it, while
//! nothing plays and nothing else needs the machine; kept in the recent cache
//! alone. Playing never waits for them.
use crate::movies::{by_token, opened, recent_cap, MoviesExt, ME};
use crate::movies_convert::available;
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use commonty_movies_convert::bar::{self, End, Film, EVERY, EVERY_BIG, MOST};
use commonty_movies_convert::{plan, serve};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// After the last byte of a film was asked for, or a conversion begun
const PLAYED: u64 = 30;
/// With nothing left to make, looked at again after this long
const AGAIN: Duration = Duration::from_secs(600);

// that moment, in seconds of this computer's clock
static AT: AtomicU64 = AtomicU64::new(0);
fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }

/// Something of Movies plays or is about to: what is being made ends
pub(crate) fn plays() { AT.store(now(), Ordering::SeqCst); }
pub(crate) fn playing() -> bool { now().abs_diff(AT.load(Ordering::SeqCst)) < PLAYED }

// the machine's load of the last minute, as Linux says it
fn load() -> f64 { std::fs::read_to_string("/proc/loadavg").ok().and_then(|s| s.split(' ').next()?.parse().ok()).unwrap_or(0.0) }

// a computer on its battery (a mouse's own battery is none of its); one that
// cannot be asked counts as on it
fn on_battery(supplies: &Path) -> bool {
    use std::io::ErrorKind::NotFound;
    let is = |at: &Path, f: &str, v: &str| match std::fs::read_to_string(at.join(f)) {
        Err(e) if e.kind() == NotFound => Ok(false),
        got => got.map(|s| s.trim() == v),
    };
    let drains = || -> std::io::Result<bool> {
        for d in std::fs::read_dir(supplies)? {
            let at = d?.path();
            if is(&at, "type", "Battery")? && is(&at, "status", "Discharging")? && !is(&at, "scope", "Device")? { return Ok(true); }
        }
        Ok(false)
    };
    drains().unwrap_or_else(|e| e.kind() != NotFound)
}

// what one pass was let do: it begins on a machine half idle, and goes on
// (itself a load of one) until another needs as much as it has
fn room(begun: bool) -> bool {
    let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f64;
    load() < if begun { cores + 1.0 } else { cores / 2.0 } && !on_battery(Path::new("/sys/class/power_supply"))
}

// one at a time
static MAKING: AtomicBool = AtomicBool::new(false);
// what need not be tried again until the device is locked
#[derive(Default)]
struct Seen { none_left: Option<Instant>, failed: HashSet<String> }
impl OfSitting for Seen { const APP: &'static str = "movies"; }

struct Making;
impl Drop for Making { fn drop(&mut self) { MAKING.store(false, Ordering::SeqCst); } }

/// What movies_bar.rs adds to the device
pub trait MoviesBarExt {
    fn movie_bar(&self, action: &Value) -> Result<Value, String>;
    fn movie_bar_picture(&self, path: &str) -> Result<Vec<u8>, String>;
    fn movies_bars(&self, read: &dyn Fn(&str) -> serve::Ranges);
    fn movie_bar_make(&self, video: &str, read: serve::Ranges, go_on: &dyn Fn() -> bool) -> Result<End, String>;
}

impl MoviesBarExt for Device {
    /// What is here of a video's pictures: seconds from one to the next, how
    /// many, and whether they go to its end
    fn movie_bar(&self, action: &Value) -> Result<Value, String> {
        self.unlocked_here()?;
        let o = opened(self, &self.movies_space())?;
        let b = o.lib.read().unwrap_or_else(|e| e.into_inner()).bar_state(action["video"].as_str().ok_or("which video")?);
        Ok(json!({ "every": b.1, "count": b.2, "done": b.0 }))
    }

    /// Picture `n` of a video, for the `photo:` scheme ("/<token>/mb/<video>/<n>")
    fn movie_bar_picture(&self, path: &str) -> Result<Vec<u8>, String> {
        self.unlocked_here()?;
        let mut parts = path.trim_start_matches('/').split('/');
        let o = by_token(self, parts.next().unwrap_or_default())?;
        let (Some("mb"), Some(video), Some(n)) = (parts.next(), parts.next(), parts.next().and_then(|n| n.parse().ok())) else { return Err("no such picture".into()) };
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        m.bar_picture(video, n).ok_or_else(|| "no such picture".into())
    }

    /// Makes what is wanted and not here, film by film, until something plays,
    /// the machine is needed or the device locks. The person's own library: a
    /// shared one's films are read another way
    fn movies_bars(&self, read: &dyn Fn(&str) -> serve::Ranges) {
        if !available() || recent_cap(self) == 0 || MAKING.swap(true, Ordering::SeqCst) { return; }
        let _making = Making;
        let Some(sitting) = self.this_sitting() else { return };
        if sitting.memory(|s: &mut Seen| s.none_left.is_some_and(|t| t.elapsed() < AGAIN)) != Some(false) { return; }
        let free = |begun| !playing() && room(begun) && sitting.now() && self.movies_space() == ME;
        if !free(false) { return; }
        let Ok(o) = opened(self, ME) else { return };
        let wanted = o.lib.read().unwrap_or_else(|e| e.into_inner()).bars_wanted();
        for v in wanted.into_iter().filter(|v| sitting.memory(|s: &mut Seen| s.failed.contains(v)) == Some(false)) {
            if !free(true) { return; }
            let whole = || -> Option<bool> {
                let f = o.lib.read().unwrap_or_else(|e| e.into_inner()).stored_video(&v)?;
                let c = self.read_copy().ok()?;
                Some(c.pieces_of(&f).is_ok_and(|p| !p.is_empty()) && c.not_here(&f).is_ok_and(|l| l.is_empty()))
            };
            if whole() != Some(true) { continue; }
            match self.movie_bar_make(&v, read(&v), &|| free(true)) {
                Ok(End::Whole) => {}
                Ok(End::Stopped) => return,
                Ok(End::Failed) | Err(_) => { sitting.memory(|s: &mut Seen| s.failed.insert(v)); }
            }
        }
        sitting.memory(|s: &mut Seen| s.none_left = Some(Instant::now()));
    }

    /// One film's, going on from what is here of them; what was made is kept
    /// however it ends
    fn movie_bar_make(&self, video: &str, read: serve::Ranges, go_on: &dyn Fn() -> bool) -> Result<End, String> {
        let o = opened(self, ME)?;
        let (film, demux, mut bar) = {
            let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
            let v = m.library().videos.get(video).ok_or("no such video")?;
            (v.clone(), plan::demuxer(&v.container).ok_or("no such container")?, m.bar(video))
        };
        if bar.done { return Ok(End::Whole); }
        // (a file added before tracks were read has none: read in one pass)
        let big = film.tracks.iter().find(|t| t.kind == "video").is_some_and(|t| bar::big(t.width, t.height));
        bar.every = if big { EVERY_BIG } else { EVERY };
        let full = std::cell::Cell::new(false);
        let mut bytes = bar.bytes();
        let from = bar.pictures.len() as u32;
        let end = bar::pictures(Film { demux, total: film.size, read, duration_ms: film.duration_ms, big, from }, &|| !full.get() && go_on(), &mut |p| {
            if bytes + p.len() > MOST { full.set(true); }
            if full.get() { return; }
            bytes += p.len();
            bar.pictures.push(p);
        });
        let end = if full.get() { End::Whole } else { end };
        bar.done = end == End::Whole;
        // the device locked meanwhile: nothing is written any more
        self.unlocked_here()?;
        o.lib.read().unwrap_or_else(|e| e.into_inner()).keep_bar(video, &bar);
        Ok(end)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_computer_on_its_battery_is_told_from_a_mouse() {
        let dir = tempfile::tempdir().unwrap();
        let put = |name: &str, files: &[(&str, &str)]| {
            std::fs::create_dir_all(dir.path().join(name)).unwrap();
            for (f, v) in files { std::fs::write(dir.path().join(name).join(f), format!("{v}\n")).unwrap(); }
        };
        assert!(!super::on_battery(dir.path()) && !super::on_battery(&dir.path().join("none")));
        put("AC", &[("type", "Mains")]);
        put("mouse", &[("type", "Battery"), ("status", "Discharging"), ("scope", "Device")]);
        put("BAT0", &[("type", "Battery"), ("status", "Charging")]);
        assert!(!super::on_battery(dir.path()));
        put("BAT0", &[("status", "Discharging")]);
        assert!(super::on_battery(dir.path()));
    }
}

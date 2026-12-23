//! The interface. An `Engine` holds the models in this process; one `Talk` at
//! a time runs on it, on threads of its own. Every method may be called from
//! any thread, and nothing here writes sound or words anywhere.

use crate::listen::{Recogniser, Voices};
use crate::talk::Running;
use crate::{pack, Lang};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};

/// Memory that stays free for the rest of the device
const LEFT_MB: u64 = 300;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Options {
    /// tell the people apart, with a model of its own
    pub speakers: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Talk {
    /// what the others speak, translated into `mine`
    pub theirs: Lang,
    pub mine: Lang,
    /// what is said in `mine` is written down but not translated
    #[serde(default)]
    pub listen_only: bool,
}

/// What a screen shows, a line at a time. Lines count up from 0; a line is
/// one person's words up to a pause, or part of a long speech. Each event has
/// the whole line as it now stands, so the newest is all a screen needs.
/// `solid` only ever grows; `open` follows it and may still change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum Event {
    /// words heard, in the language spoken
    Heard { line: u64, lang: Lang, solid: String, open: String },
    /// their translation; `lang` is the language translated into
    Translated { line: u64, lang: Lang, solid: String, open: String },
    /// who said the line: 0, 1, ... in the order they first spoke
    Speaker { line: u64, speaker: u32 },
    /// the line is over: all of it is solid, and no more events have its number
    Done { line: u64 },
    /// translations come this long after the words; 0: caught up again.
    /// `lost_ms`: sound that found no room any more and was not heard at all
    Behind { ms: u64, lost_ms: u64 },
    /// the talk broke off, and this is its last event
    Failed { error: Error, say: String },
}

/// `Display` is a sentence for the person
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Error {
    /// `need_mb` with what stays free for the rest of the device
    Memory { need_mb: u64, free_mb: u64 },
    /// a file of the pack is missing or not the right one
    Models { file: String },
    /// this device or this version of the app cannot run the models
    Unsupported,
    /// `theirs` and `mine` are the same
    Languages,
    /// a talk is already going on
    Busy,
    /// `unload` was called, or a talk failed and took the models with it
    NotLoaded,
    /// a model gave up; `detail` is for a report, not for the person
    Broke { detail: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Memory { need_mb, free_mb } => write!(f, "Not enough free memory to translate: it needs {need_mb} MB and {free_mb} MB are free. Close other apps and try again."),
            Error::Models { .. } => f.write_str("The translation files are missing or damaged. Download them again."),
            Error::Unsupported => f.write_str("This device can't run the translator."),
            Error::Languages => f.write_str("Choose two different languages."),
            Error::Busy => f.write_str("A translation is already running."),
            Error::NotLoaded => f.write_str("The translator isn't loaded."),
            Error::Broke { .. } => f.write_str("The translator stopped working. Start it again."),
        }
    }
}

impl std::error::Error for Error {}

/// Translates a line that may still grow
pub trait Translator: Send {
    /// A translation of `source` that starts with `committed`. `last`: the
    /// line is over.
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<String, Error>;
}

pub(crate) struct Models {
    pub recogniser: Box<dyn Recogniser>,
    pub translator: Box<dyn Translator>,
    pub voices: Option<Box<dyn Voices>>,
}

enum State {
    Unloaded,
    Idle(Models),
    Talking(Running),
    /// one call waits for the talk to end, without holding the lock: `feed`
    /// must never wait
    Stopping,
}

pub struct Engine {
    state: Mutex<State>,
    stopped: Condvar,
    free_mb: fn() -> Option<u64>,
}

impl Engine {
    /// Reads the models in `folder` (`pack`), which takes seconds. Refuses,
    /// before it reads any, if they are not all there or do not fit.
    pub fn load(folder: &Path, options: Options) -> Result<Engine, Error> {
        Self::load_with(folder, options, free_mb)
    }

    fn load_with(folder: &Path, options: Options, free_mb: fn() -> Option<u64>) -> Result<Engine, Error> {
        let pack = pack::pack();
        pack.present(folder, options)?;
        fits(free_mb, pack.memory_mb(options))?;
        Ok(Engine::of(models(folder, options)?))
    }

    pub(crate) fn of(models: Models) -> Engine {
        Engine { state: Mutex::new(State::Idle(models)), stopped: Condvar::new(), free_mb }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Begins a talk. Its events end after `stop`, or after `Failed`.
    pub fn start(&self, talk: Talk) -> Result<Receiver<Event>, Error> {
        if talk.theirs == talk.mine {
            return Err(Error::Languages);
        }
        // one that failed is over, though nobody called `stop`
        if matches!(&*self.state(), State::Talking(r) if r.is_over()) {
            self.stop();
        }
        let mut state = self.state();
        match &*state {
            State::Talking(_) | State::Stopping => return Err(Error::Busy),
            State::Unloaded => return Err(Error::NotLoaded),
            State::Idle(_) => fits(self.free_mb, 0)?,
        }
        let State::Idle(models) = std::mem::replace(&mut *state, State::Unloaded) else { return Err(Error::NotLoaded) };
        let (running, events) = Running::start(models, talk);
        *state = State::Talking(running);
        Ok(events)
    }

    /// The next sound: 16 kHz, one channel, any amount. Returns at once, and
    /// does nothing when no talk is on. At most 30 s wait to be heard; what
    /// is more is lost, and `Behind` says so.
    pub fn feed(&self, pcm: &[i16]) {
        if let State::Talking(running) = &*self.state() {
            running.sound.feed(pcm);
        }
    }

    /// While `true`, what is fed is not listened to: the device's own voice
    /// is speaking, and must not be translated back
    pub fn mute(&self, on: bool) {
        if let State::Talking(running) = &*self.state() {
            running.sound.mute(on);
        }
    }

    /// Ends the talk: what was fed is still heard and translated, then its
    /// events end. Waits for that. The models stay loaded.
    pub fn stop(&self) {
        drop(self.settled());
    }

    /// `stop`, then gives the models' memory back. `load` makes a new engine.
    pub fn unload(&self) {
        *self.settled() = State::Unloaded;
    }

    /// The state with no talk on
    fn settled(&self) -> MutexGuard<'_, State> {
        let mut state = self.state();
        while matches!(&*state, State::Stopping) {
            state = self.stopped.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        if !matches!(&*state, State::Talking(_)) {
            return state;
        }
        let State::Talking(running) = std::mem::replace(&mut *state, State::Stopping) else { return state };
        drop(state);
        let models = running.finish();
        let mut state = self.state();
        *state = models.map_or(State::Unloaded, State::Idle);
        self.stopped.notify_all();
        state
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.unload();
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn models(folder: &Path, options: Options) -> Result<Models, Error> {
    // first, as it is quick to say no
    let (recogniser, voices) = ears(folder, options)?;
    // the device's own programs for its GPU, kept beside the models
    let translator = crate::native::Native::open(&folder.join("translate.gguf"), Some(&folder.join("translate.cache")))?;
    Ok(Models { recogniser, translator: Box::new(translator), voices })
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn models(_: &Path, _: Options) -> Result<Models, Error> {
    Err(Error::Unsupported)
}

/// The listener's runtime waits for David's yes (docs/design/translator-live.md)
#[cfg(any(target_os = "android", target_os = "linux"))]
fn ears(_: &Path, _: Options) -> Result<crate::talk::Ears, Error> {
    Err(Error::Unsupported)
}

fn fits(free_mb: fn() -> Option<u64>, need: u64) -> Result<(), Error> {
    let need_mb = need + LEFT_MB;
    match free_mb() {
        Some(free_mb) if free_mb < need_mb => Err(Error::Memory { need_mb, free_mb }),
        _ => Ok(()),
    }
}

/// What the system could give without ending other programs; `None` where it
/// does not say
fn free_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kb = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()?;
    Some(kb / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_refuses_before_reading_when_memory_is_short() {
        let dir = tempfile::tempdir().unwrap();
        for f in &pack::pack().files {
            std::fs::File::create(dir.path().join(&f.name)).unwrap().set_len(f.size).unwrap();
        }
        let need_mb = pack::pack().memory_mb(Options::default()) + LEFT_MB;
        let refused = Engine::load_with(dir.path(), Options::default(), || Some(1000)).err();
        assert_eq!(refused, Some(Error::Memory { need_mb, free_mb: 1000 }));
        assert!(refused.unwrap().to_string().contains(&format!("needs {need_mb} MB and 1000 MB are free")));
    }

    #[test]
    fn a_missing_file_is_named_first() {
        let dir = tempfile::tempdir().unwrap();
        let first = pack::pack().files[0].name.clone();
        assert_eq!(Engine::load(dir.path(), Options::default()).err(), Some(Error::Models { file: first }));
    }
}

//! The interface. An `Engine` holds the models in this process; one `Talk` at
//! a time runs on it, on two threads its caller begins. Every method may be called from
//! any thread, and nothing here writes sound or words anywhere.

use crate::listen::Recogniser;
use crate::talk::{caught, Running};
use crate::tongues::Tongue;
use crate::{pack, Lang};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};

/// Memory that stays free for the rest of the device
const LEFT_MB: u64 = 300;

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
    Translated {
        line: u64,
        lang: Lang,
        solid: String,
        open: String,
        /// new solid words: how long ago the first sound since the solid
        /// words before them was fed. Else 0
        after_ms: u64,
    },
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
    /// line is over. `made` is told beginnings of it while the rest is made;
    /// the last word of each may still grow.
    /// It answers whether the rest is wanted: where not, this stops there and
    /// fails.
    fn translate(&mut self, from: Lang, to: Lang, source: &str, committed: &str, last: bool, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error>;

    /// A translation of a piece of written text, whatever language it is in
    fn write(&mut self, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error>;

    /// `write`, where the person said what language it is in
    fn write_from(&mut self, _from: &Tongue, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.write(to, source, made)
    }
}

pub(crate) struct Models {
    pub recogniser: Box<dyn Recogniser>,
    pub translator: Box<dyn Translator>,
}

/// Runs work on a thread of the caller's, which belongs to what the caller
/// runs for (the app: a sitting). Whether it began; never on this thread
pub type Begin<'a> = &'a dyn Fn(Box<dyn FnOnce() + Send>) -> bool;

enum State {
    Unloaded,
    Idle(Models),
    Talking(Running),
    /// the talk's threads finish what they are at, without the lock held:
    /// `feed` must never wait
    Stopping,
}

/// What a talk's threads gave back; both, and it is over
#[derive(Default)]
struct Back {
    recogniser: Option<Option<Box<dyn Recogniser>>>,
    translator: Option<Option<Box<dyn Translator>>>,
}

/// Shared with the talk's threads: the last of them to end puts the models
/// back, or frees them where nobody has the engine any more
pub(crate) struct Shared {
    state: Mutex<State>,
    back: Mutex<Back>,
    stopped: Condvar,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    // until no talk is ending
    fn ended<'a>(&self, mut state: MutexGuard<'a, State>) -> MutexGuard<'a, State> {
        while matches!(&*state, State::Stopping) {
            state = self.stopped.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state
    }

    pub fn heard(&self, recogniser: Option<Box<dyn Recogniser>>) {
        self.gave(|b| b.recogniser = Some(recogniser));
    }

    pub fn translated(&self, translator: Option<Box<dyn Translator>>) {
        self.gave(|b| b.translator = Some(translator));
    }

    // one of the talk's threads is done; a model that broke leaves none worth
    // keeping
    fn gave(&self, put: impl FnOnce(&mut Back)) {
        let mut back = self.back.lock().unwrap_or_else(PoisonError::into_inner);
        put(&mut back);
        let (recogniser, translator) = match std::mem::take(&mut *back) {
            Back { recogniser: Some(r), translator: Some(t) } => (r, t),
            one => return *back = one,
        };
        drop(back);
        let idle = match (recogniser, translator) {
            (Some(recogniser), Some(translator)) => State::Idle(Models { recogniser, translator }),
            _ => State::Unloaded,
        };
        *self.state() = idle;
        self.stopped.notify_all();
    }
}

pub struct Engine {
    shared: Arc<Shared>,
    free_mb: fn() -> Option<u64>,
    /// it has a recogniser too, so it can run a talk
    hears: bool,
}

/// In the place of a recogniser, in an engine for written text
struct Deaf;

impl Recogniser for Deaf {
    fn hear(&mut self, _: &[i16]) -> Result<String, Error> {
        Err(Error::NotLoaded)
    }
    fn finish(&mut self) -> Result<String, Error> {
        Err(Error::NotLoaded)
    }
}

impl Engine {
    /// Reads the models in `folder` (`pack`), which takes seconds. Refuses,
    /// before it reads any, if they are not all there or do not fit.
    pub fn load(folder: &Path) -> Result<Engine, Error> {
        Self::load_with(folder, free_mb)
    }

    fn load_with(folder: &Path, free_mb: fn() -> Option<u64>) -> Result<Engine, Error> {
        let pack = pack::pack();
        pack.present(folder)?;
        fits(free_mb, pack.memory_mb())?;
        Ok(Engine::of(models(folder)?))
    }

    /// For written text alone (`write`), by whatever runs the model on this device: a talk needs `load`
    pub fn text(translator: Box<dyn Translator>) -> Engine {
        let mut engine = Engine::of(Models { recogniser: Box::new(Deaf), translator });
        engine.hears = false;
        engine
    }

    /// `text` with this library's own way to run the model at `folder`, on a phone's graphics card
    #[cfg(target_os = "android")]
    pub fn load_text(folder: &Path) -> Result<Engine, Error> {
        let pack = pack::text();
        pack.present(folder)?;
        fits(free_mb, pack.memory_mb())?;
        Ok(Engine::text(Box::new(crate::native::Native::open(&folder.join("translate.gguf"), Some(&folder.join("translate.cache")))?)))
    }

    /// Whether a talk can run on it
    pub fn hears(&self) -> bool {
        self.hears
    }

    pub(crate) fn of(models: Models) -> Engine {
        Engine { shared: Arc::new(Shared { state: Mutex::new(State::Idle(models)), back: Mutex::default(), stopped: Condvar::new() }), free_mb, hears: true }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.shared.state()
    }

    /// Begins a talk. Its events end after `stop`, `abandon` or
    /// `Failed`. Waits for a talk that is ending.
    pub fn start(&self, talk: Talk, begin: Begin) -> Result<Receiver<Event>, Error> {
        if talk.theirs == talk.mine {
            return Err(Error::Languages);
        }
        if !self.hears {
            return Err(Error::NotLoaded);
        }
        let mut state = self.shared.ended(self.state());
        match &*state {
            State::Talking(_) | State::Stopping => return Err(Error::Busy),
            State::Unloaded => return Err(Error::NotLoaded),
            State::Idle(_) => fits(self.free_mb, 0)?,
        }
        let State::Idle(models) = std::mem::replace(&mut *state, State::Unloaded) else { return Err(Error::NotLoaded) };
        let (running, halves, events) = Running::new(models, talk, &self.shared);
        *state = State::Talking(running);
        drop(state);
        if !halves.begin(begin) {
            self.abandon();
            return Err(Error::Broke { detail: "no thread to run on".into() });
        }
        Ok(events)
    }

    /// Translates one of the `pieces` of a written text, on this thread, while
    /// no talk is on. `made` is told beginnings of it while the rest is made.
    /// It answers whether the rest is wanted: where not, this stops there and
    /// gives the models back.
    /// Waits for a talk that is ending, and the next `start` for this.
    pub fn write(&self, to: &Tongue, piece: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.write_from(None, to, piece, made)
    }

    /// `write`. `from`: the person said what language it is in
    pub fn write_from(&self, from: Option<&Tongue>, to: &Tongue, piece: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        let mut state = self.shared.ended(self.state());
        match &*state {
            State::Talking(_) | State::Stopping => return Err(Error::Busy),
            State::Unloaded => return Err(Error::NotLoaded),
            State::Idle(_) => fits(self.free_mb, 0)?,
        }
        let State::Idle(mut models) = std::mem::replace(&mut *state, State::Stopping) else { return Err(Error::NotLoaded) };
        drop(state);
        let written = caught(|| match from {
            Some(from) => models.translator.write_from(from, to, piece, made),
            None => models.translator.write(to, piece, made),
        });
        // a model that broke is not worth keeping
        *self.state() = if written.is_ok() { State::Idle(models) } else { State::Unloaded };
        self.shared.stopped.notify_all();
        written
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

    /// Ends the talk without waiting: what was fed and not yet translated is
    /// dropped, and no event comes after this returns. The line being worked
    /// on is finished behind it, and the next `start` waits for that. The
    /// models stay loaded.
    pub fn abandon(&self) {
        let mut state = self.state();
        if !matches!(&*state, State::Talking(_)) {
            return;
        }
        let State::Talking(running) = std::mem::replace(&mut *state, State::Stopping) else { return };
        drop(state);
        running.abandon();
    }

    /// `stop`, then gives the models' memory back. `load` makes a new engine.
    pub fn unload(&self) {
        *self.settled() = State::Unloaded;
    }

    /// The state with no talk on
    fn settled(&self) -> MutexGuard<'_, State> {
        let mut state = self.shared.ended(self.state());
        if !matches!(&*state, State::Talking(_)) {
            return state;
        }
        let State::Talking(running) = std::mem::replace(&mut *state, State::Stopping) else { return state };
        running.sound.close();
        self.shared.ended(state)
    }
}

/// A talk going on ends as by `stop`, and nobody waits for it: its threads
/// give the memory back
impl Drop for Engine {
    fn drop(&mut self) {
        if let State::Talking(running) = &*self.state() {
            running.sound.close();
        }
    }
}

#[cfg(any(target_os = "android", target_os = "linux"))]
fn models(folder: &Path) -> Result<Models, Error> {
    // the device's own programs for its GPU, kept beside the models
    let translator = crate::native::Native::open(
        &folder.join("translate.gguf"),
        Some(&folder.join("translate.cache")),
    )?;
    let recogniser = crate::native::Listener::open(folder)?;
    Ok(Models {
        recogniser: Box::new(recogniser),
        translator: Box::new(translator),
    })
}

#[cfg(not(any(target_os = "android", target_os = "linux")))]
fn models(_: &Path) -> Result<Models, Error> {
    Err(Error::Unsupported)
}

fn fits(free_mb: fn() -> Option<u64>, need: u64) -> Result<(), Error> {
    let need_mb = need + LEFT_MB;
    match free_mb() {
        Some(free_mb) if free_mb < need_mb => Err(Error::Memory { need_mb, free_mb }),
        _ => Ok(()),
    }
}

/// Whether `need` MB can be had now, with what stays free for the rest of the device
pub fn room(need: u64) -> Result<(), Error> {
    fits(free_mb, need)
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
        let need_mb = pack::pack().memory_mb() + LEFT_MB;
        let refused = Engine::load_with(dir.path(), || Some(1000)).err();
        assert_eq!(
            refused,
            Some(Error::Memory {
                need_mb,
                free_mb: 1000
            })
        );
        assert!(refused
            .unwrap()
            .to_string()
            .contains(&format!("needs {need_mb} MB and 1000 MB are free")));
    }

    #[test]
    fn a_missing_file_is_named_first() {
        let dir = tempfile::tempdir().unwrap();
        let first = pack::pack().files[0].name.clone();
        assert_eq!(
            Engine::load(dir.path()).err(),
            Some(Error::Models { file: first })
        );
    }
}

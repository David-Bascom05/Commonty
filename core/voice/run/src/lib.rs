//! Running Dictation on this device (docs/design/dictation.md, How it fits
//! together): `start` opens the microphone and fills a locked, zeroed buffer;
//! `stop` closes the microphone at once, hands the audio to the engine, zeroes
//! it, and returns the text (a dictation) or the transcript (a meeting).
//! The microphone is opened only between the two, and no audio is written
//! anywhere. The models come from the store, hashed again before each load.
use commonty_ai_engine::{Ggml, Vad, VadParams};
use commonty_ai_runtime::backend::{Backend, Described, Done, Error as BackendError, Event, Flow, Job, LoadSpec};
use commonty_ai_runtime::store::Store;
use commonty_voice::audio::{AudioBuffer, MAX_SECONDS};
use commonty_voice::dictate::{self, Dictated, Refused};
use commonty_voice::meeting::{Meeting, Speech};
use commonty_voice::models::{self, Role};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};
use live::Hearing;

mod live;
pub mod worker;

/// A meeting may be recorded this long (two hours); a dictation, ten minutes.
pub const MEETING_SECONDS: usize = 2 * 3600;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Dictation,
    Meeting,
}

/// Where the audio goes, on the audio thread: quick, never blocking.
pub type Sink = Box<dyn FnMut(&[f32]) + Send>;

/// Something that is listening: dropping it stops and closes the microphone.
pub trait Capture: Send {
    fn level(&self) -> f32;
}

/// Where audio comes from: the app's microphone (a thread of the sitting, which
/// the lock ends), or a script in the tests.
pub trait Source: Send + Sync {
    fn open(&self, device: Option<&str>, sink: Sink) -> Result<Box<dyn Capture>, String>;
}

/// The loaded models.
pub struct Engines {
    pub ears: Arc<dyn Backend>,
    pub brain: Option<Arc<dyn Backend>>,
    pub vad: Option<Mutex<Vad>>,
    /// Starts loading in the background (the engine's process): what a recording's start does, so that the
    /// models are in by the time the person has finished speaking
    pub warm: Option<Arc<dyn Fn() + Send + Sync>>,
    /// The small speech model hears here: it begins anew with each piece it is given (`live`)
    pub small: bool,
}

/// Speech to text: Qwen3-ASR, if it is here, for the languages it has (all but what the person pinned that it lacks), and Whisper
/// for those, loaded the first time one is wanted and only if it was downloaded. Without Qwen3-ASR the small Whisper hears all.
pub struct Ears {
    first: Ggml,
    small: bool,
    // the language the small model heard in this recording: naming it takes as long as writing the words down, so it is done once
    language: Mutex<Option<String>>,
    dir: std::path::PathBuf,
    whisper: Mutex<Option<Arc<Ggml>>>,
}

/// From this much sound on (two seconds) the language heard is taken for the recording's.
const TELLS: usize = 2 * 16_000;

impl Ears {
    /// Loads Qwen3-ASR (and its audio part) from the store, or the small Whisper if it is not here, each file checked first: with a
    /// graphics card when the build has one and it works, on the processor if not.
    pub fn open(dir: &Path) -> Result<Ears, String> {
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        let first = Ggml::new();
        let large = models::here(&store, Role::Ears).then(|| models::ears_ready(&store)).flatten();
        if let Some((model, projector)) = &large {
            first.load(&spec(&models::wanted(Role::Ears).file.sha256, 0), model, Some(projector)).map_err(|e| e.to_string())?;
        } else {
            let model = models::ready(&store, Role::Small).ok_or("Dictation's speech model is not downloaded yet")?;
            first.load(&spec(&models::wanted(Role::Small).file.sha256, 0), &model, None).map_err(|e| e.to_string())?;
        }
        Ok(Ears { first, small: large.is_none(), language: Mutex::new(None), dir: dir.to_path_buf(), whisper: Mutex::new(None) })
    }

    // no one language set: the first stretch long enough to tell says it, and the rest of the recording is heard in it
    fn small(&self, pcm: &[f32], languages: &[String], context: &[String], out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        let known = self.language.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let mut job = Job::Transcribe { pcm: pcm.to_vec(), languages: known.map_or_else(|| languages.to_vec(), |l| vec![l]), context: context.to_vec() };
        let done = self.first.run(&job, &mut |e| {
            if let Event::Segment { lang: Some(l), text, .. } = &e {
                if pcm.len() >= TELLS && !text.is_empty() {
                    self.language.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_with(|| l.clone());
                }
            }
            out(e)
        });
        if let Job::Transcribe { pcm, .. } = &mut job {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        done
    }

    fn whisper(&self) -> Result<Arc<Ggml>, BackendError> {
        let mut w = self.whisper.lock().unwrap_or_else(|e| e.into_inner());
        if w.is_none() {
            let store = Store::new(&self.dir).map_err(|e| BackendError::Engine(e.to_string()))?;
            // the large one if it was downloaded, or the small one, which has the same languages
            let found = [Role::Whisper, Role::Small].into_iter().find_map(|r| models::ready(&store, r).map(|p| (r, p)));
            let (role, path) = found.ok_or_else(|| BackendError::Engine("The language you chose needs Whisper: download it in Dictation's settings. It is not downloaded yet".into()))?;
            let g = Ggml::new();
            g.load(&spec(&models::wanted(role).file.sha256, 0), &path, None)?;
            *w = Some(Arc::new(g));
        }
        Ok(w.as_ref().expect("just set").clone())
    }
}

impl Backend for Ears {
    fn describe(&self) -> Described {
        self.first.describe()
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {
        self.first.unload();
        *self.whisper.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        match job {
            Job::Transcribe { languages, .. } if !self.small && models::needs_whisper(languages) => self.whisper()?.run(job, out),
            Job::Transcribe { pcm, languages, context } if self.small && languages.len() != 1 => self.small(pcm, languages, context, out),
            _ => self.first.run(job, out),
        }
    }
    fn hurry(&self) {
        self.first.hurry();
    }
    fn clear(&self, slot: u32) -> Result<(), BackendError> {
        *self.language.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.first.clear(slot)
    }
}

/// The two models as one backend: recognition goes to the speech model, chat to the clean-up model.
/// This is what runs in the worker process. The speech model is there first; the clean-up model loads
/// behind it, and a chat request waits for it, so that hearing never waits for clean-up to load.
pub struct Pair {
    pub ears: Ears,
    brain: Mutex<Brain>,
    loaded: std::sync::Condvar,
}

enum Brain {
    Loading,
    Ready(Option<Arc<Ggml>>),
}

impl Pair {
    /// `brain` loads on its own thread (nothing: no clean-up model here); the speech model is already in.
    pub fn new(ears: Ears, load_brain: impl FnOnce() -> Option<Ggml> + Send + 'static) -> Arc<Pair> {
        let pair = Arc::new(Pair { ears, brain: Mutex::new(Brain::Loading), loaded: std::sync::Condvar::new() });
        let p = pair.clone();
        // ends when the model is in; the worker process is ended by its owner, and this with it
        std::thread::spawn(move || {
            let b = load_brain().map(Arc::new);
            *p.brain.lock().unwrap_or_else(|e| e.into_inner()) = Brain::Ready(b);
            p.loaded.notify_all();
        });
        pair
    }

    fn brain(&self) -> Option<Arc<Ggml>> {
        let mut g = self.brain.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            match &*g {
                Brain::Ready(b) => return b.clone(),
                Brain::Loading => g = self.loaded.wait(g).unwrap_or_else(|e| e.into_inner()),
            }
        }
    }
}

impl Backend for Pair {
    fn describe(&self) -> Described {
        self.ears.describe()
    }
    fn load(&self, _: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), BackendError> {
        Ok(())
    }
    fn unload(&self) {}
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, BackendError> {
        match job {
            Job::Transcribe { .. } => self.ears.run(job, out),
            _ => self.brain().ok_or(BackendError::NotLoaded)?.run(job, out),
        }
    }
    fn hurry(&self) {
        self.ears.hurry();
    }
    fn clear(&self, slot: u32) -> Result<(), BackendError> {
        self.ears.clear(slot)
    }
}

/// What the worker process does when the app starts it: load the models of `init` and serve on standard input and output.
pub fn serve_worker() -> i32 {
    worker::serve(std::io::stdin(), std::io::stdout().lock(), |init| {
        let ears = Ears::open(Path::new(&init.dir))?;
        let (want_brain, dir) = (init.brain, init.dir.clone());
        Ok(Pair::new(ears, move || {
            if !want_brain {
                return None;
            }
            let store = Store::new(Path::new(&dir)).ok()?;
            let p = models::ready(&store, Role::Brain)?;
            let b = Ggml::new();
            b.load(&spec(&models::wanted(Role::Brain).file.sha256, 4096), &p, None).ok()?;
            Some(b)
        }) as Arc<dyn Backend>)
    })
}

impl Engines {
    /// Loads what the store holds, each file hashed again first. The speech
    /// model is needed; the clean-up model and the VAD are used if present.
    pub fn from_store(dir: &Path, load_brain: bool) -> Result<Engines, String> {
        commonty_ai_engine::cpu_supported()?;
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        let ears = Ears::open(dir)?;
        let brain = if load_brain {
            models::ready(&store, Role::Brain).and_then(|p| {
                let b = Ggml::new();
                b.load(&spec(&models::wanted(Role::Brain).file.sha256, 4096), &p, None).ok()?;
                Some(b)
            })
        } else {
            None
        };
        let vad = models::ready(&store, Role::Voice).and_then(|p| Vad::open(&p, 2).ok()).map(Mutex::new);
        Ok(Engines { small: ears.small, ears: Arc::new(ears), brain: brain.map(|b| Arc::new(b) as Arc<dyn Backend>), vad, warm: None })
    }

    /// The same models in a process of their own (`worker`): `command` starts it (the app itself,
    /// with its worker flag). Nothing is loaded here but the voice detection; the worker loads the
    /// rest, hashing each file again first, when it is first asked.
    pub fn supervised(dir: &Path, load_brain: bool, command: Arc<dyn Fn() -> Command + Send + Sync>) -> Result<Engines, String> {
        commonty_ai_engine::cpu_supported()?;
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        if !models::can_hear(&store) {
            return Err("Dictation's speech model is not downloaded yet".into());
        }
        let brain_here = load_brain && store.path(&models::wanted(Role::Brain).file).is_some();
        let worker = Arc::new(worker::Worker::new(command, worker::Init { dir: dir.to_string_lossy().into_owned(), brain: brain_here }));
        let vad = models::ready(&store, Role::Voice).and_then(|p| Vad::open(&p, 2).ok()).map(Mutex::new);
        let warm = worker.clone();
        Ok(Engines { ears: worker.clone(), brain: brain_here.then_some(worker as Arc<dyn Backend>), vad, warm: Some(Arc::new(move || warm.warm())), small: !models::here(&store, Role::Ears) })
    }
}

fn spec(sha: &str, context: u32) -> LoadSpec {
    LoadSpec { sha256: sha.into(), context, slots: 1, gpu_layers: None, cpu_moe: 0, threads: 0 }
}

/// Where the speech is: the VAD's answer, or (no VAD downloaded yet) the whole
/// recording, which the windows then cut.
fn speech_of(engines: &Engines, pcm: &[f32]) -> Result<Vec<Speech>, String> {
    Ok(match &engines.vad {
        Some(v) => v
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .speech(pcm, VadParams::default())
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|s| Speech { start: s.start, end: s.end })
            .collect(),
        None => vec![Speech { start: 0.0, end: pcm.len() as f32 / dictate::RATE as f32 }],
    })
}

/// What a finished recording needs to know.
pub struct Context<'a> {
    pub account: &'a Account,
    pub device: &'a Device,
    pub vocab: &'a Vocabulary,
    pub device_name: &'a str,
    /// the receiving app's name, for a dictation
    pub app: Option<&'a str>,
    pub id: &'a str,
    pub title: &'a str,
    pub now: u64,
    /// the person's own notes in a meeting, with their times
    pub notes: &'a [(f32, String)],
}

pub enum Finished {
    Dictation(Box<Dictated>),
    Meeting(Meeting),
}

struct Active {
    /// which recording this is: whoever began it ends it by this, and never another
    run: u64,
    /// the longest it lasts, whatever the microphone gives
    most: std::time::Duration,
    kind: Kind,
    buf: Arc<Mutex<AudioBuffer>>,
    capture: Box<dyn Capture>,
    started: std::time::Instant,
    /// a dictation is written down while it is spoken
    hearing: Option<Hearing>,
}

/// Where the models are and how to start the process that holds them.
type Supervision = (std::path::PathBuf, Arc<dyn Fn() -> Command + Send + Sync>);

pub struct Recorder {
    source: Arc<dyn Source>,
    engines: Arc<Mutex<Option<Arc<Engines>>>>,
    active: Mutex<Option<Active>>,
    // recognition on another of the member's devices, for a dictation when this one has no speech model
    helper: Mutex<Option<Arc<dyn Backend>>>,
    // how to start the engine's own process (`worker`); none: the models are loaded in this process
    command: Mutex<Option<Supervision>>,
    // how many recordings were begun: the last one's number
    runs: std::sync::atomic::AtomicU64,
    // a recording the engine could not recognise, in memory only, for one more try (`retry`)
    kept: Mutex<Option<(Kind, Vec<f32>)>>,
    // the words of a dictation so far, while it is spoken (zeroed when it ends), and what to expect of it
    heard: Arc<Mutex<String>>,
    hint: Mutex<(Vec<String>, Vec<String>)>,
}

/// The lock drops the recorder: a recording in the air ends with it. Without this the thread that listens to it would never hear that
/// it is over, and would keep its sound and the engine after the lock.
impl Drop for Recorder {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Recorder {
    pub fn new(source: Arc<dyn Source>) -> Recorder {
        Recorder { source, engines: Arc::new(Mutex::new(None)), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), runs: Default::default(), kept: Mutex::new(None), heard: Arc::new(Mutex::new(String::new())), hint: Mutex::new((Vec::new(), Vec::new())) }
    }

    /// Engines already loaded (the tests', or kept from a first run).
    pub fn with_engines(source: Arc<dyn Source>, engines: Engines) -> Recorder {
        Recorder { source, engines: Arc::new(Mutex::new(Some(Arc::new(engines)))), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), runs: Default::default(), kept: Mutex::new(None), heard: Arc::new(Mutex::new(String::new())), hint: Mutex::new((Vec::new(), Vec::new())) }
    }

    /// Runs the models in a process of their own, started with `command` (the app itself with its worker
    /// flag): one that does not answer is ended by its process id and started again with the same audio.
    /// A recording's start begins loading the models in `dir`, so that they are in when it ends.
    pub fn supervise(&self, dir: &Path, command: Arc<dyn Fn() -> Command + Send + Sync>) {
        *self.command.lock().unwrap_or_else(|e| e.into_inner()) = Some((dir.to_path_buf(), command));
    }

    // the models start loading as the person starts to speak (supervised engines only)
    fn warm(&self, kind: Kind) {
        let Some((dir, _)) = self.command.lock().unwrap_or_else(|e| e.into_inner()).clone() else { return };
        if let Ok(e) = self.engines(&dir, kind) {
            if let Some(w) = &e.warm {
                w();
            }
        }
    }

    /// The languages the person speaks and the words to expect, for the words shown while a dictation is spoken (the recording's own
    /// final pass is given them by its `Context`).
    pub fn hint(&self, languages: Vec<String>, context: Vec<String>) {
        *self.hint.lock().unwrap_or_else(|e| e.into_inner()) = (languages, context);
    }

    /// The words of the dictation so far, as the engine heard them a moment ago; empty when nothing is being said, when the engine is
    /// not up yet, or when this computer is too slow to hear while it is spoken.
    pub fn heard(&self) -> String {
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// Whether a recording is kept for `retry`.
    pub fn has_kept(&self) -> bool {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// One more try with the recording the engine could not recognise.
    pub fn retry(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let (kind, mut pcm) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("There is no recording to try again")?;
        let result = self.finish(kind, &pcm, None, dir, ctx);
        self.settle(kind, &mut pcm, &result);
        result.map_err(|e| e.to_string())
    }

    // zeroes the audio, unless the engine failed it (it did not start, has no model, said no or did not answer): then it is kept
    // in memory for `retry`. With no speech in it there is nothing to try again
    fn settle(&self, kind: Kind, pcm: &mut Vec<f32>, result: &Result<Finished, Refused>) {
        if matches!(result, Err(Refused::Engine(_))) {
            *self.kept.lock().unwrap_or_else(|e| e.into_inner()) = Some((kind, std::mem::take(pcm)));
        } else {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
    }

    /// A helper that recognises a dictation when this device cannot (its speech model is not here).
    /// Its text is typed as heard: the clean-up model is on this device or not at all.
    pub fn use_helper(&self, helper: Arc<dyn Backend>) {
        *self.helper.lock().unwrap_or_else(|e| e.into_inner()) = Some(helper);
    }

    pub fn recording(&self) -> Option<(Kind, f32)> {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| (a.kind, a.started.elapsed().as_secs_f32()))
    }

    pub fn level(&self) -> f32 {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map_or(0.0, |a| a.capture.level())
    }

    /// The recording that goes on now, if one does (`start`).
    pub fn run(&self) -> Option<u64> {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().map(|a| a.run)
    }

    /// Whether the recording `run` (`start`) goes on.
    pub fn goes_on(&self, run: u64) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.run == run)
    }

    /// Whether the recording `run` goes on although nothing more of it is kept: whoever began it ends it now.
    pub fn is_full(&self, run: u64) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref().is_some_and(|a| a.run == run && (a.started.elapsed() >= a.most || a.buf.lock().unwrap_or_else(|e| e.into_inner()).is_full()))
    }

    /// Opens the microphone, and says which recording this is. One at a time.
    pub fn start(&self, kind: Kind, microphone: Option<&str>) -> Result<u64, String> {
        let mut active = self.active.lock().unwrap_or_else(|e| e.into_inner());
        if active.is_some() {
            return Err("Already recording".into());
        }
        // a new recording replaces the one kept for another try
        if let Some((_, mut old)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take() {
            old.iter_mut().for_each(|s| *s = 0.0);
        }
        let seconds = if kind == Kind::Meeting { MEETING_SECONDS } else { MAX_SECONDS };
        let buf = Arc::new(Mutex::new(AudioBuffer::new(seconds)));
        let sink_buf = buf.clone();
        let capture = self.source.open(microphone, Box::new(move |s| {
            sink_buf.lock().unwrap_or_else(|e| e.into_inner()).push(s);
        }))?;
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let hearing = (kind == Kind::Dictation).then(|| {
            let hint = self.hint.lock().unwrap_or_else(|e| e.into_inner()).clone();
            Hearing::begin(buf.clone(), self.engines.clone(), self.heard.clone(), hint)
        });
        let run = self.runs.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        let most = std::time::Duration::from_secs(seconds as u64);
        *active = Some(Active { run, most, kind, buf, capture, started: std::time::Instant::now(), hearing });
        drop(active);
        self.warm(kind);
        Ok(run)
    }

    /// Stops listening and recognises what was heard. The microphone is
    /// closed before anything else happens, and the audio is zeroed after.
    pub fn stop(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        self.stop_if(|_| true, dir, ctx)
    }

    /// The same for the recording `run` alone: another one goes on.
    pub fn stop_run(&self, run: u64, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        self.stop_if(|a| a.run == run, dir, ctx)
    }

    fn stop_if(&self, which: impl FnOnce(&Active) -> bool, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let a = self.active.lock().unwrap_or_else(|e| e.into_inner()).take_if(|a| which(a)).ok_or("Not recording")?;
        let Active { kind, buf, capture, hearing, .. } = a;
        drop(capture);
        let pcm: Vec<f32> = buf.lock().unwrap_or_else(|e| e.into_inner()).samples().to_vec();
        let result = self.finish(kind, &pcm, hearing, dir, ctx);
        self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.forget();
        buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut pcm = pcm;
        self.settle(kind, &mut pcm, &result);
        result.map_err(|e| e.to_string())
    }

    /// A decoded file's transcript (a recording in Files, or a film's sound):
    /// the VAD finds the speech, each window is recognised. Never touches the
    /// microphone, and needs only the speech model.
    pub fn transcribe(&self, dir: &Path, pcm: &[f32], device: &Device, vocab: &Vocabulary, still: &dyn Fn() -> bool) -> Result<commonty_voice::recording::Transcribed, String> {
        let engines = self.engines(dir, Kind::Meeting)?;
        let speech = speech_of(&engines, pcm)?;
        let done = commonty_voice::recording::transcribe(engines.ears.as_ref(), pcm, &speech, device, vocab, still).map_err(|e| e.to_string());
        self.forget();
        done
    }

    /// The clean-up model's turn on a dictation already typed: what it makes of it, if the guard passes it and it differs.
    /// Never waited for by the typing: run it behind.
    pub fn tidy(&self, dir: &Path, t: &dictate::Tidy) -> Option<String> {
        let engines = self.engines(dir, Kind::Dictation).ok()?;
        t.run(engines.brain.as_deref()?)
    }

    /// Throws the recording `run` away; another one goes on.
    pub fn cancel_run(&self, run: u64) {
        let a = self.active.lock().unwrap_or_else(|e| e.into_inner()).take_if(|a| a.run == run);
        self.throw_away(a);
    }

    /// Throws the recording away, and the one kept for another try.
    pub fn cancel(&self) {
        if let Some((_, mut pcm)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take() {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        let a = self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        self.throw_away(a);
    }

    fn throw_away(&self, a: Option<Active>) {
        if let Some(a) = a {
            drop(a.capture);
            if let Some(h) = &a.hearing {
                let engines = self.engines.lock().unwrap_or_else(|e| e.into_inner()).clone();
                h.over(engines.as_ref().map(|e| e.ears.as_ref()));
            }
            self.forget();
            self.heard.lock().unwrap_or_else(|e| e.into_inner()).clear();
            a.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    /// A speech model has come: the next recording opens the engine again, with the best one there is.
    pub fn models_changed(&self) {
        *self.engines.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    // the engine keeps nothing of a recording that is over
    fn forget(&self) {
        let engines = self.engines.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some(e) = engines {
            let _ = e.ears.clear(0);
        }
    }

    fn engines(&self, dir: &Path, kind: Kind) -> Result<Arc<Engines>, String> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            let command = self.command.lock().unwrap_or_else(|e| e.into_inner()).clone();
            *e = Some(Arc::new(match command {
                Some((_, c)) => Engines::supervised(dir, kind == Kind::Dictation, c)?,
                None => Engines::from_store(dir, kind == Kind::Dictation)?,
            }));
        }
        Ok(e.as_ref().expect("just set").clone())
    }

    fn finish(&self, kind: Kind, pcm: &[f32], hearing: Option<Hearing>, dir: &Path, ctx: &Context) -> Result<Finished, Refused> {
        let engines = match self.engines(dir, kind) {
            Ok(e) => e,
            Err(e) => {
                if let Some(h) = &hearing {
                    h.over(None);
                }
                let helper = self.helper.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return match (kind, helper) {
                    (Kind::Dictation, Some(h)) => dictate::dictate(h.as_ref(), None, pcm, ctx.app, ctx.account, ctx.device, ctx.vocab, ctx.device_name, ctx.id, ctx.now)
                        .map(|d| Finished::Dictation(Box::new(d))),
                    _ => Err(Refused::Engine(e)),
                };
            }
        };
        match kind {
            // the text at once; the clean-up model, if it has something to do, runs behind it (`Recorder::tidy`)
            Kind::Dictation => dictate::dictate_now(
                &hearing.unwrap_or_default().finish(engines.ears.as_ref(), engines.small, pcm),
                engines.brain.as_deref(),
                pcm,
                ctx.app,
                ctx.account,
                ctx.device,
                ctx.vocab,
                ctx.device_name,
                ctx.id,
                ctx.now,
            )
            .map(|d| Finished::Dictation(Box::new(d))),
            Kind::Meeting => {
                let speech = speech_of(&engines, pcm).map_err(Refused::Engine)?;
                dictate::meeting(engines.ears.as_ref(), pcm, &speech, ctx.notes, ctx.title, ctx.id, ctx.now, ctx.device, ctx.vocab)
                    .map(Finished::Meeting)
            }
        }
    }
}

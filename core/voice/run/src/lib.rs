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
use commonty_voice::dictate::{self, Dictated};
use commonty_voice::meeting::{Meeting, Speech};
use commonty_voice::models::{self, Role};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use std::path::Path;
use std::process::Command;
use std::sync::{Arc, Mutex};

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
}

/// The two models as one backend: recognition goes to the speech model, chat to the clean-up model.
/// This is what runs in the worker process.
pub struct Pair {
    pub ears: Ggml,
    pub brain: Option<Ggml>,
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
            _ => self.brain.as_ref().ok_or(BackendError::NotLoaded)?.run(job, out),
        }
    }
    fn clear(&self, _: u32) -> Result<(), BackendError> {
        Ok(())
    }
}

/// What the worker process does when the app starts it: load the models of `init` and serve on standard input and output.
pub fn serve_worker() -> i32 {
    worker::serve(std::io::stdin().lock(), std::io::stdout().lock(), |init| {
        let store = Store::new(Path::new(&init.dir)).map_err(|e| e.to_string())?;
        let ears_path = models::ready(&store, Role::Ears).ok_or("Dictation's speech model is not downloaded yet")?;
        let ears = Ggml::new();
        ears.load(&spec(&models::wanted(Role::Ears).file.sha256, 0), &ears_path, None).map_err(|e| e.to_string())?;
        let brain = if init.brain {
            models::ready(&store, Role::Brain).and_then(|p| {
                let b = Ggml::new();
                b.load(&spec(&models::wanted(Role::Brain).file.sha256, 4096), &p, None).ok()?;
                Some(b)
            })
        } else {
            None
        };
        Ok(Arc::new(Pair { ears, brain }) as Arc<dyn Backend>)
    })
}

impl Engines {
    /// Loads what the store holds, each file hashed again first. The speech
    /// model is needed; the clean-up model and the VAD are used if present.
    pub fn from_store(dir: &Path, load_brain: bool) -> Result<Engines, String> {
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        let ears_path = models::ready(&store, Role::Ears).ok_or("Dictation's speech model is not downloaded yet")?;
        let ears = Ggml::new();
        ears.load(&spec(&models::wanted(Role::Ears).file.sha256, 0), &ears_path, None).map_err(|e| e.to_string())?;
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
        Ok(Engines { ears: Arc::new(ears), brain: brain.map(|b| Arc::new(b) as Arc<dyn Backend>), vad })
    }

    /// The same models in a process of their own (`worker`): `command` starts it (the app itself,
    /// with its worker flag). Nothing is loaded here but the voice detection; the worker loads the
    /// rest, hashing each file again first, when it is first asked.
    pub fn supervised(dir: &Path, load_brain: bool, command: Arc<dyn Fn() -> Command + Send + Sync>) -> Result<Engines, String> {
        let store = Store::new(dir).map_err(|e| e.to_string())?;
        if store.path(&models::wanted(Role::Ears).file).is_none() {
            return Err("Dictation's speech model is not downloaded yet".into());
        }
        let brain_here = load_brain && store.path(&models::wanted(Role::Brain).file).is_some();
        let worker = Arc::new(worker::Worker::new(command, worker::Init { dir: dir.to_string_lossy().into_owned(), brain: brain_here }));
        let vad = models::ready(&store, Role::Voice).and_then(|p| Vad::open(&p, 2).ok()).map(Mutex::new);
        Ok(Engines { ears: worker.clone(), brain: brain_here.then_some(worker as Arc<dyn Backend>), vad })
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
    Dictation(Dictated),
    Meeting(Meeting),
}

struct Active {
    kind: Kind,
    buf: Arc<Mutex<AudioBuffer>>,
    capture: Box<dyn Capture>,
    started: std::time::Instant,
}

pub struct Recorder {
    source: Arc<dyn Source>,
    engines: Mutex<Option<Arc<Engines>>>,
    active: Mutex<Option<Active>>,
    // recognition on another of the member's devices, for a dictation when this one has no speech model
    helper: Mutex<Option<Arc<dyn Backend>>>,
    // how to start the engine's own process (`worker`); none: the models are loaded in this process
    command: Mutex<Option<Arc<dyn Fn() -> Command + Send + Sync>>>,
    // a recording the engine did not answer for, in memory only, for one more try (`retry`)
    kept: Mutex<Option<(Kind, Vec<f32>)>>,
}

impl Recorder {
    pub fn new(source: Arc<dyn Source>) -> Recorder {
        Recorder { source, engines: Mutex::new(None), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), kept: Mutex::new(None) }
    }

    /// Engines already loaded (the tests', or kept from a first run).
    pub fn with_engines(source: Arc<dyn Source>, engines: Engines) -> Recorder {
        Recorder { source, engines: Mutex::new(Some(Arc::new(engines))), active: Mutex::new(None), helper: Mutex::new(None), command: Mutex::new(None), kept: Mutex::new(None) }
    }

    /// Runs the models in a process of their own, started with `command` (the app itself with its worker
    /// flag): one that does not answer is ended by its process id and started again with the same audio.
    pub fn supervise(&self, command: Arc<dyn Fn() -> Command + Send + Sync>) {
        *self.command.lock().unwrap_or_else(|e| e.into_inner()) = Some(command);
    }

    /// Whether a recording is kept for `retry`.
    pub fn has_kept(&self) -> bool {
        self.kept.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// One more try with the recording the engine did not answer for.
    pub fn retry(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let (kind, mut pcm) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("There is no recording to try again")?;
        let result = self.finish(kind, &pcm, dir, ctx);
        self.settle(kind, &mut pcm, &result);
        result
    }

    // zeroes the audio, unless the engine did not answer: then it is kept in memory for `retry`
    fn settle(&self, kind: Kind, pcm: &mut Vec<f32>, result: &Result<Finished, String>) {
        if matches!(result, Err(e) if e.contains(worker::NOT_ANSWERING)) {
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

    /// Opens the microphone. One recording at a time.
    pub fn start(&self, kind: Kind, microphone: Option<&str>) -> Result<(), String> {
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
        *active = Some(Active { kind, buf, capture, started: std::time::Instant::now() });
        Ok(())
    }

    /// Stops listening and recognises what was heard. The microphone is
    /// closed before anything else happens, and the audio is zeroed after.
    pub fn stop(&self, dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let a = self.active.lock().unwrap_or_else(|e| e.into_inner()).take().ok_or("Not recording")?;
        let Active { kind, buf, capture, .. } = a;
        drop(capture);
        let pcm: Vec<f32> = buf.lock().unwrap_or_else(|e| e.into_inner()).samples().to_vec();
        let result = self.finish(kind, &pcm, dir, ctx);
        buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        let mut pcm = pcm;
        self.settle(kind, &mut pcm, &result);
        result
    }

    /// A decoded file's transcript (a recording in Files, or a film's sound):
    /// the VAD finds the speech, each window is recognised. Never touches the
    /// microphone, and needs only the speech model.
    pub fn transcribe(&self, dir: &Path, pcm: &[f32], device: &Device, vocab: &Vocabulary, still: &dyn Fn() -> bool) -> Result<commonty_voice::recording::Transcribed, String> {
        let engines = self.engines(dir, Kind::Meeting)?;
        let speech = speech_of(&engines, pcm)?;
        commonty_voice::recording::transcribe(engines.ears.as_ref(), pcm, &speech, device, vocab, still).map_err(|e| e.to_string())
    }

    /// Throws the recording away.
    pub fn cancel(&self) {
        if let Some((_, mut pcm)) = self.kept.lock().unwrap_or_else(|e| e.into_inner()).take() {
            pcm.iter_mut().for_each(|s| *s = 0.0);
        }
        if let Some(a) = self.active.lock().unwrap_or_else(|e| e.into_inner()).take() {
            drop(a.capture);
            a.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    fn engines(&self, dir: &Path, kind: Kind) -> Result<Arc<Engines>, String> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            let command = self.command.lock().unwrap_or_else(|e| e.into_inner()).clone();
            *e = Some(Arc::new(match command {
                Some(c) => Engines::supervised(dir, kind == Kind::Dictation, c)?,
                None => Engines::from_store(dir, kind == Kind::Dictation)?,
            }));
        }
        Ok(e.as_ref().expect("just set").clone())
    }

    fn finish(&self, kind: Kind, pcm: &[f32], dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let engines = match self.engines(dir, kind) {
            Ok(e) => e,
            Err(e) => {
                let helper = self.helper.lock().unwrap_or_else(|e| e.into_inner()).clone();
                return match (kind, helper) {
                    (Kind::Dictation, Some(h)) => dictate::dictate(h.as_ref(), None, pcm, ctx.app, ctx.account, ctx.device, ctx.vocab, ctx.device_name, ctx.id, ctx.now)
                        .map(Finished::Dictation)
                        .map_err(|e| e.to_string()),
                    _ => Err(e),
                };
            }
        };
        match kind {
            Kind::Dictation => dictate::dictate(
                engines.ears.as_ref(),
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
            .map(Finished::Dictation)
            .map_err(|e| e.to_string()),
            Kind::Meeting => {
                let speech = speech_of(&engines, pcm)?;
                dictate::meeting(engines.ears.as_ref(), pcm, &speech, ctx.notes, ctx.title, ctx.id, ctx.now, ctx.device, ctx.vocab)
                    .map(Finished::Meeting)
                    .map_err(|e| e.to_string())
            }
        }
    }
}

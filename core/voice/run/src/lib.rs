//! Running Dictation on this device (docs/design/dictation.md, How it fits
//! together): `start` opens the microphone and fills a locked, zeroed buffer;
//! `stop` closes the microphone at once, hands the audio to the engine, zeroes
//! it, and returns the text (a dictation) or the transcript (a meeting).
//! The microphone is opened only between the two, and no audio is written
//! anywhere. The models come from the store, hashed again before each load.
use commonty_ai_engine::{Ggml, Vad, VadParams};
use commonty_ai_runtime::backend::{Backend, LoadSpec};
use commonty_ai_runtime::store::Store;
use commonty_voice::audio::{AudioBuffer, MAX_SECONDS};
use commonty_voice::dictate::{self, Dictated};
use commonty_voice::meeting::{Meeting, Speech};
use commonty_voice::models::{self, Role};
use commonty_voice::settings::{Account, Device};
use commonty_voice::vocab::Vocabulary;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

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

/// Where audio comes from: the microphone, or a script in the tests.
pub trait Source: Send + Sync {
    fn open(&self, device: Option<&str>, sink: Sink) -> Result<Box<dyn Capture>, String>;
}

/// The system's microphone. The stream is not `Send`, so a thread of its own
/// holds it open until the capture is dropped.
pub struct Microphone;

struct Live {
    stop: Option<Sender<()>>,
    join: Option<JoinHandle<()>>,
    level: Arc<Mutex<f32>>,
}

impl Capture for Live {
    fn level(&self) -> f32 {
        *self.level.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

impl Source for Microphone {
    fn open(&self, device: Option<&str>, sink: Sink) -> Result<Box<dyn Capture>, String> {
        let (tx, rx) = mpsc::channel::<()>();
        let (ready_tx, ready_rx) = mpsc::channel::<Result<(), String>>();
        let level = Arc::new(Mutex::new(0.0f32));
        let name = device.map(String::from);
        let lv = level.clone();
        let join = std::thread::spawn(move || {
            match commonty_voice_mic::Mic::open(name.as_deref(), sink) {
                Ok(mic) => {
                    let _ = ready_tx.send(Ok(()));
                    // closed when the caller drops its sender
                    while let Err(mpsc::RecvTimeoutError::Timeout) = rx.recv_timeout(std::time::Duration::from_millis(100)) {
                        *lv.lock().unwrap_or_else(|e| e.into_inner()) = mic.level();
                    }
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e.to_string()));
                }
            }
        });
        match ready_rx.recv() {
            Ok(Ok(())) => Ok(Box::new(Live { stop: Some(tx), join: Some(join), level })),
            Ok(Err(e)) => Err(e),
            Err(_) => Err("the microphone thread ended".into()),
        }
    }
}

/// The loaded models.
pub struct Engines {
    pub ears: Ggml,
    pub brain: Option<Ggml>,
    pub vad: Option<Mutex<Vad>>,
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
        Ok(Engines { ears, brain, vad })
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
}

impl Recorder {
    pub fn new(source: Arc<dyn Source>) -> Recorder {
        Recorder { source, engines: Mutex::new(None), active: Mutex::new(None) }
    }

    /// Engines already loaded (the tests', or kept from a first run).
    pub fn with_engines(source: Arc<dyn Source>, engines: Engines) -> Recorder {
        Recorder { source, engines: Mutex::new(Some(Arc::new(engines))), active: Mutex::new(None) }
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
        for s in pcm.iter_mut() {
            *s = 0.0;
        }
        result
    }

    /// A decoded file's transcript (a recording in Files, or a film's sound):
    /// the VAD finds the speech, each window is recognised. Never touches the
    /// microphone, and needs only the speech model.
    pub fn transcribe(&self, dir: &Path, pcm: &[f32], device: &Device, vocab: &Vocabulary) -> Result<commonty_voice::recording::Transcribed, String> {
        let engines = self.engines(dir, Kind::Meeting)?;
        let speech = speech_of(&engines, pcm)?;
        commonty_voice::recording::transcribe(&engines.ears, pcm, &speech, device, vocab).map_err(|e| e.to_string())
    }

    /// Throws the recording away.
    pub fn cancel(&self) {
        if let Some(a) = self.active.lock().unwrap_or_else(|e| e.into_inner()).take() {
            drop(a.capture);
            a.buf.lock().unwrap_or_else(|e| e.into_inner()).clear();
        }
    }

    fn engines(&self, dir: &Path, kind: Kind) -> Result<Arc<Engines>, String> {
        let mut e = self.engines.lock().unwrap_or_else(|e| e.into_inner());
        if e.is_none() {
            *e = Some(Arc::new(Engines::from_store(dir, kind == Kind::Dictation)?));
        }
        Ok(e.as_ref().expect("just set").clone())
    }

    fn finish(&self, kind: Kind, pcm: &[f32], dir: &Path, ctx: &Context) -> Result<Finished, String> {
        let engines = self.engines(dir, kind)?;
        match kind {
            Kind::Dictation => dictate::dictate(
                &engines.ears,
                engines.brain.as_ref().map(|b| b as &dyn Backend),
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
                dictate::meeting(&engines.ears, pcm, &speech, ctx.notes, ctx.title, ctx.id, ctx.now, ctx.device, ctx.vocab)
                    .map(Finished::Meeting)
                    .map_err(|e| e.to_string())
            }
        }
    }
}

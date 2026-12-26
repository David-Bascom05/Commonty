//! The ggml engine as a `core/ai/runtime` backend: a loaded whisper model
//! answers `Transcribe` jobs, a loaded GGUF chat model answers `Generate`
//! jobs. One job at a time; the runtime's scheduler decides who goes next.
use crate::{Asr, Llama, Whisper};
use commonty_ai_runtime::backend::{
    Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec, Message, Role, Usage,
};
use std::path::Path;
use std::sync::Mutex;

enum Loaded {
    Whisper(Whisper),
    Llama(Llama),
    Asr(Asr),
}

struct State {
    model: Loaded,
    sha256: String,
    context: u32,
}

#[derive(Default)]
pub struct Ggml {
    state: Mutex<Option<State>>,
}

impl Ggml {
    pub fn new() -> Ggml {
        Ggml::default()
    }
}

/// A whisper model file starts with the bytes "lmgg" (ggml's magic), a GGUF
/// file with "GGUF"; anything else is refused.
fn kind(path: &Path) -> Result<bool, Error> {
    use std::io::Read;
    let mut magic = [0u8; 4];
    std::fs::File::open(path).and_then(|mut f| f.read_exact(&mut magic)).map_err(|e| Error::Engine(e.to_string()))?;
    match &magic {
        b"GGUF" => Ok(true),
        b"lmgg" => Ok(false),
        _ => Err(Error::Engine("not a ggml model file".into())),
    }
}

fn prompt(messages: &[Message]) -> (String, String) {
    let system = messages.iter().filter(|m| m.role == Role::System).map(|m| m.joined()).collect::<Vec<_>>().join("\n");
    let user = messages.iter().filter(|m| m.role != Role::System).map(|m| m.joined()).collect::<Vec<_>>().join("\n");
    (system, user)
}

impl Backend for Ggml {
    fn describe(&self) -> Described {
        let s = self.state.lock().unwrap();
        Described {
            engine: "ggml".into(),
            version: "whisper.cpp 1.9.6, llama.cpp b9999".into(),
            model: s.as_ref().map(|s| s.sha256.clone()),
            slots: 1,
            context: s.as_ref().map_or(0, |s| s.context),
        }
    }

    fn load(&self, spec: &LoadSpec, path: &Path, projector: Option<&Path>) -> Result<(), Error> {
        let threads = spec.threads as usize;
        let threads = if threads == 0 { std::thread::available_parallelism().map_or(4, |n| n.get()) } else { threads };
        if let Some(projector) = projector {
            // a speech model that takes sound through its projector (Qwen3-ASR): the processor if the device fails
            if !kind(path)? {
                return Err(Error::Unsupported("a second file for a model that is not a GGUF"));
            }
            let want_gpu = spec.gpu_layers.is_none_or(|l| l > 0);
            let asr = match Asr::open(path, projector, want_gpu, threads) {
                Ok(a) => a,
                Err(first) if want_gpu => Asr::open(path, projector, false, threads).map_err(|e| Error::Engine(format!("{first}; and without the graphics card: {e}")))?,
                Err(e) => return Err(Error::Engine(e)),
            };
            *self.state.lock().unwrap() = Some(State { model: Loaded::Asr(asr), sha256: spec.sha256.clone(), context: spec.context });
            return Ok(());
        }
        let chat = kind(path)?;
        let gpu = spec.gpu_layers.unwrap_or(0) > 0;
        let model = if chat {
            let layers = spec.gpu_layers.unwrap_or(999) as usize;
            Loaded::Llama(Llama::open(path, spec.context as usize, layers, threads).map_err(|e| Error::Engine(e.to_string()))?)
        } else {
            Loaded::Whisper(Whisper::open(path, gpu || spec.gpu_layers.is_none()).map_err(|e| Error::Engine(e.to_string()))?)
        };
        *self.state.lock().unwrap() = Some(State { model, sha256: spec.sha256.clone(), context: spec.context });
        Ok(())
    }

    fn unload(&self) {
        *self.state.lock().unwrap() = None;
    }

    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        let mut guard = self.state.lock().unwrap();
        let state = guard.as_mut().ok_or(Error::NotLoaded)?;
        match (job, &mut state.model) {
            (Job::Transcribe { pcm, languages, .. }, Loaded::Whisper(w)) => {
                // one pinned language is passed on; several or none are detected
                let language = if languages.len() == 1 { Some(languages[0].as_str()) } else { None };
                let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
                let r = w.transcribe(pcm, language, threads).map_err(|e| match e {
                    crate::Error::Audio => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                let mut finish = Finish::Stop;
                let mut words = 0;
                for s in r.segments {
                    words += s.text.split_whitespace().count() as u32;
                    let e = Event::Segment {
                        start: s.start_ms as f32 / 1000.0,
                        end: s.end_ms as f32 / 1000.0,
                        text: s.text.trim().to_string(),
                        lang: Some(r.language.clone()),
                    };
                    if out(e) == Flow::Stop {
                        finish = Finish::Stopped;
                        break;
                    }
                }
                Ok(Done { usage: Usage { prompt: 0, output: words }, finish })
            }
            (Job::Transcribe { pcm, tell: true, .. }, Loaded::Asr(a)) => {
                let told = a.tell(pcm).map_err(|e| match e {
                    crate::Error::Audio => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                if let Some(l) = told {
                    let _ = out(Event::Segment { start: 0.0, end: pcm.len() as f32 / 16_000.0, text: String::new(), lang: crate::asr_lang::code_of(&l).map(String::from) });
                }
                Ok(Done { usage: Usage { prompt: 0, output: 0 }, finish: Finish::Stop })
            }
            (Job::Transcribe { pcm, languages, context, so_far, .. }, Loaded::Asr(a)) => {
                // one pinned language that the model has is told to it; several or none, it says which
                let language = if languages.len() == 1 { crate::asr_lang::name_of(&languages[0]) } else { None };
                let words = context.join(", ");
                let mut finish = Finish::Stop;
                let mut count = 0;
                let windows = crate::asr_lang::windows(pcm);
                if !*so_far && windows.len() != 1 {
                    // what an earlier part left for a sound that never came
                    a.forget();
                }
                for &(start, end) in &windows {
                    // only a sound that is one window grows into the next one asked about
                    let said = a.recognise(&pcm[start..end], &words, language, *so_far && windows.len() == 1).map_err(|e| match e {
                        crate::Error::Audio => Error::TooLong,
                        e => Error::Engine(e.to_string()),
                    })?;
                    if said.text.is_empty() {
                        continue;
                    }
                    count += said.text.split_whitespace().count() as u32;
                    let e = Event::Segment {
                        start: start as f32 / 16_000.0,
                        end: end as f32 / 16_000.0,
                        text: said.text,
                        lang: crate::asr_lang::code_of(&said.language).map(String::from).or_else(|| languages.first().cloned()),
                    };
                    if out(e) == Flow::Stop {
                        finish = Finish::Stopped;
                        break;
                    }
                }
                Ok(Done { usage: Usage { prompt: 0, output: count }, finish })
            }
            (Job::Generate { messages, tools, limits, .. }, Loaded::Llama(l)) => {
                if !tools.is_empty() {
                    return Err(Error::Unsupported("tool calls"));
                }
                if messages.iter().any(|m| m.has_images()) {
                    return Err(Error::Unsupported("pictures"));
                }
                let (system, user) = prompt(messages);
                let max_new = (limits.max_output as usize).min((state.context as usize).saturating_sub(1)).max(1);
                let text = l.chat(&system, &user, max_new).map_err(|e| match e {
                    crate::Error::Engine => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                let output = text.split_whitespace().count() as u32;
                let prompt_words = (system.split_whitespace().count() + user.split_whitespace().count()) as u32;
                let finish = if out(Event::Text { text }) == Flow::Stop { Finish::Stopped } else { Finish::Stop };
                Ok(Done { usage: Usage { prompt: prompt_words, output }, finish })
            }
            (Job::Transcribe { .. }, _) => Err(Error::Unsupported("speech to text on this model")),
            (Job::Generate { .. }, _) => Err(Error::Unsupported("chat on this model")),
            (Job::Embed { .. }, _) => Err(Error::Unsupported("embeddings")),
            (Job::Speak { .. }, _) => Err(Error::Unsupported("speaking")),
        }
    }

    fn clear(&self, _slot: u32) -> Result<(), Error> {
        // nothing is kept between jobs (the chat starts from an empty cache each time)
        Ok(())
    }
}

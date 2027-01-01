//! The ggml engine as a `core/ai/runtime` backend: a loaded whisper model
//! answers `Transcribe` jobs, a loaded GGUF chat model answers `Generate`
//! jobs. One job at a time; the runtime's scheduler decides who goes next.
use crate::{Asr, Ended, Held, Llama, Sampling, Told, Whisper};
use commonty_ai_runtime::backend::{
    Backend, Described, Done, Error, Event, Finish, Flow, Job, LoadSpec, Message, Role, Usage,
};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI32, Ordering::Relaxed};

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
    /// not 0: the recognition that runs is to be given up
    hurry: AtomicI32,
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

/// The conversation as the model's template takes it: every system text first, as one, then the turns, two of
/// the same side running together (a question asked again after a stopped answer).
fn turns(messages: &[Message]) -> Vec<(&'static str, String)> {
    let system = messages.iter().filter(|m| m.role == Role::System).map(|m| m.joined()).collect::<Vec<_>>().join("\n");
    let mut out: Vec<(&'static str, String)> = Vec::new();
    if !system.is_empty() {
        out.push(("system", system));
    }
    for m in messages.iter().filter(|m| m.role != Role::System) {
        let role = if m.role == Role::Assistant { "assistant" } else { "user" };
        match out.last_mut() {
            Some((r, t)) if *r == role => {
                t.push('\n');
                t.push_str(&m.joined());
            }
            _ => out.push((role, m.joined())),
        }
    }
    out
}

/// The oldest question and its answer left out; false when only the newest question is left.
fn shorter(turns: &mut Vec<(&'static str, String)>) -> bool {
    let first = turns.iter().position(|t| t.0 != "system").unwrap_or(0);
    let Some(next) = (first + 1..turns.len()).find(|&i| turns[i].0 == "user") else { return false };
    turns.drain(first..next);
    true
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
        // the one held goes first: two at once may not fit
        *self.state.lock().unwrap() = None;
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
            let gpu = gpu || spec.gpu_layers.is_none();
            // the processor if the graphics card fails
            let w = Whisper::open(path, gpu).or_else(|e| if gpu { Whisper::open(path, false) } else { Err(e) });
            Loaded::Whisper(w.map_err(|e| Error::Engine(e.to_string()))?)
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
        self.hurry.store(0, Relaxed);
        match (job, &mut state.model) {
            (Job::Transcribe { pcm, languages, .. }, Loaded::Whisper(w)) => {
                // one pinned language is passed on; several or none are detected
                let language = if languages.len() == 1 { Some(languages[0].as_str()) } else { None };
                let r = w.transcribe_while(pcm, language, commonty_ai_runtime::cores() as usize, &self.hurry).map_err(|e| match e {
                    crate::Error::Audio => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                let Some(r) = r else { return Ok(Done { usage: Usage::default(), finish: Finish::Stopped }) };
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
            (Job::Transcribe { pcm, languages, context }, Loaded::Asr(a)) => {
                // one pinned language that the model has is told to it; several or none, it says which
                let language = if languages.len() == 1 { crate::asr_lang::name_of(&languages[0]) } else { None };
                let words = context.join(", ");
                let mut finish = Finish::Stop;
                let mut count = 0;
                for (start, end) in crate::asr_lang::windows(pcm) {
                    let said = a.recognise(&pcm[start..end], &words, language, &self.hurry).map_err(|e| match e {
                        crate::Error::Audio => Error::TooLong,
                        e => Error::Engine(e.to_string()),
                    })?;
                    let Some(said) = said else {
                        finish = Finish::Stopped;
                        break;
                    };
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
            (Job::Generate { messages, limits, .. } | Job::Read { messages, limits }, Loaded::Llama(l)) => {
                let (only_read, remember, held) = match job {
                    Job::Generate { tools, .. } if !tools.is_empty() => return Err(Error::Unsupported("tool calls")),
                    Job::Generate { slot, shape, start, .. } => (false, slot.is_some(), Held { grammar: shape.as_ref().map(|s| s.grammar.as_str()), choice: shape.as_ref().map_or("", |s| &s.choice), start: *start }),
                    _ => (true, true, Held::default()),
                };
                if messages.iter().any(|m| m.has_images()) {
                    return Err(Error::Unsupported("pictures"));
                }
                let mut turns = turns(messages);
                let how = Sampling { temperature: limits.temperature.unwrap_or(0.0), top_p: limits.top_p.unwrap_or(1.0), seed: limits.seed.map_or_else(seed, |s| s as u32) };
                let out = std::cell::RefCell::new(out);
                let mut said = |t: Told<'_>| {
                    let e = match t {
                        Told::Read(read, all) => Event::Reading { read, all },
                        Told::Text(t) => Event::Text { text: t.to_string() },
                    };
                    (out.borrow_mut())(e) == Flow::Go
                };
                let mut chose = |options| { (out.borrow_mut())(Event::Choice { options }); };
                let answered = loop {
                    let said_to: Vec<(&str, &str)> = turns.iter().map(|(r, t)| (*r, t.as_str())).collect();
                    let most = limits.max_output as usize;
                    let answered = if only_read { l.read(&said_to, most, &mut said) } else { l.answer_held(&said_to, most, how, held, &mut chose, &mut said) };
                    match answered {
                        // a long chat goes on without its oldest messages
                        Err(crate::Error::Audio) if shorter(&mut turns) => {}
                        r => break r,
                    }
                };
                // only a chat that asked for a slot is remembered between its messages; anything else leaves nothing
                if !remember {
                    l.forget();
                }
                let a = answered.map_err(|e| match e {
                    crate::Error::Audio => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                let finish = match a.ended {
                    Ended::Whole => Finish::Stop,
                    Ended::Limit => Finish::Length,
                    Ended::Stopped => Finish::Stopped,
                };
                Ok(Done { usage: Usage { prompt: a.prompt, output: a.output }, finish })
            }
            (Job::Write { before, words, after, max_output }, Loaded::Llama(l)) => {
                let mut usage = Usage::default();
                let mut told = |t: Told<'_>| match t {
                    Told::Read(_, all) => {
                        usage.prompt = all;
                        true
                    }
                    Told::Text(t) => t.is_empty() || out(Event::Text { text: t.to_string() }) == Flow::Go,
                };
                let ended = l.write(before, words, after, *max_output as usize, &mut told).map_err(|e| match e {
                    crate::Error::Audio => Error::TooLong,
                    e => Error::Engine(e.to_string()),
                })?;
                let finish = match ended {
                    Ended::Whole => Finish::Stop,
                    Ended::Limit => Finish::Length,
                    Ended::Stopped => Finish::Stopped,
                };
                Ok(Done { usage, finish })
            }
            (Job::Transcribe { .. }, _) => Err(Error::Unsupported("speech to text on this model")),
            (Job::Generate { .. } | Job::Read { .. } | Job::Write { .. }, _) => Err(Error::Unsupported("chat on this model")),
            (Job::Embed { .. }, _) => Err(Error::Unsupported("embeddings")),
            (Job::Speak { .. }, _) => Err(Error::Unsupported("speaking")),
        }
    }

    fn hurry(&self) {
        self.hurry.store(1, Relaxed);
    }

    fn clear(&self, _slot: u32) -> Result<(), Error> {
        // what is kept between jobs: the recording that is being spoken, or the chat
        match self.state.lock().unwrap().as_mut().map(|s| &mut s.model) {
            Some(Loaded::Asr(a)) => a.forget(),
            Some(Loaded::Llama(l)) => l.forget(),
            _ => {}
        }
        Ok(())
    }
}

impl Ggml {
    /// What the model read of the newest `start`, given once
    pub fn take_start(&self) -> Option<Vec<u8>> {
        match self.state.lock().unwrap().as_mut() {
            Some(State { model: Loaded::Llama(l), .. }) => l.take_start(),
            _ => None,
        }
    }

    /// What `take_start` gave when this same model was loaded before
    pub fn give_start(&self, bytes: &[u8]) {
        if let Some(State { model: Loaded::Llama(l), .. }) = self.state.lock().unwrap().as_mut() {
            l.give_start(bytes);
        }
    }
}

/// A seed no one asked for: another each time
fn seed() -> u32 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos())
}

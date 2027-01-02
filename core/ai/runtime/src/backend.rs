//! What a model process looks like to everything above it (docs/design/ai.md,
//! Backends; dictation.md, Shared runtime). Commonty AI runs the llama.cpp
//! server behind it; Dictation runs llama.cpp and whisper.cpp linked into
//! the app; vLLM comes after version one behind the same trait. Jobs and
//! their events are the one internal shape the router, the box's front,
//! the chat, the endpoint and dictation speak.
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Part {
    Text { text: String },
    /// a picture's bytes, base64, and its type (image/png, image/jpeg, image/webp)
    Image { mime: String, data: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    /// the arguments as JSON text, as the model wrote them
    pub arguments: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Message {
    pub role: Role,
    pub parts: Vec<Part>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    /// a tool's answer names the call it answers
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
}

impl Message {
    pub fn text(role: Role, text: impl Into<String>) -> Message {
        Message { role, parts: vec![Part::Text { text: text.into() }], tool_calls: vec![], tool_call_id: None }
    }

    /// The text parts, joined
    pub fn joined(&self) -> String {
        self.parts
            .iter()
            .filter_map(|p| match p {
                Part::Text { text } => Some(text.as_str()),
                Part::Image { .. } => None,
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn has_images(&self) -> bool {
        self.parts.iter().any(|p| matches!(p, Part::Image { .. }))
    }
}

/// A tool the model may call: its name, what it does, its arguments' JSON schema
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub description: String,
    pub parameters: serde_json::Value,
}

/// How much a model that thinks before it answers may think
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    Quick,
    Thorough,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Limits {
    pub max_output: u32,
    pub temperature: Option<f32>,
    pub top_p: Option<f32>,
    pub seed: Option<u64>,
    /// None: as the model does by itself
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<Level>,
    /// it may search the web, where the one asked can by itself
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub search: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Limits { max_output: 4096, temperature: None, top_p: None, seed: None, level: None, search: false }
    }
}

/// What an answer is held to (Monty's decisions, docs/design/monty.md)
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Shape {
    /// GBNF, its rule `root`: the answer can be nothing else
    pub grammar: String,
    /// an answer that begins with this makes a choice right after it, up to
    /// the next space or bracket: told with what else it could have been
    /// (`Event::Choice`)
    #[serde(default)]
    pub choice: String,
}

/// How to load a checked model file: what fitting it to the hardware
/// decided (AI's `fit` makes one; Dictation's is fixed per model).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadSpec {
    /// the model file's hash, as the list names it
    pub sha256: String,
    /// context per slot, in tokens
    pub context: u32,
    pub slots: u32,
    /// layers on the GPU; None: as many as fit
    pub gpu_layers: Option<u32>,
    /// layers whose experts stay in RAM (llama.cpp's `--n-cpu-moe`)
    #[serde(default)]
    pub cpu_moe: u32,
    /// CPU threads; 0: the engine's choice
    #[serde(default)]
    pub threads: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "job", rename_all = "camelCase")]
pub enum Job {
    Generate {
        messages: Vec<Message>,
        #[serde(default)]
        tools: Vec<Tool>,
        limits: Limits,
        /// the slot a session is pinned to (boxes), cleared before another
        /// session uses it
        #[serde(default)]
        slot: Option<u32>,
        #[serde(default)]
        shape: Option<Shape>,
        /// the first message is the same in many asks: what the model read of
        /// it is kept for the next one, and must hold nothing of a person
        #[serde(default)]
        start: bool,
    },
    /// a conversation whose last message is still being typed, read and not
    /// answered: the `Generate` of it with a slot and the same limits goes on
    /// from there. Only this device's own engine does it
    Read { messages: Vec<Message>, limits: Limits },
    /// for a model that is no chat, a translator: what it writes after these three, always the likeliest. `before` and
    /// `after` are the program's own, the model's marks in them; `words` are a person's, and a mark in them is only words
    Write { before: String, words: String, after: String, max_output: u32 },
    Embed { texts: Vec<String> },
    /// text to speech on the device (answer 10)
    Speak { text: String, voice: String },
    /// speech to text (dictation.md): 16 kHz mono samples in -1..1
    Transcribe {
        pcm: Vec<f32>,
        /// languages to expect; empty: detect
        #[serde(default)]
        languages: Vec<String>,
        /// words to expect (the member's vocabulary), most recent first
        #[serde(default)]
        context: Vec<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "camelCase")]
pub enum Event {
    Text { text: String },
    /// it thinks: what it thinks is not kept
    Thinking,
    /// it searches the web
    Searching,
    /// a page the answer cites
    Source { url: String, title: String },
    /// the conversation is still being read: tokens, of those not read before
    Reading { read: u32, all: u32 },
    /// a tool call, whole (backends gather the streamed pieces)
    ToolCall { call: ToolCall },
    /// what could have stood at `Shape::choice`, with its probability, the
    /// likeliest first
    Choice { options: Vec<(String, f64)> },
    Embedding { index: usize, vector: Vec<f32> },
    /// 16-bit mono PCM at `rate` Hz
    Audio { rate: u32, samples: Vec<i16> },
    /// recognised speech, times in seconds from the start of the audio given
    Segment {
        start: f32,
        end: f32,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lang: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Usage {
    pub prompt: u32,
    pub output: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Finish {
    Stop,
    Length,
    ToolCalls,
    /// the caller said stop
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Done {
    pub usage: Usage,
    pub finish: Finish,
}

/// What the caller tells the backend after each event
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Go,
    Stop,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Described {
    pub engine: String,
    pub version: String,
    /// the loaded model's file hash, if any
    pub model: Option<String>,
    pub slots: u32,
    pub context: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotLoaded,
    /// the job is not one this backend runs (an embedding on a chat model)
    Unsupported(&'static str),
    /// the job is larger than the loaded context
    TooLong,
    Engine(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotLoaded => write!(f, "no model is loaded"),
            Error::Unsupported(what) => write!(f, "this model does not do {what}"),
            Error::TooLong => write!(f, "longer than the model's context here"),
            Error::Engine(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// A model process. One job at a time per slot; `run` streams events to
/// `out` and stops when it answers `Flow::Stop`
pub trait Backend: Send + Sync {
    fn describe(&self) -> Described;
    /// `path` is the checked file (`Store::checked`), `projector` a vision
    /// or audio-input model's second file
    fn load(&self, spec: &LoadSpec, path: &Path, projector: Option<&Path>) -> Result<(), Error>;
    fn unload(&self);
    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error>;
    /// The job that runs now is no longer wanted: a backend that can gives it up (`Finish::Stopped`), so that the next one
    /// need not wait for it. Asked from another thread; one that cannot just finishes
    fn hurry(&self) {}
    /// Drops a slot's cache before another session uses it
    fn clear(&self, slot: u32) -> Result<(), Error>;
}

/// A backend for tests: answers from a script, records what it was asked
#[derive(Default)]
pub struct Scripted {
    pub answers: std::sync::Mutex<Vec<Vec<Event>>>,
    pub asked: std::sync::Mutex<Vec<Job>>,
    pub cleared: std::sync::Mutex<Vec<u32>>,
    pub loaded: std::sync::Mutex<Option<String>>,
}

impl Scripted {
    pub fn answering(answers: Vec<Vec<Event>>) -> Scripted {
        Scripted { answers: std::sync::Mutex::new(answers), ..Default::default() }
    }

    pub fn text(texts: &[&str]) -> Scripted {
        Scripted::answering(texts.iter().map(|t| vec![Event::Text { text: t.to_string() }]).collect())
    }
}

impl Backend for Scripted {
    fn describe(&self) -> Described {
        Described { engine: "scripted".into(), version: "0".into(), model: self.loaded.lock().unwrap().clone(), slots: 4, context: 8192 }
    }

    fn load(&self, spec: &LoadSpec, _: &Path, _: Option<&Path>) -> Result<(), Error> {
        *self.loaded.lock().unwrap() = Some(spec.sha256.clone());
        Ok(())
    }

    fn unload(&self) {
        *self.loaded.lock().unwrap() = None;
    }

    fn run(&self, job: &Job, out: &mut dyn FnMut(Event) -> Flow) -> Result<Done, Error> {
        self.asked.lock().unwrap().push(job.clone());
        let events = {
            let mut a = self.answers.lock().unwrap();
            if a.is_empty() {
                vec![Event::Text { text: "ok".into() }]
            } else {
                a.remove(0)
            }
        };
        let mut output = 0;
        let mut finish = Finish::Stop;
        for e in events {
            if matches!(e, Event::ToolCall { .. }) {
                finish = Finish::ToolCalls;
            }
            if let Event::Text { text } = &e {
                output += text.split_whitespace().count() as u32;
            }
            if out(e) == Flow::Stop {
                finish = Finish::Stopped;
                break;
            }
        }
        let prompt = match job {
            Job::Generate { messages, .. } => messages.iter().map(|m| m.joined().split_whitespace().count() as u32).sum(),
            _ => 0,
        };
        Ok(Done { usage: Usage { prompt, output }, finish })
    }

    fn clear(&self, slot: u32) -> Result<(), Error> {
        self.cleared.lock().unwrap().push(slot);
        Ok(())
    }
}

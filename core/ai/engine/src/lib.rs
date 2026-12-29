//! The ggml engine (docs/design/dictation.md, Engines and Dependencies):
//! whisper.cpp, vendored at one pinned release, behind our own thin C layer
//! (`native/shim.cpp`). This crate is the only place with `unsafe` for it.
//! Nothing here reaches the network or the disk beyond opening the model
//! file it is given, and it never translates.
pub mod backend;
pub use backend::Ggml;
use std::ffi::{CStr, CString, c_char, c_float, c_int, c_longlong, c_uint, c_ulonglong, c_void};
use std::path::Path;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn ce_whisper_open(path: *const c_char, use_gpu: c_int) -> *mut Raw;
    fn ce_whisper_close(w: *mut Raw);
    fn ce_whisper_run(w: *mut Raw, pcm: *const c_float, n: c_int, lang: *const c_char, threads: c_int, narrow: c_int) -> c_int;
    fn ce_whisper_segments(w: *mut Raw) -> c_int;
    fn ce_whisper_t0(w: *mut Raw, i: c_int) -> c_longlong;
    fn ce_whisper_t1(w: *mut Raw, i: c_int) -> c_longlong;
    fn ce_whisper_text(w: *mut Raw, i: c_int) -> *const c_char;
    fn ce_whisper_no_speech(w: *mut Raw, i: c_int) -> c_float;
    fn ce_whisper_lang(w: *mut Raw) -> *const c_char;
    fn ce_vad_open(path: *const c_char, threads: c_int) -> *mut Raw;
    fn ce_vad_close(v: *mut Raw);
    #[allow(clippy::too_many_arguments)]
    fn ce_vad_segments(v: *mut Raw, pcm: *const c_float, n: c_int, threshold: c_float, min_speech_ms: c_int, min_silence_ms: c_int, pad_ms: c_int, out: *mut c_float, cap: c_int) -> c_int;
    fn ce_llama_open(path: *const c_char, n_ctx: c_int, n_gpu_layers: c_int, threads: c_int) -> *mut Raw;
    fn ce_llama_close(l: *mut Raw);
    fn ce_llama_chat(l: *mut Raw, system: *const c_char, user: *const c_char, max_new: c_int, out: *mut c_char, cap: c_int) -> c_int;
    fn ce_llama_forget(l: *mut Raw);
    fn ce_llama_start_take(l: *mut Raw, out: *mut u8, cap: usize) -> usize;
    fn ce_llama_start_give(l: *mut Raw, bytes: *const u8, size: usize);
    #[allow(clippy::too_many_arguments)]
    fn ce_llama_answer(l: *mut Raw, roles: *const *const c_char, texts: *const *const c_char, n: c_int, max_new: c_int, room: c_int, temp: c_float, top_p: c_float, seed: c_uint, shape: *const RawShape, said: Said, to: *mut c_void, done: *mut RawDone) -> c_int;
    fn ce_gpu_memory(name: *mut c_char, cap: c_int) -> c_ulonglong;
}

type Said = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_int, c_int) -> c_int;

type Chose = unsafe extern "C" fn(*mut c_void, *const c_char, c_int, *const *const c_char, *const c_float);

#[repr(C)]
struct RawShape {
    grammar: *const c_char,
    choice: *const c_char,
    start: c_int,
    chose: Chose,
}

#[repr(C)]
#[derive(Default)]
struct RawDone {
    prompt: c_int,
    reused: c_int,
    output: c_int,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// the model file could not be opened or is not a whisper model
    Model,
    /// no samples, or too many for one pass
    Audio,
    /// the engine failed while recognising
    Engine,
    /// the language code is not plain letters
    Language,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::Model => "the model could not be opened",
            Error::Audio => "no audio, or too much for one pass",
            Error::Engine => "the engine failed",
            Error::Language => "not a language code",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub start_ms: u64,
    pub end_ms: u64,
    pub text: String,
    /// the model's own estimate that this segment holds no speech
    pub no_speech: f32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Recognised {
    /// the language the model used or detected (a code such as "en")
    pub language: String,
    pub segments: Vec<Segment>,
}

/// Sixteen kHz samples per second; the only rate the engine takes.
pub const SAMPLE_RATE: usize = 16_000;
/// One pass is at most this many samples (an hour); longer audio is cut by the caller.
pub const MAX_SAMPLES: usize = SAMPLE_RATE * 3600;

pub struct Whisper {
    raw: *mut Raw,
}

// One context is used from one thread at a time (`&mut self`), and may move.
unsafe impl Send for Whisper {}

impl Whisper {
    /// Opens a whisper model file (ggml format). `use_gpu` asks for a GPU
    /// where this build has one; the CPU build ignores it.
    pub fn open(path: &Path, use_gpu: bool) -> Result<Whisper, Error> {
        let c = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        // SAFETY: `c` is a valid NUL-terminated string for the call.
        let raw = unsafe { ce_whisper_open(c.as_ptr(), use_gpu as c_int) };
        if raw.is_null() { Err(Error::Model) } else { Ok(Whisper { raw }) }
    }

    /// Recognises 16 kHz mono samples in [-1, 1]. `language` is a code
    /// ("en", "zh") or `None` to detect it. Never translates.
    pub fn transcribe(&mut self, pcm: &[f32], language: Option<&str>, threads: usize) -> Result<Recognised, Error> {
        if pcm.is_empty() || pcm.len() > MAX_SAMPLES {
            return Err(Error::Audio);
        }
        let lang = match language {
            Some(l) if !l.is_empty() && l.len() <= 8 && l.bytes().all(|b| b.is_ascii_alphabetic() || b == b'-') => {
                Some(CString::new(l).map_err(|_| Error::Language)?)
            }
            Some(_) => return Err(Error::Language),
            None => None,
        };
        let lp = lang.as_ref().map_or(std::ptr::null(), |c| c.as_ptr());
        // the short way first (a window as long as the speech), and the whole window if what it said looks wrong
        let seconds = pcm.len() as f32 / 16_000.0;
        let mut recognised = self.pass(pcm, lp, threads, true)?;
        if seconds < 25.0 && looks_wrong(&recognised, seconds) {
            recognised = self.pass(pcm, lp, threads, false)?;
        }
        Ok(recognised)
    }

    fn pass(&mut self, pcm: &[f32], lp: *const c_char, threads: usize, narrow: bool) -> Result<Recognised, Error> {
        // SAFETY: pcm is valid for its length; raw is live while self is.
        let rc = unsafe { ce_whisper_run(self.raw, pcm.as_ptr(), pcm.len() as c_int, lp, threads.clamp(1, 64) as c_int, narrow as c_int) };
        if rc != 0 {
            return Err(Error::Engine);
        }
        // SAFETY: indexes come from the segment count; strings are copied at once.
        unsafe {
            let n = ce_whisper_segments(self.raw);
            let mut segments = Vec::with_capacity(n.max(0) as usize);
            for i in 0..n {
                let t = ce_whisper_text(self.raw, i);
                let text = if t.is_null() { String::new() } else { CStr::from_ptr(t).to_string_lossy().into_owned() };
                segments.push(Segment {
                    start_ms: ce_whisper_t0(self.raw, i).max(0) as u64,
                    end_ms: ce_whisper_t1(self.raw, i).max(0) as u64,
                    text,
                    no_speech: ce_whisper_no_speech(self.raw, i),
                });
            }
            let l = ce_whisper_lang(self.raw);
            let language = if l.is_null() { String::new() } else { CStr::from_ptr(l).to_string_lossy().into_owned() };
            Ok(Recognised { language, segments })
        }
    }
}

/// Whether this computer's processor can run the engine: it is built for the instruction sets of every x86-64 computer
/// since 2013 (AVX2, FMA, F16C), and without them it would stop with an illegal instruction. Other kinds of processor are built for themselves.
pub fn cpu_supported() -> Result<(), String> {
    #[cfg(target_arch = "x86_64")]
    {
        if !(std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma") && std::arch::is_x86_feature_detected!("f16c")) {
            return Err("This computer's processor is too old for Dictation: it needs AVX2, which processors have had since 2013.".into());
        }
    }
    Ok(())
}

/// Whether what was recognised in a short window cannot be right: more words than anyone says in that time, or a
/// sentence said twice over. (The window a model is given shorter than its own makes it do both now and then.)
pub fn looks_wrong(r: &Recognised, seconds: f32) -> bool {
    let text: String = r.segments.iter().map(|s| s.text.trim()).collect::<Vec<_>>().join(" ");
    // speech is three or four words a second at the quickest; a Han character is a word
    let words = text.split_whitespace().count() + text.chars().filter(|c| matches!(*c as u32, 0x4E00..=0x9FFF)).count();
    if words as f32 > seconds * 6.0 + 8.0 {
        return true;
    }
    // a stretch of the text, a dozen letters or more, that comes twice
    let sentences: Vec<String> = text
        .split(['.', '?', '!', '。', '？', '！', ','])
        .map(|s| s.trim().to_lowercase())
        .filter(|s| s.chars().count() >= 12)
        .collect();
    sentences.iter().enumerate().any(|(i, s)| sentences[i + 1..].contains(s))
}

/// Silero voice activity detection: where the speech is in a recording.
pub struct Vad {
    raw: *mut Raw,
}

// As Whisper: one thread at a time through `&mut self`.
unsafe impl Send for Vad {}

/// A stretch of speech, in seconds from the start of the samples given.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Speech {
    pub start: f32,
    pub end: f32,
}

/// How the VAD decides; the defaults suit dictation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VadParams {
    pub threshold: f32,
    pub min_speech_ms: u32,
    pub min_silence_ms: u32,
    pub pad_ms: u32,
}

impl Default for VadParams {
    fn default() -> Self {
        VadParams { threshold: 0.5, min_speech_ms: 250, min_silence_ms: 400, pad_ms: 100 }
    }
}

/// At most this many stretches come back from one pass.
pub const MAX_SPEECH: usize = 4096;

impl Vad {
    pub fn open(path: &Path, threads: usize) -> Result<Vad, Error> {
        let c = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        // SAFETY: `c` is a valid NUL-terminated string for the call.
        let raw = unsafe { ce_vad_open(c.as_ptr(), threads.clamp(1, 16) as c_int) };
        if raw.is_null() { Err(Error::Model) } else { Ok(Vad { raw }) }
    }

    pub fn speech(&mut self, pcm: &[f32], params: VadParams) -> Result<Vec<Speech>, Error> {
        if pcm.is_empty() || pcm.len() > MAX_SAMPLES || !(0.0..=1.0).contains(&params.threshold) {
            return Err(Error::Audio);
        }
        let mut out = vec![0f32; MAX_SPEECH * 2];
        // SAFETY: pcm is valid for its length; out holds MAX_SPEECH pairs.
        let n = unsafe {
            ce_vad_segments(
                self.raw, pcm.as_ptr(), pcm.len() as c_int, params.threshold,
                params.min_speech_ms.min(60_000) as c_int, params.min_silence_ms.min(60_000) as c_int,
                params.pad_ms.min(10_000) as c_int, out.as_mut_ptr(), MAX_SPEECH as c_int,
            )
        };
        if n < 0 {
            return Err(Error::Engine);
        }
        Ok(out.as_chunks::<2>().0.iter().take(n as usize).map(|p| Speech { start: p[0], end: p[1] }).collect())
    }
}

impl Drop for Vad {
    fn drop(&mut self) {
        // SAFETY: raw came from ce_vad_open and is closed once.
        unsafe { ce_vad_close(self.raw) }
    }
}

/// How an answer is written: `temperature` 0 always takes the likeliest word.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sampling {
    pub temperature: f32,
    pub top_p: f32,
    pub seed: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ended {
    Whole,
    /// cut at the limit asked, or where the context ended
    Limit,
    Stopped,
}

/// Tokens: of the conversation, how many of those were read before and not again, and of the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Answered {
    pub ended: Ended,
    pub prompt: u32,
    pub reused: u32,
    pub output: u32,
}

/// The largest GPU this build can use, its name and its memory in bytes; None: models run on the processor.
pub fn gpu() -> Option<(String, u64)> {
    let mut name = [0 as c_char; 128];
    // SAFETY: name holds 128 bytes; the layer writes at most that, with a NUL.
    let memory = unsafe { ce_gpu_memory(name.as_mut_ptr(), name.len() as c_int) };
    // SAFETY: NUL-terminated by the layer, and all zero before.
    (memory > 0).then(|| (unsafe { CStr::from_ptr(name.as_ptr()) }.to_string_lossy().into_owned(), memory))
}

/// What `answer` is told
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Told<'a> {
    /// the conversation is still being read: so many of its new tokens, of so many
    Read(u32, u32),
    Text(&'a str),
}

/// What the C layer tells `answer`: whole characters go on, a character cut between two pieces waits for the rest.
struct Teller<'a> {
    out: &'a mut dyn FnMut(Told<'_>) -> bool,
    part: Vec<u8>,
    chose: &'a mut dyn FnMut(Vec<(String, f64)>),
    choosing: Choosing,
}

/// A choice being written: a value of several tokens, each of which could have gone another way
struct Choosing {
    written: String,
    /// the probability of what is written so far
    p: f64,
    others: Vec<(String, f64)>,
}

impl Default for Choosing {
    fn default() -> Self {
        Choosing { written: String::new(), p: 1.0, others: Vec::new() }
    }
}

impl Choosing {
    /// One more token of it; once its end is written, what it could have been
    fn more(&mut self, wrote: &str, could: Vec<(String, f64)>) -> Option<Vec<(String, f64)>> {
        let value = |t: &str| t.split([' ', ']']).next().unwrap_or_default().to_string();
        let mut p = 0.0;
        for (t, q) in could {
            if t == wrote {
                p = q;
            } else {
                self.others.push((self.written.clone() + &value(&t), self.p * q));
            }
        }
        self.p *= p;
        self.written += &value(wrote);
        if !wrote.contains([' ', ']']) {
            return None;
        }
        let it = std::mem::take(self);
        let mut all = vec![(it.written, it.p)];
        for (t, q) in it.others {
            match all.iter_mut().find(|a| a.0 == t) {
                Some(a) => a.1 += q,
                None => all.push((t, q)),
            }
        }
        all.sort_by(|a, b| b.1.total_cmp(&a.1));
        Some(all)
    }
}

impl Teller<'_> {
    fn take(&mut self, bytes: &[u8]) -> bool {
        self.part.extend_from_slice(bytes);
        let whole = match std::str::from_utf8(&self.part) {
            Ok(_) => self.part.len(),
            // not the start of a character still coming: shown as a replacement mark, never held for ever
            Err(e) if e.error_len().is_some() => self.part.len(),
            Err(e) => e.valid_up_to(),
        };
        let text = String::from_utf8_lossy(&self.part[..whole]).into_owned();
        self.part.drain(..whole);
        (self.out)(Told::Text(&text))
    }
}

unsafe extern "C" fn said(to: *mut c_void, bytes: *const c_char, n: c_int, read: c_int, all: c_int) -> c_int {
    // SAFETY: `to` is the Teller `answer` holds for the whole call, on this thread; bytes are valid for n.
    let (t, b) = unsafe { (&mut *(to as *mut Teller), std::slice::from_raw_parts(bytes as *const u8, n.max(0) as usize)) };
    // a panic must not cross the C layer: it ends the answer
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| if all > 0 { (t.out)(Told::Read(read as u32, all as u32)) } else { t.take(b) })).map_or(1, |go| c_int::from(!go))
}

unsafe extern "C" fn told(to: *mut c_void, wrote: *const c_char, n: c_int, texts: *const *const c_char, p: *const c_float) {
    // SAFETY: as `said`; `texts` and `p` hold `n` each, every text NUL-terminated, for the call.
    let (t, wrote, could) = unsafe {
        let text = |c: *const c_char| CStr::from_ptr(c).to_string_lossy().into_owned();
        let could = (0..n.max(0) as usize).map(|i| (text(*texts.add(i)), f64::from(*p.add(i)))).collect();
        (&mut *(to as *mut Teller), text(wrote), could)
    };
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        if let Some(all) = t.choosing.more(&wrote, could) {
            (t.chose)(all);
        }
    }));
}

/// What an answer is held to
#[derive(Debug, Clone, Copy, Default)]
pub struct Held<'a> {
    /// GBNF, its rule `root`: the answer can be nothing else
    pub grammar: Option<&'a str>,
    /// an answer that begins with this makes a choice right after it, up to a space or a closing bracket
    pub choice: &'a str,
    /// the first message is the same in many conversations: what the model read of it is kept, past `forget` too
    pub start: bool,
}

/// A chat model (GGUF).
pub struct Llama {
    raw: *mut Raw,
    n_ctx: usize,
}

// As Whisper: one thread at a time through `&mut self`.
unsafe impl Send for Llama {}

impl Llama {
    /// Opens a GGUF model with a context of `n_ctx` tokens. `gpu_layers` is
    /// how many layers to offload where this build has a GPU backend (0: none).
    pub fn open(path: &Path, n_ctx: usize, gpu_layers: usize, threads: usize) -> Result<Llama, Error> {
        let c = CString::new(path.to_str().ok_or(Error::Model)?).map_err(|_| Error::Model)?;
        let n_ctx = n_ctx.clamp(256, 131_072);
        // SAFETY: `c` is a valid NUL-terminated string for the call.
        let raw = unsafe { ce_llama_open(c.as_ptr(), n_ctx as c_int, gpu_layers.min(1000) as c_int, threads.clamp(1, 64) as c_int) };
        if raw.is_null() { Err(Error::Model) } else { Ok(Llama { raw, n_ctx }) }
    }

    /// One chat turn with the model's own template: an optional system text and the
    /// user's, then at most `max_new` tokens of answer. Nothing is kept between calls.
    pub fn chat(&mut self, system: &str, user: &str, max_new: usize) -> Result<String, Error> {
        if user.is_empty() || max_new == 0 || max_new >= self.n_ctx {
            return Err(Error::Audio);
        }
        let sys = CString::new(system).map_err(|_| Error::Language)?;
        let usr = CString::new(user).map_err(|_| Error::Language)?;
        // a token is at most a few bytes; the buffer is the most the answer can be
        let cap = max_new * 16 + 1;
        let mut out = vec![0u8; cap];
        // SAFETY: out holds `cap` bytes; the layer writes at most cap-1 and a NUL.
        let n = unsafe { ce_llama_chat(self.raw, sys.as_ptr(), usr.as_ptr(), max_new as c_int, out.as_mut_ptr() as *mut c_char, cap as c_int) };
        if n < 0 {
            return Err(Error::Engine);
        }
        out.truncate(n as usize);
        Ok(String::from_utf8_lossy(&out).into_owned())
    }

    /// Answers a conversation (role and words, oldest first), telling `out` each piece as it is written; `out`
    /// answers whether to go on, and is told how far it is while the conversation is still being read.
    /// A last message of the "assistant" is an answer cut short: only what comes after it is told.
    /// What was read stays in the model's memory until `forget`, `chat` or a conversation that does not go on
    /// from it, so the next message of the same one is not read from the start. `Error::Audio` is a conversation
    /// too long for the context.
    pub fn answer(&mut self, messages: &[(&str, &str)], max_new: usize, how: Sampling, out: &mut dyn FnMut(Told<'_>) -> bool) -> Result<Answered, Error> {
        self.answer_held(messages, max_new, how, Held::default(), &mut |_| {}, out)
    }

    /// As `answer`, held to `held`; `chose` is told the choice when it is made: what could have stood
    /// there with its probability, the likeliest first.
    pub fn answer_held(&mut self, messages: &[(&str, &str)], max_new: usize, how: Sampling, held: Held, chose: &mut dyn FnMut(Vec<(String, f64)>), out: &mut dyn FnMut(Told<'_>) -> bool) -> Result<Answered, Error> {
        if max_new == 0 {
            return Err(Error::Audio);
        }
        self.converse(messages, max_new, false, how, held, chose, out)
    }

    /// Reads a conversation whose last message is still being typed, and answers nothing: the `answer` to it, with
    /// room for `max_new`, goes on from there. Stopped, what was read by then counts. Changed at its start, only
    /// the draft is read again and not what was said before it
    pub fn read(&mut self, messages: &[(&str, &str)], max_new: usize, out: &mut dyn FnMut(Told<'_>) -> bool) -> Result<Answered, Error> {
        self.converse(messages, max_new, true, Sampling { temperature: 0.0, top_p: 1.0, seed: 0 }, Held::default(), &mut |_| {}, out)
    }

    #[allow(clippy::too_many_arguments)]
    fn converse(&mut self, messages: &[(&str, &str)], max_new: usize, only_read: bool, how: Sampling, held: Held, chose: &mut dyn FnMut(Vec<(String, f64)>), out: &mut dyn FnMut(Told<'_>) -> bool) -> Result<Answered, Error> {
        if messages.is_empty() {
            return Err(Error::Audio);
        }
        let own = |s: &str| CString::new(s).map_err(|_| Error::Language);
        let roles = messages.iter().map(|m| own(m.0)).collect::<Result<Vec<_>, _>>()?;
        // a NUL cannot be typed, and would end the C layer's text there
        let texts = messages.iter().map(|m| own(&m.1.replace('\0', ""))).collect::<Result<Vec<_>, _>>()?;
        let (r, t): (Vec<_>, Vec<_>) = (roles.iter().map(|c| c.as_ptr()).collect(), texts.iter().map(|c| c.as_ptr()).collect());
        let (grammar, choice) = (held.grammar.map(own).transpose()?, own(held.choice)?);
        let shape = RawShape { grammar: grammar.as_ref().map_or(std::ptr::null(), |g| g.as_ptr()), choice: choice.as_ptr(), start: held.start as c_int, chose: told };
        let mut teller = Teller { out, part: Vec::new(), chose, choosing: Choosing::default() };
        let mut done = RawDone::default();
        let max_new = max_new.min(self.n_ctx);
        // room for a real answer, or the caller is told to leave the oldest messages out
        let room = max_new.min(self.n_ctx / 4);
        // SAFETY: every pointer lives until the call returns; `said` is called on this thread, only during it.
        let rc = unsafe {
            ce_llama_answer(self.raw, r.as_ptr(), t.as_ptr(), messages.len() as c_int, if only_read { 0 } else { max_new as c_int }, room as c_int, how.temperature, how.top_p, how.seed, &shape, said, (&raw mut teller).cast(), &mut done)
        };
        let ended = match rc {
            0 => Ended::Whole,
            1 => Ended::Limit,
            2 => Ended::Stopped,
            -2 => return Err(Error::Audio),
            _ => return Err(Error::Engine),
        };
        Ok(Answered { ended, prompt: done.prompt as u32, reused: done.reused as u32, output: done.output as u32 })
    }

    /// Nothing of any conversation is left in the model's memory.
    pub fn forget(&mut self) {
        // SAFETY: raw is live while self is.
        unsafe { ce_llama_forget(self.raw) }
    }

    /// What was read of the newest start (`Held::start`), once, for `give_start` of the same model opened later.
    pub fn take_start(&mut self) -> Option<Vec<u8>> {
        // SAFETY: raw is live while self is; the second call writes into the room the first asked for.
        unsafe {
            let mut all = vec![0; ce_llama_start_take(self.raw, std::ptr::null_mut(), 0)];
            (!all.is_empty() && ce_llama_start_take(self.raw, all.as_mut_ptr(), all.len()) == all.len()).then_some(all)
        }
    }

    pub fn give_start(&mut self, bytes: &[u8]) {
        // SAFETY: raw is live while self is; the bytes are copied.
        unsafe { ce_llama_start_give(self.raw, bytes.as_ptr(), bytes.len()) }
    }
}

impl Drop for Llama {
    fn drop(&mut self) {
        // SAFETY: raw came from ce_llama_open and is closed once.
        unsafe { ce_llama_close(self.raw) }
    }
}

impl Drop for Whisper {
    fn drop(&mut self) {
        // SAFETY: raw came from ce_whisper_open and is closed once.
        unsafe { ce_whisper_close(self.raw) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_or_garbage_model_is_refused() {
        assert_eq!(Whisper::open(Path::new("/nonexistent/model.bin"), false).err(), Some(Error::Model));
        let d = std::env::temp_dir().join(format!("ce-garbage-{}", std::process::id()));
        std::fs::write(&d, b"not a model at all, just bytes").unwrap();
        assert_eq!(Whisper::open(&d, false).err(), Some(Error::Model));
        std::fs::remove_file(&d).unwrap();
    }

    #[test]
    fn a_path_with_a_nul_is_refused() {
        assert_eq!(Whisper::open(Path::new("a\0b"), false).err(), Some(Error::Model));
    }
}

#[cfg(test)]
mod wrong_tests {
    use super::*;

    fn said(text: &str) -> Recognised {
        Recognised { language: "en".into(), segments: vec![Segment { start_ms: 0, end_ms: 1000, text: text.into(), no_speech: 0.0 }] }
    }

    #[test]
    fn a_sentence_said_twice_or_far_too_many_words_are_wrong_and_ordinary_speech_is_not() {
        assert!(!looks_wrong(&said("And so, my fellow Americans, ask not what your country can do for you."), 8.0));
        assert!(!looks_wrong(&said("Yes, yes, no, no, yes."), 3.0), "short repeats are how people talk");
        assert!(!looks_wrong(&said("And so my fellow Americans,"), 3.0));
        assert!(looks_wrong(&said("And so, my fellow Americans, ask not.And so, my fellow Americans, ask not."), 5.0));
        assert!(looks_wrong(&said("And so my fellow Americans. And so my fellow Americans."), 3.0));
        let run_on = "word ".repeat(80);
        assert!(looks_wrong(&said(&run_on), 3.0));
        assert!(!looks_wrong(&said(&run_on), 30.0));
        assert!(!looks_wrong(&said(""), 3.0));
    }
}

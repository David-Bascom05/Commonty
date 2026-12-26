//! The ggml engine (docs/design/dictation.md, Engines and Dependencies):
//! whisper.cpp, vendored at one pinned release, behind our own thin C layer
//! (`native/shim.cpp`). This crate is the only place with `unsafe` for it.
//! Nothing here reaches the network or the disk beyond opening the model
//! file it is given, and it never translates.
pub mod asr_lang;
pub mod backend;
pub use backend::Ggml;
use std::ffi::{CStr, CString, c_char, c_float, c_int, c_longlong};
use std::path::Path;

#[repr(C)]
struct Raw {
    _private: [u8; 0],
}

// The C layer's functions. The phone's app has no engine (build.rs builds none for it): there each of them is one that is
// never reached, since `cpu_supported` says no before a model is opened.
macro_rules! native {
    ($(fn $name:ident($($arg:ident: $of:ty),* $(,)?) $(-> $back:ty)?;)*) => {
        #[cfg(not(target_os = "android"))]
        unsafe extern "C" {
            $(#[allow(clippy::too_many_arguments)] fn $name($($arg: $of),*) $(-> $back)?;)*
        }
        $(#[cfg(target_os = "android")]
        #[allow(clippy::too_many_arguments)]
        unsafe fn $name($(_: $of),*) $(-> $back)? {
            unreachable!("the phone's app has no engine")
        })*
    };
}

native! {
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
    fn ce_vad_segments(v: *mut Raw, pcm: *const c_float, n: c_int, threshold: c_float, min_speech_ms: c_int, min_silence_ms: c_int, pad_ms: c_int, out: *mut c_float, cap: c_int) -> c_int;
    fn ce_asr_open(model: *const c_char, mmproj: *const c_char, use_gpu: c_int, threads: c_int, why: *mut c_char, room: usize) -> *mut Raw;
    fn ce_asr_close(a: *mut Raw);
    fn ce_asr_forget(a: *mut Raw);
    fn ce_asr_run(a: *mut Raw, pcm: *const c_float, n: c_int, context: *const c_char, language: *const c_char, so_far: c_int, max_new: c_int, out: *mut c_char, cap: c_int, lang: *mut c_char, lang_cap: c_int, why: *mut c_char, room: usize) -> c_int;
    fn ce_gpu_report_c(out: *mut c_char, cap: usize);
    fn ce_llama_open(path: *const c_char, n_ctx: c_int, n_gpu_layers: c_int, threads: c_int) -> *mut Raw;
    fn ce_llama_close(l: *mut Raw);
    fn ce_llama_chat(l: *mut Raw, system: *const c_char, user: *const c_char, max_new: c_int, out: *mut c_char, cap: c_int) -> c_int;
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

/// Qwen3-ASR: a small language model that is given the sound's encoding (llama.cpp's audio input, `mtmd`) and writes what was
/// said, with its punctuation and capitals, in 30 languages and 22 Chinese dialects. The same words every time.
pub struct Asr {
    raw: *mut Raw,
}

// SAFETY: as Whisper: one thread at a time through `&mut self`.
unsafe impl Send for Asr {}

impl Drop for Asr {
    fn drop(&mut self) {
        // SAFETY: raw came from ce_asr_open and is closed once.
        unsafe { ce_asr_close(self.raw) }
    }
}

/// What the model said: the words, and the language it named ("English").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub text: String,
    pub language: String,
}

impl Asr {
    /// `use_gpu`: the strongest device this build can use, if there is one; the caller opens again without it if that fails.
    pub fn open(model: &Path, mmproj: &Path, use_gpu: bool, threads: usize) -> Result<Asr, String> {
        let m = CString::new(model.to_str().ok_or("the model's name")?).map_err(|_| "the model's name")?;
        let p = CString::new(mmproj.to_str().ok_or("the model's name")?).map_err(|_| "the model's name")?;
        let mut why = vec![0u8; 256];
        // SAFETY: both are NUL-terminated strings, and `why` has the room it is told.
        let raw = unsafe { ce_asr_open(m.as_ptr(), p.as_ptr(), use_gpu as c_int, threads.clamp(1, 64) as c_int, why.as_mut_ptr().cast(), why.len()) };
        if raw.is_null() {
            return Err(CStr::from_bytes_until_nul(&why).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default());
        }
        Ok(Asr { raw })
    }

    /// Nothing of a sound asked about `so_far` stays
    pub fn forget(&mut self) {
        // SAFETY: raw is this recogniser's, and nobody else has it (&mut)
        unsafe { ce_asr_forget(self.raw) }
    }

    /// Recognises 16 kHz mono samples (at most about thirty seconds at once). `context`: words to expect; `language`:
    /// the language's English name, or None to let the model say. `so_far`: the same sound comes again, longer, and what was
    /// worked out of it stays here for that; without it nothing of it stays.
    pub fn recognise(&mut self, pcm: &[f32], context: &str, language: Option<&str>, so_far: bool) -> Result<Said, Error> {
        // longest answer: a person says about 5 words, 12 tokens, a second; a model that runs on is stopped well before a minute of that
        let most = ((pcm.len() as f32 / 16_000.0) * 14.0) as c_int + 48;
        self.answer(pcm, context, language, so_far, most)
    }

    /// The language's English name, or None when nothing is said: the answer begins with it, and is stopped at its first words.
    pub fn tell(&mut self, pcm: &[f32]) -> Result<Option<String>, Error> {
        let said = self.answer(pcm, "", None, false, 8)?;
        Ok((!said.text.is_empty()).then_some(said.language))
    }

    fn answer(&mut self, pcm: &[f32], context: &str, language: Option<&str>, so_far: bool, max_new: c_int) -> Result<Said, Error> {
        if pcm.is_empty() || pcm.len() > MAX_SAMPLES {
            return Err(Error::Audio);
        }
        let ctx = CString::new(context.replace('\0', " ")).map_err(|_| Error::Language)?;
        let lang = CString::new(language.unwrap_or("").replace('\0', " ")).map_err(|_| Error::Language)?;
        let mut out = vec![0u8; 16 * 1024];
        let mut said = vec![0u8; 64];
        let mut why = vec![0u8; 256];
        // SAFETY: pcm and the strings are valid for the call; each out buffer has the room it is told.
        let n = unsafe {
            ce_asr_run(self.raw, pcm.as_ptr(), pcm.len() as c_int, ctx.as_ptr(), lang.as_ptr(), so_far as c_int, max_new, out.as_mut_ptr().cast(), out.len() as c_int, said.as_mut_ptr().cast(), said.len() as c_int, why.as_mut_ptr().cast(), why.len())
        };
        if n < 0 {
            return Err(Error::Engine);
        }
        out.truncate(n as usize);
        let text = String::from_utf8_lossy(&out).trim().to_string();
        let language = CStr::from_bytes_until_nul(&said).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Said { text, language })
    }
}

/// What ggml found to compute on, one device a line, and which it uses ("[used]"): for the report a person can ask for when a
/// graphics card seems not to be used. The engine's backends are set up by the first call (a few seconds the first time).
pub fn gpu_report() -> String {
    let mut out = vec![0u8; 4096];
    // SAFETY: the buffer has the room it is told.
    unsafe { ce_gpu_report_c(out.as_mut_ptr().cast(), out.len()) };
    CStr::from_bytes_until_nul(&out).map(|c| c.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Whether this computer's processor can run the engine: it is built for the instruction sets of every x86-64 computer
/// since 2013 (AVX2, FMA, F16C), and without them it would stop with an illegal instruction. Other kinds of processor are built for themselves.
pub fn cpu_supported() -> Result<(), String> {
    if cfg!(target_os = "android") {
        return Err("This phone cannot recognise speech itself yet.".into());
    }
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

/// A chat model (GGUF) run greedily: temperature 0, no sampling choices.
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

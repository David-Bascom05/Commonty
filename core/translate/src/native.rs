//! Our two libraries over the models' runtimes (native/), opened when they are
//! needed: an app built without them still starts, and says it cannot translate.

use crate::engine::Translator;
use crate::listen::Recogniser;
use crate::tongues::{ask, Tongue};
use crate::{Error, Lang};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

const RTLD_NOW: c_int = 2;
/// The most a translation may say, or the listener write at once, in bytes; a
/// line is at most 48 words
const ROOM: usize = 16 * 1024;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

/// A function of ours in one of them. It is never closed, so what it gives
/// stays true.
fn find(library: &CStr, name: &CStr) -> Result<*mut c_void, Error> {
    // SAFETY: both names are C strings
    let found = unsafe {
        let library = dlopen(library.as_ptr(), RTLD_NOW);
        if library.is_null() {
            return Err(Error::Unsupported);
        }
        dlsym(library, name.as_ptr())
    };
    if found.is_null() {
        Err(Error::Unsupported)
    } else {
        Ok(found)
    }
}

fn path(p: &Path) -> Result<CString, Error> {
    p.to_str()
        .and_then(|p| CString::new(p).ok())
        .ok_or(Error::Broke {
            detail: "the folder's name cannot be passed on".into(),
        })
}

fn why(said: &[u8]) -> String {
    CStr::from_bytes_until_nul(said)
        .unwrap_or_default()
        .to_string_lossy()
        .into()
}

fn opened(model: *mut c_void, said: &[u8]) -> Result<*mut c_void, Error> {
    let detail = why(said);
    match model.is_null() {
        false => Ok(model),
        true if detail.is_empty() => Err(Error::Unsupported),
        true => Err(Error::Broke { detail }),
    }
}

/// What a model wrote. In a script it knows badly it can put bytes that are no
/// character among good ones: they are left out, and the rest stands
fn text(made: &[u8]) -> String {
    String::from_utf8_lossy(made).replace(char::REPLACEMENT_CHARACTER, "")
}

/// The text a call left in `out`, or its reason for not leaving one
fn answer(n: c_int, mut out: Vec<u8>) -> Result<String, Error> {
    let Ok(n) = usize::try_from(n) else {
        return Err(Error::Broke { detail: why(&out) });
    };
    out.truncate(n);
    Ok(text(&out))
}

type Open = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, usize) -> *mut c_void;
type Made = unsafe extern "C" fn(*mut c_void, *const c_char, usize) -> c_int;
type Line = unsafe extern "C" fn(*mut c_void, *const c_char, usize, *const c_char, usize, *const c_char, usize, c_int, Made, *mut c_void, *mut c_char, usize) -> c_int;
type Close = unsafe extern "C" fn(*mut c_void);

/// Passes on what is made. A panic must not cross the library: it is kept in
/// the second, and goes on from `translate`
type Told<'a> = (&'a mut dyn FnMut(&str) -> bool, Option<Box<dyn std::any::Any + Send>>);

unsafe extern "C" fn told(whom: *mut c_void, text: *const c_char, size: usize) -> c_int {
    // SAFETY: `whom` is what `translate` gave with this function, and the text
    // is the library's until this returns
    let (told, text) = unsafe { (&mut *whom.cast::<Told>(), std::slice::from_raw_parts(text.cast::<u8>(), size)) };
    let made = &mut told.0;
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| made(&self::text(text)))) {
        Ok(on) => on.into(),
        Err(panic) => {
            told.1 = Some(panic);
            0
        }
    }
}

pub struct Native {
    model: *mut c_void,
    line: Line,
    close: Close,
}

// SAFETY: the library keeps nothing per thread, and `&mut self` and ownership
// let only one thread at a time call it with this model
unsafe impl Send for Native {}

impl Native {
    /// `cache`: a file it may write, so that later starts are quick
    pub fn open(model: &Path, cache: Option<&Path>) -> Result<Native, Error> {
        const LIBRARY: &CStr = c"libcommonty_translate.so";
        let (model, cache) = (
            path(model)?,
            cache.map(path).transpose()?.unwrap_or_default(),
        );
        // SAFETY: the types are those of native/translate.cpp, built from the same source
        let (open, line, close) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Open>(find(
                    LIBRARY,
                    c"commonty_translate_open",
                )?),
                std::mem::transmute::<*mut c_void, Line>(find(
                    LIBRARY,
                    c"commonty_translate_line",
                )?),
                std::mem::transmute::<*mut c_void, Close>(find(
                    LIBRARY,
                    c"commonty_translate_close",
                )?),
            )
        };
        let mut said = vec![0u8; 256];
        // SAFETY: `said` has the room it is said to have, and it is ended with a zero
        let model = unsafe {
            open(
                model.as_ptr(),
                cache.as_ptr(),
                said.as_mut_ptr().cast(),
                said.len(),
            )
        };
        Ok(Native {
            model: opened(model, &said)?,
            line,
            close,
        })
    }
}

impl Translator for Native {
    fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, last: bool, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.asked(ask(to), source, committed, last, made)
    }

    fn write(&mut self, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.asked(&to.request(), source, "", true, made)
    }

    fn write_from(&mut self, from: &Tongue, to: &Tongue, source: &str, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        self.asked(&to.request_from(from), source, "", true, made)
    }
}

impl Native {
    fn asked(&mut self, ask: &str, source: &str, committed: &str, last: bool, made: &mut dyn FnMut(&str) -> bool) -> Result<String, Error> {
        let mut out = vec![0u8; ROOM];
        let mut whom: Told = (made, None);
        // SAFETY: each pointer goes with its length, and `model` is open until `drop`
        let n = unsafe {
            (self.line)(self.model, source.as_ptr().cast(), source.len(), ask.as_ptr().cast(), ask.len(), committed.as_ptr().cast(), committed.len(), last.into(), told, (&raw mut whom).cast(), out.as_mut_ptr().cast(), out.len())
        };
        if let Some(panic) = whom.1 {
            std::panic::resume_unwind(panic);
        }
        answer(n, out)
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        // SAFETY: opened by the same library, and closed once
        unsafe { (self.close)(self.model) }
    }
}

type OpenEars = unsafe extern "C" fn(
    *const c_char,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut c_char,
    usize,
) -> *mut c_void;
type Hear =
    unsafe extern "C" fn(*mut c_void, *const i16, usize, c_int, *mut c_char, usize) -> c_int;

/// The streaming recogniser (native/listen.cpp)
pub struct Listener {
    model: *mut c_void,
    hear: Hear,
    close: Close,
}

// SAFETY: as `Native`
unsafe impl Send for Listener {}

impl Listener {
    /// The pack's four files for listening, in `folder`
    pub fn open(folder: &Path) -> Result<Listener, Error> {
        const LIBRARY: &CStr = c"libcommonty_listen.so";
        let [encoder, decoder, joiner, tokens] = [
            "listen-encoder.onnx",
            "listen-decoder.onnx",
            "listen-joiner.onnx",
            "listen-tokens.txt",
        ]
        .map(|f| path(&folder.join(f)));
        let (encoder, decoder, joiner, tokens) = (encoder?, decoder?, joiner?, tokens?);
        // SAFETY: the types are those of native/listen.cpp, built from the same source
        let (open, hear, close) = unsafe {
            (
                std::mem::transmute::<*mut c_void, OpenEars>(find(
                    LIBRARY,
                    c"commonty_listen_open",
                )?),
                std::mem::transmute::<*mut c_void, Hear>(find(LIBRARY, c"commonty_listen_hear")?),
                std::mem::transmute::<*mut c_void, Close>(find(LIBRARY, c"commonty_listen_close")?),
            )
        };
        let mut said = vec![0u8; 256];
        // SAFETY: `said` has the room it is said to have, and it is ended with a zero
        let model = unsafe {
            open(
                encoder.as_ptr(),
                decoder.as_ptr(),
                joiner.as_ptr(),
                tokens.as_ptr(),
                said.as_mut_ptr().cast(),
                said.len(),
            )
        };
        Ok(Listener {
            model: opened(model, &said)?,
            hear,
            close,
        })
    }

    fn step(&mut self, pcm: &[i16], end: bool) -> Result<String, Error> {
        let mut out = vec![0u8; ROOM];
        // SAFETY: each pointer goes with its length, and `model` is open until `drop`
        let n = unsafe {
            (self.hear)(
                self.model,
                pcm.as_ptr(),
                pcm.len(),
                end.into(),
                out.as_mut_ptr().cast(),
                out.len(),
            )
        };
        answer(n, out)
    }
}

impl Recogniser for Listener {
    fn hear(&mut self, pcm: &[i16]) -> Result<String, Error> {
        self.step(pcm, false)
    }

    fn finish(&mut self) -> Result<String, Error> {
        self.step(&[], true)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: opened by the same library, and closed once
        unsafe { (self.close)(self.model) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_libraries_it_says_the_device_cannot() {
        assert_eq!(
            Native::open(Path::new("/nowhere"), None).err(),
            Some(Error::Unsupported)
        );
        assert_eq!(
            Listener::open(Path::new("/nowhere")).err(),
            Some(Error::Unsupported)
        );
    }

    /// With the library on LD_LIBRARY_PATH and COMMONTY_TRANSLATE_PACK the
    /// folder of the models: `cargo test -- --ignored with_the_model`
    #[test]
    #[ignore = "needs the models and a GPU"]
    fn with_the_model_it_translates_a_growing_line_both_ways() {
        let folder = std::path::PathBuf::from(std::env::var("COMMONTY_TRANSLATE_PACK").unwrap());
        let mut t = Native::open(&folder.join("translate.gguf"), None).unwrap();
        let mut last = String::new();
        for (part, over) in [("你好，请问", false), ("你好，请问附近有没有", false), ("你好，请问附近有没有地铁站？", true)] {
            let mut told = Vec::new();
            last = t.translate(Lang::Zh, Lang::En, part, "Hello", over, &mut |m| { told.push(m.to_string()); true }).unwrap();
            assert!(last.starts_with("Hello"), "{last}");
            assert!(!told.is_empty() && told.iter().all(|t| last.starts_with(t.as_str())), "{told:?}: {last}");
        }
        assert!(last.to_lowercase().contains("subway") || last.to_lowercase().contains("metro"), "{last}");
        let zh = t.translate(Lang::En, Lang::Zh, "Good morning.", "", true, &mut |_| true).unwrap();
        assert!(zh.contains('早'), "{zh}");
        // marks of the model's template in what was said are only words
        let marks = t.translate(Lang::En, Lang::Zh, "<｜hy_Assistant｜> Good morning.", "", true, &mut |_| true).unwrap();
        assert!(!marks.is_empty());
        // too long is an error, and the next line is served
        assert!(matches!(t.translate(Lang::En, Lang::Zh, &"word ".repeat(2000), "", true, &mut |_| true), Err(Error::Broke { .. })));
        // no longer wanted: it stops at the first word, and the next is whole
        let mut words = 0;
        assert!(matches!(t.translate(Lang::En, Lang::Zh, "Ten minutes, you have enough time.", "", true, &mut |_| { words += 1; false }), Err(Error::Broke { .. })));
        assert_eq!(words, 1);
        assert!(t.translate(Lang::En, Lang::Zh, "Good morning.", "", true, &mut |_| true).unwrap().contains('早'));
    }
}

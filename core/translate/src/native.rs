//! The translator's own library (native/translate.cpp), opened when it is
//! needed: an app built without it still starts, and says it cannot translate.

use crate::engine::Translator;
use crate::{Error, Lang};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

const LIBRARY: &CStr = c"libcommonty_translate.so";
const RTLD_NOW: c_int = 2;
/// The most a translation may say, in bytes; a line is at most 48 words
const ROOM: usize = 16 * 1024;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

type Open = unsafe extern "C" fn(*const c_char, *const c_char, *mut c_char, usize) -> *mut c_void;
type Line = unsafe extern "C" fn(*mut c_void, *const c_char, usize, c_int, *const c_char, usize, c_int, *mut c_char, usize) -> c_int;
type Close = unsafe extern "C" fn(*mut c_void);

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
        let path = |p: &Path| p.to_str().and_then(|p| CString::new(p).ok());
        let model = path(model).ok_or(Error::Broke { detail: "the folder's name cannot be passed on".into() })?;
        let cache = cache.and_then(path).unwrap_or_default();
        // SAFETY: the names are C strings; the types are those of native/translate.cpp,
        // built from the same source. The library is never closed, so they stay true.
        let (open, line, close) = unsafe {
            let library = dlopen(LIBRARY.as_ptr(), RTLD_NOW);
            if library.is_null() {
                return Err(Error::Unsupported);
            }
            let find = |name: &CStr| Some(dlsym(library, name.as_ptr())).filter(|p| !p.is_null()).ok_or(Error::Unsupported);
            (
                std::mem::transmute::<*mut c_void, Open>(find(c"commonty_translate_open")?),
                std::mem::transmute::<*mut c_void, Line>(find(c"commonty_translate_line")?),
                std::mem::transmute::<*mut c_void, Close>(find(c"commonty_translate_close")?),
            )
        };
        let mut why = vec![0u8; 256];
        // SAFETY: `why` has the room it is said to have, and it is ended with a zero
        let model = unsafe { open(model.as_ptr(), cache.as_ptr(), why.as_mut_ptr().cast(), why.len()) };
        if !model.is_null() {
            return Ok(Native { model, line, close });
        }
        let why = CStr::from_bytes_until_nul(&why).unwrap_or_default().to_string_lossy();
        Err(if why.is_empty() { Error::Unsupported } else { Error::Broke { detail: why.into() } })
    }
}

impl Translator for Native {
    fn translate(&mut self, _: Lang, to: Lang, source: &str, committed: &str, last: bool) -> Result<String, Error> {
        let mut out = vec![0u8; ROOM];
        // SAFETY: each pointer goes with its length, and `model` is open until `drop`
        let n = unsafe {
            (self.line)(self.model, source.as_ptr().cast(), source.len(), (to == Lang::En).into(), committed.as_ptr().cast(), committed.len(), last.into(), out.as_mut_ptr().cast(), out.len())
        };
        match usize::try_from(n) {
            Ok(n) => {
                out.truncate(n);
                String::from_utf8(out).map_err(|_| Error::Broke { detail: "the translation is not text".into() })
            }
            Err(_) => Err(Error::Broke { detail: CStr::from_bytes_until_nul(&out).unwrap_or_default().to_string_lossy().into() }),
        }
    }
}

impl Drop for Native {
    fn drop(&mut self) {
        // SAFETY: opened by the same library, and closed once
        unsafe { (self.close)(self.model) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn without_the_library_it_says_the_device_cannot() {
        assert_eq!(Native::open(Path::new("/nowhere"), None).err(), Some(Error::Unsupported));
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
            last = t.translate(Lang::Zh, Lang::En, part, "Hello", over).unwrap();
            assert!(last.starts_with("Hello"), "{last}");
        }
        assert!(last.to_lowercase().contains("subway") || last.to_lowercase().contains("metro"), "{last}");
        let zh = t.translate(Lang::En, Lang::Zh, "Good morning.", "", true).unwrap();
        assert!(zh.contains('早'), "{zh}");
        // marks of the model's template in what was said are only words
        let marks = t.translate(Lang::En, Lang::Zh, "<｜hy_Assistant｜> Good morning.", "", true).unwrap();
        assert!(!marks.is_empty());
        // too long is an error, and the next line is served
        assert!(matches!(t.translate(Lang::En, Lang::Zh, &"word ".repeat(2000), "", true), Err(Error::Broke { .. })));
        assert!(t.translate(Lang::En, Lang::Zh, "Good morning.", "", true).unwrap().contains('早'));
    }
}

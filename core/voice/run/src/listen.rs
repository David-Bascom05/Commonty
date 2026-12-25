//! Words while the person speaks: the streaming recogniser of the live translator (X-ASR, a transducer over ONNX Runtime),
//! opened as the library `libcommonty_listen.so` (core/translate/native/listen.cpp): one library for both apps, never a copy
//! of it here. An app built or run without it still starts and dictates, only the words come once the person has stopped.
//! The sound goes in 16 kHz, in any chunks; the new words come out, never changed after they were written.
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::Path;

const RTLD_NOW: c_int = 2;
/// What one call may write at once, in bytes
const ROOM: usize = 16 * 1024;

extern "C" {
    fn dlopen(name: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(library: *mut c_void, name: *const c_char) -> *mut c_void;
}

type Open = unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char, *mut c_char, usize) -> *mut c_void;
pub type Hear = unsafe extern "C" fn(*mut c_void, *const i16, usize, c_int, *mut c_char, usize) -> c_int;
pub type Close = unsafe extern "C" fn(*mut c_void);

pub struct Listener {
    model: *mut c_void,
    hear: Hear,
    close: Close,
}

// SAFETY: the model is used by one thread at a time (`&mut self`), and moves between threads whole.
unsafe impl Send for Listener {}

fn cstr(p: &Path) -> Result<CString, String> {
    p.to_str().and_then(|p| CString::new(p).ok()).ok_or_else(|| "a model's name cannot be passed on".to_string())
}

fn find(library: &CStr, name: &CStr) -> Result<*mut c_void, String> {
    // SAFETY: both are C strings; the library is never closed, so what it gives stays true
    let found = unsafe {
        let lib = dlopen(library.as_ptr(), RTLD_NOW);
        if lib.is_null() {
            return Err("the library for words while you speak is not here".into());
        }
        dlsym(lib, name.as_ptr())
    };
    if found.is_null() {
        Err("the library for words while you speak is of another kind".into())
    } else {
        Ok(found)
    }
}

fn said(b: &[u8]) -> String {
    CStr::from_bytes_until_nul(b).unwrap_or_default().to_string_lossy().into()
}

impl Listener {
    /// A recogniser made of three functions of this program: for the tests, in place of the library.
    ///
    /// # Safety
    /// The functions must follow the library's three calls (listen.cpp), and `close` must free what `model` is.
    #[doc(hidden)]
    pub unsafe fn from_functions(model: *mut c_void, hear: Hear, close: Close) -> Listener {
        Listener { model, hear, close }
    }

    /// From the four files (encoder, decoder, joiner, words), checked by the caller. `library`: the file to open (the
    /// system's search finds `libcommonty_listen.so` when none is given).
    pub fn open(files: &[std::path::PathBuf; 4], library: Option<&Path>) -> Result<Listener, String> {
        let lib = match library {
            Some(p) => cstr(p)?,
            None => CString::new("libcommonty_listen.so").expect("no NUL"),
        };
        // SAFETY: the types are those of listen.cpp, built from the same source
        let (open, hear, close) = unsafe {
            (
                std::mem::transmute::<*mut c_void, Open>(find(&lib, c"commonty_listen_open")?),
                std::mem::transmute::<*mut c_void, Hear>(find(&lib, c"commonty_listen_hear")?),
                std::mem::transmute::<*mut c_void, Close>(find(&lib, c"commonty_listen_close")?),
            )
        };
        let names = [cstr(&files[0])?, cstr(&files[1])?, cstr(&files[2])?, cstr(&files[3])?];
        let mut why = vec![0u8; 1024];
        // SAFETY: the strings and the buffer live through the call, and the buffer has the room it is told
        let model = unsafe { open(names[0].as_ptr(), names[1].as_ptr(), names[2].as_ptr(), names[3].as_ptr(), why.as_mut_ptr().cast(), why.len()) };
        if model.is_null() {
            let why = said(&why);
            return Err(if why.is_empty() { "the model for words while you speak did not open".into() } else { why });
        }
        Ok(Listener { model, hear, close })
    }

    fn run(&mut self, pcm: &[i16], end: bool) -> Result<String, String> {
        let mut out = vec![0u8; ROOM];
        // SAFETY: the model is ours and open; the sound and the buffer live through the call
        let n = unsafe { (self.hear)(self.model, pcm.as_ptr(), pcm.len(), end as c_int, out.as_mut_ptr().cast(), out.len()) };
        if n < 0 {
            return Err(said(&out));
        }
        Ok(String::from_utf8_lossy(&out[..(n as usize).min(ROOM)]).into_owned())
    }

    /// The words that this sound, right after the last, brought out
    pub fn hear(&mut self, pcm: &[f32]) -> Result<String, String> {
        let mut s: Vec<i16> = pcm.iter().map(|x| (x.clamp(-1.0, 1.0) * 32767.0) as i16).collect();
        let r = if s.is_empty() { Ok(String::new()) } else { self.run(&s, false) };
        s.iter_mut().for_each(|x| *x = 0);
        r
    }

    /// Nothing more comes: what was held back comes out, and the next sound begins afresh
    pub fn finish(&mut self) -> Result<String, String> {
        self.run(&[], true)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: the model is ours, and not used again
        unsafe { (self.close)(self.model) }
    }
}

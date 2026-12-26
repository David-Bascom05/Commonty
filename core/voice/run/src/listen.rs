//! Words while the person speaks: the streaming recogniser of the live translator (X-ASR, a transducer over ONNX Runtime),
//! opened as the library `libcommonty_listen` (core/listen): one library for both apps, never a copy of it here. An app built
//! or run without it still starts and dictates, only the words come once the person has stopped.
//! The sound goes in 16 kHz, in any chunks; the new words come out, never changed after they were written.
use libloading::Library;
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};

/// What the library's file is called here
const NAME: &str = if cfg!(windows) {
    "commonty_listen.dll"
} else if cfg!(target_os = "macos") {
    "libcommonty_listen.dylib"
} else {
    "libcommonty_listen.so"
};
/// What one call may write at once, in bytes
const ROOM: usize = 16 * 1024;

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

/// Where the library is looked for, first to last. A package puts it in a folder of the app's own beside the program: `lib/commonty`
/// (Linux: deb, rpm, AppImage), `Frameworks` (a Mac), the program's own folder (Windows). By its name alone only on Linux, where the
/// Nix package's wrapper says where it is, and on a phone, where it is in the app's package: Windows would look in the folder the app was started from too, where anyone may have put one.
fn places(program: Option<&Path>) -> Vec<PathBuf> {
    let beside = program.and_then(Path::parent).map(|dir| {
        if cfg!(windows) {
            dir.join(NAME)
        } else if cfg!(target_os = "macos") {
            dir.join("../Frameworks").join(NAME)
        } else {
            dir.join("../lib/commonty").join(NAME)
        }
    });
    let mut all: Vec<PathBuf> = beside.into_iter().collect();
    if cfg!(any(target_os = "linux", target_os = "android")) {
        all.push(NAME.into());
    }
    all
}

/// The library, from `given` or the first place that has it. It is never closed: what is found in it stays true.
fn library(given: Option<&Path>) -> Result<&'static Library, String> {
    let program = std::env::current_exe().ok();
    let places = given.map_or_else(|| places(program.as_deref()), |p| vec![p.to_path_buf()]);
    let mut why = String::new();
    for p in places {
        // SAFETY: our own library, which runs nothing of its own when it is opened
        match unsafe { Library::new(&p) } {
            Ok(l) => return Ok(Box::leak(Box::new(l))),
            Err(e) => why = format!("{why}; {}: {e}", p.display()),
        }
    }
    Err(format!("the library for words while you speak is not here{why}"))
}

/// One of its functions
///
/// # Safety
/// `F` must be the function's own type (listen.cpp).
unsafe fn find<F: Copy + 'static>(library: &'static Library, name: &CStr) -> Result<F, String> {
    // SAFETY: the caller's promise
    unsafe { library.get::<F>(name.to_bytes_with_nul()) }.map(|f| *f).map_err(|e| format!("the library for words while you speak is of another kind: {e}"))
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

    /// From the four files (encoder, decoder, joiner, words), checked by the caller. `given`: the library's file, for a test (`places`
    /// says where it is found otherwise).
    pub fn open(files: &[PathBuf; 4], given: Option<&Path>) -> Result<Listener, String> {
        let lib = library(given)?;
        // SAFETY: the types are those of listen.cpp
        let (open, hear, close) = unsafe { (find::<Open>(lib, c"commonty_listen_open")?, find::<Hear>(lib, c"commonty_listen_hear")?, find::<Close>(lib, c"commonty_listen_close")?) };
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_apps_own_folder_is_looked_in_first_and_a_bare_name_only_on_linux() {
        let p = places(Some(Path::new("/opt/x/bin/commonty-app")));
        assert!(p[0].starts_with("/opt/x/bin") && p[0].ends_with(NAME), "{p:?}");
        assert_eq!(p.iter().any(|p| p.parent() == Some(Path::new(""))), cfg!(any(target_os = "linux", target_os = "android")), "{p:?}");
    }

    #[test]
    fn a_library_that_is_not_there_or_is_none_says_which_file_and_why() {
        let files = ["e", "d", "j", "t"].map(PathBuf::from);
        let e = Listener::open(&files, Some(Path::new("/nowhere/listen"))).err().unwrap();
        assert!(e.contains("not here") && e.contains("/nowhere/listen"), "{e}");
    }
}

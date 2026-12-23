//! Typing into other apps on X11 (docs/design/dictation.md, Typing into other
//! apps): the XTest extension, through libX11 and libXtst opened at run time
//! (no link, no crate for X), so a computer without them is only told so.
//! Only what `commonty_voice::typing::plan` returns is typed, and only
//! characters the keyboard has a key for: ASCII, the Return key. Anything
//! else is the clipboard's job (`typing::strategy`), never a guessed key.
pub mod hotkey;
use commonty_voice::typing::Action;
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};

type Display = *mut c_void;

/// The libraries, opened once for the process and never closed: closing and opening libX11 again
/// would reset its state, and Xlib is told once, before any display is opened, that threads use it
/// (without that, displays opened by different threads of one process corrupt Xlib's shared state).
pub(crate) fn libx11() -> Result<&'static Library, Error> {
    static LIB: std::sync::OnceLock<Option<Library>> = std::sync::OnceLock::new();
    LIB.get_or_init(|| {
        // SAFETY: loading a system library runs its initialisers, as any program using X does; XInitThreads
        // takes nothing and is called before any other Xlib call of this process.
        unsafe {
            let l = Library::new("libX11.so.6").ok()?;
            if let Ok(f) = l.get::<unsafe extern "C" fn() -> c_int>(b"XInitThreads\0") {
                f();
            }
            Some(l)
        }
    })
    .as_ref()
    .ok_or(Error::NoLibraries)
}

/// One thread in Xlib at a time, whatever Xlib promises: this crate's displays are few and its calls short,
/// and a lock costs nothing against a corrupted heap.
pub(crate) fn xlock() -> std::sync::MutexGuard<'static, ()> {
    static X: std::sync::Mutex<()> = std::sync::Mutex::new(());
    X.lock().unwrap_or_else(|e| e.into_inner())
}

fn libxtst() -> Result<&'static Library, Error> {
    static LIB: std::sync::OnceLock<Option<Library>> = std::sync::OnceLock::new();
    // SAFETY: as above.
    LIB.get_or_init(|| unsafe { Library::new("libXtst.so.6").ok() }).as_ref().ok_or(Error::NoLibraries)
}

const SHIFT_L: c_ulong = 0xffe1;
const RETURN: c_ulong = 0xff0d;
const TAB: c_ulong = 0xff09;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// libX11 or libXtst is not here
    NoLibraries,
    /// no display to type into
    NoDisplay,
    /// the X server has no XTest extension
    NoXTest,
    /// a character the keyboard has no key for: the clipboard's job
    NoKey(char),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoLibraries => write!(f, "the X libraries are not on this computer"),
            Error::NoDisplay => write!(f, "there is no X display to type into"),
            Error::NoXTest => write!(f, "this X server has no XTest extension"),
            Error::NoKey(c) => write!(f, "no key types {c:?}"),
        }
    }
}
impl std::error::Error for Error {}

pub struct Typer {
    x11: &'static Library,
    xtst: &'static Library,
    dpy: Display,
}

// one thread types at a time (`&mut self`); the display is this struct's alone
unsafe impl Send for Typer {}

impl Typer {
    /// Opens the display named by `DISPLAY` (or `display`).
    pub fn open(display: Option<&str>) -> Result<Typer, Error> {
        threads_first();
        let _x = xlock();
        let (x11, xtst) = (libx11()?, libxtst()?);
        let name = display.map(|d| std::ffi::CString::new(d).map_err(|_| Error::NoDisplay)).transpose()?;
        // SAFETY: XOpenDisplay takes a NUL-terminated name or null.
        let dpy = unsafe {
            let open: Symbol<unsafe extern "C" fn(*const c_char) -> Display> = x11.get(b"XOpenDisplay\0").map_err(|_| Error::NoLibraries)?;
            open(name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()))
        };
        if dpy.is_null() {
            return Err(Error::NoDisplay);
        }
        let t = Typer { x11, xtst, dpy };
        // SAFETY: the display is live.
        let ok = unsafe {
            let q: Symbol<unsafe extern "C" fn(Display, *mut c_int, *mut c_int, *mut c_int, *mut c_int) -> c_int> = t.xtst.get(b"XTestQueryExtension\0").map_err(|_| Error::NoLibraries)?;
            let (mut a, mut b, mut c, mut d) = (0, 0, 0, 0);
            q(t.dpy, &mut a, &mut b, &mut c, &mut d) != 0
        };
        if !ok {
            return Err(Error::NoXTest);
        }
        Ok(t)
    }

    fn keycode(&self, keysym: c_ulong) -> Result<c_uint, ()> {
        // SAFETY: the display is live and the symbol exists in libX11.
        let kc = unsafe {
            let f: Symbol<unsafe extern "C" fn(Display, c_ulong) -> c_uint> = self.x11.get(b"XKeysymToKeycode\0").map_err(|_| ())?;
            f(self.dpy, keysym)
        };
        if kc == 0 { Err(()) } else { Ok(kc) }
    }

    /// The keysym the key has at a shift level (0 plain, 1 shifted).
    fn level(&self, kc: c_uint, level: c_int) -> c_ulong {
        // SAFETY: as above.
        unsafe {
            match self.x11.get::<unsafe extern "C" fn(Display, c_uint, c_int) -> c_ulong>(b"XKeycodeToKeysym\0") {
                Ok(f) => f(self.dpy, kc, level),
                Err(_) => 0,
            }
        }
    }

    fn fake(&self, kc: c_uint, press: bool) {
        // SAFETY: the display is live; XTest fakes a key event on it.
        unsafe {
            if let Ok(f) = self.xtst.get::<unsafe extern "C" fn(Display, c_uint, c_int, c_ulong) -> c_int>(b"XTestFakeKeyEvent\0") {
                f(self.dpy, kc, press as c_int, 0);
            }
        }
    }

    fn flush(&self) {
        // SAFETY: as above.
        unsafe {
            if let Ok(f) = self.x11.get::<unsafe extern "C" fn(Display, c_int) -> c_int>(b"XSync\0") {
                f(self.dpy, 0);
            }
        }
    }

    /// Moves the pointer (for a test window; typing goes where the focus or the pointer is).
    pub fn pointer_to(&mut self, x: i32, y: i32) {
        let _x = xlock();
        // SAFETY: as above.
        unsafe {
            if let Ok(f) = self.xtst.get::<unsafe extern "C" fn(Display, c_int, c_int, c_int, c_ulong) -> c_int>(b"XTestFakeMotionEvent\0") {
                f(self.dpy, -1, x, y, 0);
            }
        }
        self.flush();
    }

    /// The name of the app that has the keyboard: the class of the window with the input
    /// focus (or under the pointer where nothing is focused, as with no window manager),
    /// looked for upward through its parents, as an app's own windows are inside a frame.
    /// Settings name apps by it ("KeePassXC"); the window's title is never read.
    pub fn active_app(&self) -> Option<String> {
        let _x = xlock();
        // SAFETY: the display is live; each call takes what its signature says, and the strings
        // Xlib allocates are copied and freed with XFree.
        unsafe {
            type Window = c_ulong;
            let focus: Symbol<unsafe extern "C" fn(Display, *mut Window, *mut c_int) -> c_int> = self.x11.get(b"XGetInputFocus\0").ok()?;
            let query_tree: Symbol<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut *mut Window, *mut c_uint) -> c_int> = self.x11.get(b"XQueryTree\0").ok()?;
            let class_hint: Symbol<unsafe extern "C" fn(Display, Window, *mut [*mut c_char; 2]) -> c_int> = self.x11.get(b"XGetClassHint\0").ok()?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> = self.x11.get(b"XFree\0").ok()?;
            let mut win: Window = 0;
            let mut revert = 0;
            focus(self.dpy, &mut win, &mut revert);
            if win <= 1 {
                // PointerRoot or None: the window under the pointer
                let root_of: Symbol<unsafe extern "C" fn(Display, c_int) -> Window> = self.x11.get(b"XDefaultRootWindow\0").ok()?;
                let qp: Symbol<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int> = self.x11.get(b"XQueryPointer\0").ok()?;
                let root = root_of(self.dpy, 0);
                let (mut r, mut child, mut a, mut b, mut c, mut d, mut mask) = (0, 0, 0, 0, 0, 0, 0);
                qp(self.dpy, root, &mut r, &mut child, &mut a, &mut b, &mut c, &mut d, &mut mask);
                win = child;
            }
            for _ in 0..16 {
                if win <= 1 {
                    return None;
                }
                let mut hint = [std::ptr::null_mut::<c_char>(); 2];
                if class_hint(self.dpy, win, &mut hint) != 0 {
                    let pick = if hint[1].is_null() { hint[0] } else { hint[1] };
                    let name = (!pick.is_null()).then(|| std::ffi::CStr::from_ptr(pick).to_string_lossy().into_owned());
                    for h in hint {
                        if !h.is_null() {
                            free(h as *mut c_void);
                        }
                    }
                    if name.as_ref().is_some_and(|n| !n.is_empty()) {
                        return name;
                    }
                }
                let (mut root, mut parent) = (0, 0);
                let mut kids: *mut Window = std::ptr::null_mut();
                let mut n = 0;
                if query_tree(self.dpy, win, &mut root, &mut parent, &mut kids, &mut n) == 0 {
                    return None;
                }
                if !kids.is_null() {
                    free(kids as *mut c_void);
                }
                win = parent;
            }
            None
        }
    }

    /// Holds a chord down for a moment and lets it go (the tests press the hotkey this way;
    /// the real one is pressed by a person).
    pub fn chord(&mut self, mods: &[c_ulong], keysym: c_ulong, held: std::time::Duration) -> Result<(), Error> {
        let x = xlock();
        let kcs = mods.iter().map(|m| self.keycode(*m)).collect::<Result<Vec<_>, _>>().map_err(|_| Error::NoKey('?'))?;
        let kc = self.keycode(keysym).map_err(|_| Error::NoKey('?'))?;
        for k in &kcs {
            self.fake(*k, true);
        }
        self.fake(kc, true);
        self.flush();
        drop(x);
        std::thread::sleep(held);
        let _x = xlock();
        self.fake(kc, false);
        for k in kcs.iter().rev() {
            self.fake(*k, false);
        }
        self.flush();
        Ok(())
    }

    fn key(&self, keysym: c_ulong, c: char) -> Result<(), Error> {
        let kc = self.keycode(keysym).map_err(|_| Error::NoKey(c))?;
        // a symbol on the shifted level of its key needs Shift held
        let shift = self.level(kc, 0) != keysym && self.level(kc, 1) == keysym;
        let sh = if shift { Some(self.keycode(SHIFT_L).map_err(|_| Error::NoKey(c))?) } else { None };
        if let Some(s) = sh {
            self.fake(s, true);
        }
        self.fake(kc, true);
        self.fake(kc, false);
        if let Some(s) = sh {
            self.fake(s, false);
        }
        Ok(())
    }

    /// Types what a plan says, or says which character it cannot and types nothing of the rest
    /// (what came before stays typed: the plan is chunked so the caller can check focus between).
    pub fn type_plan(&mut self, plan: &[Action]) -> Result<(), Error> {
        let _x = xlock();
        // all of it is checked first, so a character without a key stops the whole plan
        for a in plan {
            if let Action::Text(t) = a {
                if let Some(c) = t.chars().find(|c| !(c.is_ascii() && (*c == '\t' || !c.is_control()))) {
                    return Err(Error::NoKey(c));
                }
            }
        }
        for a in plan {
            match a {
                Action::Return => self.key(RETURN, '\n')?,
                Action::Text(t) => {
                    for c in t.chars() {
                        let sym = if c == '\t' { TAB } else { c as c_ulong };
                        self.key(sym, c)?;
                    }
                }
            }
            self.flush();
        }
        Ok(())
    }
}

impl Drop for Typer {
    fn drop(&mut self) {
        let _x = xlock();
        // SAFETY: the display was opened by `open` and is closed once.
        unsafe {
            if let Ok(f) = self.x11.get::<unsafe extern "C" fn(Display) -> c_int>(b"XCloseDisplay\0") {
                f(self.dpy);
            }
        }
    }
}

/// libX11 is loaded (and told about threads) before anything else touches Xlib.
fn threads_first() {
    let _ = libx11();
}

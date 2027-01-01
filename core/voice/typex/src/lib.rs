//! Typing into other apps on X11 (docs/design/dictation.md, Typing into other
//! apps): the XTest extension, through libX11 and libXtst opened at run time
//! (no link, no crate for X), so a computer without them is only told so.
//! Only what `commonty_voice::typing::plan` returns is typed, and only
//! characters the keyboard has a key for: ASCII, the Return key. Anything
//! else is the clipboard's job (`typing::strategy`), never a guessed key.
pub mod clipboard;
pub mod hotkey;
mod front;
mod selected;
pub mod since;
use commonty_voice::typing::{while_still, Action};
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

/// For `since`: a computer without it only types no space between two texts
pub(crate) fn libxi() -> Result<&'static Library, Error> {
    static LIB: std::sync::OnceLock<Option<Library>> = std::sync::OnceLock::new();
    // SAFETY: as above.
    LIB.get_or_init(|| unsafe { Library::new("libXi.so.6").ok() }).as_ref().ok_or(Error::NoLibraries)
}

const SHIFT_L: c_ulong = 0xffe1;
const CONTROL_L: c_ulong = 0xffe3;
/// Shift, Control, Alt, Super and the level keys, in the state the server gives; not Caps Lock (2) and Num Lock (16)
const MODIFIERS: c_uint = 1 | 4 | 8 | 0x20 | 0x40 | 0x80;
const RETURN: c_ulong = 0xff0d;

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
    /// Ctrl, Alt, Shift or Super went down while it was typed: the rest is not
    KeysHeld,
    /// locked, or Dictation turned off, while it was typed: the rest is not
    Stopped,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NoLibraries => write!(f, "the X libraries are not on this computer"),
            Error::NoDisplay => write!(f, "there is no X display to type into"),
            Error::NoXTest => write!(f, "this X server has no XTest extension"),
            Error::NoKey(c) => write!(f, "no key types {c:?}"),
            Error::KeysHeld => write!(f, "Ctrl, Alt, Shift or Super was held down, so not all of it was typed"),
            Error::Stopped => write!(f, "Commonty was locked, or Dictation turned off, so not all of it was typed"),
        }
    }
}
impl std::error::Error for Error {}

/// The keys lent for the moment, and which symbol each holds
#[derive(Default)]
struct Lent {
    spare: Option<Vec<c_int>>,
    by_symbol: Vec<(c_ulong, c_int)>,
}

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

    /// Whether a modifier is down now, whoever holds it: a key typed then is a shortcut. Caps Lock and Num Lock are none. Yes, too,
    /// where the server does not say
    pub fn keys_held(&self) -> bool {
        let _x = xlock();
        self.mods_down()
    }

    fn mods_down(&self) -> bool {
        // SAFETY: the display is live; each call takes what its signature says.
        unsafe {
            type Window = c_ulong;
            let (Ok(root_of), Ok(ask)) = (
                self.x11.get::<unsafe extern "C" fn(Display) -> Window>(b"XDefaultRootWindow\0"),
                self.x11.get::<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int>(b"XQueryPointer\0"),
            ) else {
                return true;
            };
            let (mut r, mut child, mut a, mut b, mut c, mut d, mut mask) = (0, 0, 0, 0, 0, 0, 0);
            ask(self.dpy, root_of(self.dpy), &mut r, &mut child, &mut a, &mut b, &mut c, &mut d, &mut mask);
            mask & MODIFIERS != 0
        }
    }

    /// Presses a key or lets it go (the tests hold one down this way).
    pub fn hold(&mut self, keysym: c_ulong, down: bool) -> Result<(), Error> {
        let _x = xlock();
        let kc = self.keycode(keysym).map_err(|_| Error::NoKey('?'))?;
        self.fake(kc, down);
        self.flush();
        Ok(())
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

    /// The window with the input focus, or under the pointer where nothing is focused. Called with Xlib held
    fn front(&self) -> Option<c_ulong> {
        // SAFETY: the display is live; each call takes what its signature says.
        unsafe {
            type Window = c_ulong;
            let focus: Symbol<unsafe extern "C" fn(Display, *mut Window, *mut c_int) -> c_int> = self.x11.get(b"XGetInputFocus\0").ok()?;
            let mut win: Window = 0;
            let mut revert = 0;
            focus(self.dpy, &mut win, &mut revert);
            if win <= 1 {
                // PointerRoot or None
                let root_of: Symbol<unsafe extern "C" fn(Display, c_int) -> Window> = self.x11.get(b"XDefaultRootWindow\0").ok()?;
                let qp: Symbol<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int> = self.x11.get(b"XQueryPointer\0").ok()?;
                let (mut r, mut child, mut a, mut b, mut c, mut d, mut mask) = (0, 0, 0, 0, 0, 0, 0);
                qp(self.dpy, root_of(self.dpy, 0), &mut r, &mut child, &mut a, &mut b, &mut c, &mut d, &mut mask);
                win = child;
            }
            (win > 1).then_some(win)
        }
    }

    /// The name of the app that has the keyboard: the class of the window with the input
    /// focus (or under the pointer where nothing is focused, as with no window manager),
    /// looked for upward through its parents, as an app's own windows are inside a frame.
    /// Settings name apps by it ("KeePassXC"); the window's title is never read.
    pub fn active_app(&self) -> Option<String> {
        let _x = xlock();
        let mut win = self.front()?;
        // SAFETY: the display is live; each call takes what its signature says, and the strings
        // Xlib allocates are copied and freed with XFree.
        unsafe {
            type Window = c_ulong;
            let query_tree: Symbol<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut *mut Window, *mut c_uint) -> c_int> = self.x11.get(b"XQueryTree\0").ok()?;
            let class_hint: Symbol<unsafe extern "C" fn(Display, Window, *mut [*mut c_char; 2]) -> c_int> = self.x11.get(b"XGetClassHint\0").ok()?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> = self.x11.get(b"XFree\0").ok()?;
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

    /// The symbol a key has now on its first level (0: none): what the tests look at to see a lent key given back.
    pub fn symbol_of(&self, keycode: u32) -> u64 {
        let _x = xlock();
        self.level(keycode as c_uint, 0)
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

    fn key(&self, keysym: c_ulong, c: char, lent: &mut Lent) -> Result<(), Error> {
        // before every key, not once: the person's hands are on the keyboard
        if self.mods_down() {
            return Err(Error::KeysHeld);
        }
        let Ok(kc) = self.keycode(keysym) else { return self.remapped(keysym, c, lent) };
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

    /// The keys with no symbol at all, which a character may be lent to.
    fn spare_keys(&self) -> Vec<c_int> {
        // SAFETY: the display is live; each call takes what its signature says, and the table
        // Xlib allocates is freed with XFree.
        unsafe {
            let (Ok(range), Ok(table), Ok(free)) = (
                self.x11.get::<unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int>(b"XDisplayKeycodes\0"),
                self.x11.get::<unsafe extern "C" fn(Display, c_uint, c_int, *mut c_int) -> *mut c_ulong>(b"XGetKeyboardMapping\0"),
                self.x11.get::<unsafe extern "C" fn(*mut c_void) -> c_int>(b"XFree\0"),
            ) else {
                return Vec::new();
            };
            let (mut min, mut max) = (0, 0);
            range(self.dpy, &mut min, &mut max);
            let count = max - min + 1;
            let mut per = 0;
            let map = table(self.dpy, min as c_uint, count, &mut per);
            if map.is_null() || per <= 0 {
                return Vec::new();
            }
            let mut spare = Vec::new();
            for k in (0..count).rev() {
                let row = std::slice::from_raw_parts(map.add((k * per) as usize), per as usize);
                if row.iter().all(|s| *s == 0) {
                    spare.push(min + k);
                }
            }
            free(map as *mut c_void);
            spare
        }
    }

    fn set_key_symbol(&self, code: c_int, keysym: c_ulong) {
        // SAFETY: the display is live; one symbol for one key.
        unsafe {
            if let Ok(change) = self.x11.get::<unsafe extern "C" fn(Display, c_int, c_int, *mut c_ulong, c_int) -> c_int>(b"XChangeKeyboardMapping\0") {
                let mut sym = keysym;
                change(self.dpy, code, 1, &mut sym, 1);
            }
        }
        self.flush();
    }

    /// A character the layout has no key for: an unused key is lent its symbol, and stays so until the whole
    /// text is typed (programs look a key's symbol up when the press reaches them, so the mapping must still be
    /// there), each new character on a key of its own while there are spare ones. Any Unicode can be typed.
    fn remapped(&self, keysym: c_ulong, c: char, lent: &mut Lent) -> Result<(), Error> {
        if lent.spare.is_none() {
            lent.spare = Some(self.spare_keys());
        }
        let spare = lent.spare.as_ref().expect("just set");
        if spare.is_empty() {
            return Err(Error::NoKey(c));
        }
        let code = match lent.by_symbol.iter().find(|(s, _)| *s == keysym) {
            Some((_, code)) => *code,
            None => {
                // a spare key that took the symbol (read back), the next if one would not
                let mut chosen = None;
                for k in 0..spare.len() {
                    let code = spare[(lent.by_symbol.len() + k) % spare.len()];
                    self.set_key_symbol(code, keysym);
                    if self.level(code as c_uint, 0) == keysym {
                        chosen = Some(code);
                        break;
                    }
                    self.set_key_symbol(code, 0);
                }
                let Some(code) = chosen else { return Err(Error::NoKey(c)) };
                lent.by_symbol.retain(|(_, k)| *k != code);
                lent.by_symbol.push((keysym, code));
                // the programs hear of the new mapping before the key comes (they read a key's symbol when
                // its press reaches them, so a press that outruns the news is heard as no symbol)
                std::thread::sleep(std::time::Duration::from_millis(40));
                code
            }
        };
        self.fake(code as c_uint, true);
        self.fake(code as c_uint, false);
        self.flush();
        Ok(())
    }

    fn give_back(&self, lent: &mut Lent) {
        if lent.by_symbol.is_empty() {
            return;
        }
        // the last presses are heard before their keys lose their symbols
        std::thread::sleep(std::time::Duration::from_millis(200));
        for (_, code) in lent.by_symbol.drain(..) {
            self.set_key_symbol(code, 0);
        }
    }

    /// Types what a plan says, or says which character it cannot and types nothing of the rest
    /// (what came before stays typed: the plan is chunked so the caller can check focus between).
    /// `still` is asked before each key, and its no ends it there.
    pub fn type_plan(&mut self, plan: &[Action], still: &dyn Fn() -> bool) -> Result<(), Error> {
        let _x = xlock();
        // no control character is ever pressed as a key
        for a in plan {
            if let Action::Text(t) = a {
                if let Some(c) = t.chars().find(|c| c.is_control()) {
                    return Err(Error::NoKey(c));
                }
            }
        }
        let mut lent = Lent::default();
        let result = self.type_all(plan, still, &mut lent);
        self.give_back(&mut lent);
        result
    }

    fn type_all(&self, plan: &[Action], still: &dyn Fn() -> bool, lent: &mut Lent) -> Result<(), Error> {
        // Latin-1 characters are their own keysyms, the rest 0x01000000 and their code point
        let sym = |c: char| if (c as u32) < 0x100 { c as c_ulong } else { 0x0100_0000 + c as c_ulong };
        let keys = plan.iter().flat_map(|a| match a {
            Action::Return => vec![(RETURN, '\n')],
            Action::Text(t) => t.chars().map(|c| (sym(c), c)).collect(),
        });
        let typed = while_still(keys, still, Error::Stopped, |(keysym, c)| self.key(keysym, c, lent));
        self.flush();
        typed
    }
}

impl Typer {
    /// Pastes the text where the keyboard is, in one go (`clipboard`). An error: nothing was written.
    pub fn paste(&mut self, display: Option<&str>, text: &str) -> Result<(), String> {
        clipboard::paste(display, text, &mut || {
            if self.keys_held() {
                return Err(Error::KeysHeld.to_string());
            }
            self.chord(&[CONTROL_L], b'v' as c_ulong, std::time::Duration::from_millis(20)).map_err(|_| "Your keyboard's layout has no V, which pasting needs, so nothing was written".into())
        })
    }
}

impl Typer {
    fn close(&mut self) {
        let dpy = std::mem::replace(&mut self.dpy, std::ptr::null_mut());
        if dpy.is_null() {
            return;
        }
        let _x = xlock();
        // SAFETY: the display was opened by `open` and is closed once.
        unsafe {
            if let Ok(f) = self.x11.get::<unsafe extern "C" fn(Display) -> c_int>(b"XCloseDisplay\0") {
                f(dpy);
            }
        }
    }
}

impl Drop for Typer {
    fn drop(&mut self) {
        self.close();
    }
}

/// libX11 is loaded (and told about threads) before anything else touches Xlib.
fn threads_first() {
    let _ = libx11();
}

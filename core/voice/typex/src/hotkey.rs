//! The global hotkey on X11 (docs/design/dictation.md, The global hotkey):
//! `XGrabKey` on the root window, so the one chord is taken whichever app has
//! the focus, and its press and release both come here (hold to talk needs
//! the release). Nothing else on the keyboard is read or kept: the server
//! sends this program that chord only. libX11 is opened at run time.
use libloading::{Library, Symbol};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::time::{Duration, Instant};

type Display = *mut c_void;

const SHIFT: c_uint = 1;
const LOCK: c_uint = 2;
const CONTROL: c_uint = 4;
const ALT: c_uint = 8;
const NUM: c_uint = 0x10;
const SUPER: c_uint = 0x40;

const KEY_PRESS: c_int = 2;
const KEY_RELEASE: c_int = 3;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub struct Chord {
    pub mods: c_uint,
    pub keysym: c_ulong,
}

/// "Ctrl+Alt+Space", "Super+F9", "Ctrl+Shift+d": modifiers then one key.
/// Needs at least one modifier, so a bare letter can never take the keyboard.
pub fn parse(s: &str) -> Option<Chord> {
    let parts: Vec<&str> = s.split('+').map(str::trim).collect();
    let (key, mods) = parts.split_last()?;
    let mut m = 0;
    for p in mods {
        m |= match p.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => CONTROL,
            "alt" => ALT,
            "shift" => SHIFT,
            "super" | "win" | "meta" => SUPER,
            _ => return None,
        };
    }
    if m == 0 {
        return None;
    }
    let k = key.to_ascii_lowercase();
    let keysym = match k.as_str() {
        "space" => 0x20,
        "return" | "enter" => 0xff0d,
        "tab" => 0xff09,
        s if s.len() == 1 && s.as_bytes()[0].is_ascii_alphanumeric() => s.as_bytes()[0] as c_ulong,
        s if s.starts_with('f') && s[1..].parse::<u32>().is_ok_and(|n| (1..=12).contains(&n)) => 0xffbe + s[1..].parse::<c_ulong>().ok()? - 1,
        _ => return None,
    };
    Some(Chord { mods: m, keysym })
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Edge {
    Down,
    Up,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NoLibraries,
    NoDisplay,
    /// not a chord with a modifier and a key
    NotAChord,
    /// another program holds the chord
    Taken,
}

pub struct Hotkey {
    x11: &'static Library,
    dpy: Display,
    kc: c_uint,
    mods: c_uint,
    root: c_ulong,
    down: bool,
}

unsafe impl Send for Hotkey {}

impl Hotkey {
    pub fn grab(display: Option<&str>, chord: &str) -> Result<Hotkey, Error> {
        let c = parse(chord).ok_or(Error::NotAChord)?;
        let x11 = crate::libx11().map_err(|_| Error::NoLibraries)?;
        let _x = crate::xlock();
        let name = display.map(|d| std::ffi::CString::new(d).map_err(|_| Error::NoDisplay)).transpose()?;
        // SAFETY: each call is made with a live display and the arguments its signature takes.
        unsafe {
            let open: Symbol<unsafe extern "C" fn(*const c_char) -> Display> = x11.get(b"XOpenDisplay\0").map_err(|_| Error::NoLibraries)?;
            let dpy = open(name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()));
            if dpy.is_null() {
                return Err(Error::NoDisplay);
            }
            let tokc: Symbol<unsafe extern "C" fn(Display, c_ulong) -> c_uint> = x11.get(b"XKeysymToKeycode\0").map_err(|_| Error::NoLibraries)?;
            let kc = tokc(dpy, c.keysym);
            let root_of: Symbol<unsafe extern "C" fn(Display, c_int) -> c_ulong> = x11.get(b"XDefaultRootWindow\0").map_err(|_| Error::NoLibraries)?;
            let root = root_of(dpy, 0);
            let detect: Symbol<unsafe extern "C" fn(Display, c_int, *mut c_int) -> c_int> = x11.get(b"XkbSetDetectableAutoRepeat\0").map_err(|_| Error::NoLibraries)?;
            let mut supported = 0;
            // a held key sends one press and one release, not a stream of both
            detect(dpy, 1, &mut supported);
            let grab: Symbol<unsafe extern "C" fn(Display, c_int, c_uint, c_ulong, c_int, c_int, c_int) -> c_int> = x11.get(b"XGrabKey\0").map_err(|_| Error::NoLibraries)?;
            let sync: Symbol<unsafe extern "C" fn(Display, c_int) -> c_int> = x11.get(b"XSync\0").map_err(|_| Error::NoLibraries)?;
            if kc == 0 {
                return Err(Error::NotAChord);
            }
            // with and without Caps Lock and Num Lock, which are part of the state
            for extra in [0, LOCK, NUM, LOCK | NUM] {
                grab(dpy, kc as c_int, c.mods | extra, root, 0, 1, 1);
            }
            sync(dpy, 0);
            Ok(Hotkey { x11, dpy, kc, mods: c.mods, root, down: false })
        }
    }

    /// The next press or release of the chord, or None after `wait`.
    pub fn next(&mut self, wait: Duration) -> Option<Edge> {
        let end = Instant::now() + wait;
        loop {
            // one event, read while holding Xlib alone; the lock is let go before any sleep
            let ev = self.poll();
            match ev {
                Some((ty, state, keycode)) => {
                    let relevant = state & (SHIFT | CONTROL | ALT | SUPER);
                    if keycode == self.kc && (ty == KEY_PRESS || ty == KEY_RELEASE) {
                        if ty == KEY_PRESS && relevant == self.mods && !self.down {
                            self.down = true;
                            return Some(Edge::Down);
                        }
                        // the release ends it even if a modifier was let go first
                        if ty == KEY_RELEASE && self.down {
                            self.down = false;
                            return Some(Edge::Up);
                        }
                    }
                }
                None => {
                    if Instant::now() >= end {
                        return None;
                    }
                    std::thread::sleep(Duration::from_millis(5));
                }
            }
        }
    }

    /// The next event waiting, as (type, state, keycode).
    fn poll(&self) -> Option<(c_int, c_uint, c_uint)> {
        let _x = crate::xlock();
        // SAFETY: the display is live; an XEvent is 24 longs, read as the key event's fields at their fixed places.
        unsafe {
            let pending: Symbol<unsafe extern "C" fn(Display) -> c_int> = self.x11.get(b"XPending\0").ok()?;
            if pending(self.dpy) <= 0 {
                return None;
            }
            let next: Symbol<unsafe extern "C" fn(Display, *mut [c_long; 24]) -> c_int> = self.x11.get(b"XNextEvent\0").ok()?;
            let mut ev = [0 as c_long; 24];
            next(self.dpy, &mut ev);
            let base = ev.as_ptr() as *const u8;
            Some((*(base as *const c_int), *(base.add(80) as *const c_uint), *(base.add(84) as *const c_uint)))
        }
    }
}

/// The next press or release of any of these, by its place among them, or None after `wait`.
pub fn next_of(keys: &mut [&mut Hotkey], wait: Duration) -> Option<(usize, Edge)> {
    let end = Instant::now() + wait;
    loop {
        for (i, k) in keys.iter_mut().enumerate() {
            if let Some(e) = k.next(Duration::ZERO) {
                return Some((i, e));
            }
        }
        if Instant::now() >= end {
            return None;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

impl Drop for Hotkey {
    fn drop(&mut self) {
        let _x = crate::xlock();
        // SAFETY: the display is live until closed here, once.
        unsafe {
            if let Ok(ungrab) = self.x11.get::<unsafe extern "C" fn(Display, c_int, c_uint, c_ulong) -> c_int>(b"XUngrabKey\0") {
                for extra in [0, LOCK, NUM, LOCK | NUM] {
                    ungrab(self.dpy, self.kc as c_int, self.mods | extra, self.root);
                }
            }
            if let Ok(close) = self.x11.get::<unsafe extern "C" fn(Display) -> c_int>(b"XCloseDisplay\0") {
                close(self.dpy);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chords_parse_and_a_bare_key_never_does() {
        assert_eq!(parse("Ctrl+Alt+Space"), Some(Chord { mods: CONTROL | ALT, keysym: 0x20 }));
        assert_eq!(parse("super+F9"), Some(Chord { mods: SUPER, keysym: 0xffc6 }));
        assert_eq!(parse("Ctrl+Shift+d"), Some(Chord { mods: CONTROL | SHIFT, keysym: b'd' as c_ulong }));
        for bad in ["", "a", "Space", "F9", "Ctrl", "Ctrl+", "Ctrl+Alt", "Hyper+a", "Ctrl+F13", "Ctrl+Space+a", "Ctrl+é"] {
            assert_eq!(parse(bad), None, "{bad:?}");
        }
    }
}

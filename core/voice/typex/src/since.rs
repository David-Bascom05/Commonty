//! Whether the text typed last still stands right before the cursor (docs/design/dictation.md, Typing into other apps): the same
//! window has the keyboard, and since then no key was pressed but the shortcut, no button and no finger. The server is asked to say so
//! (XInput 2's raw events, through libXi opened at run time), from the end of one text to the first such press: which key it was is
//! compared to the shortcut's and forgotten. Where it does not say, the answer is no.
use crate::hotkey::{parse, Chord};
use crate::{libx11, libxi, xlock, Display, Typer};
use libloading::Symbol;
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void};

const GENERIC: c_int = 35;
const KEY_DOWN: c_int = 13;
const KEY_UP: c_int = 14;
const BUTTON_DOWN: c_int = 15;
const TOUCH: c_int = 22;
const MASTERS: c_int = 1;
const BACKSPACE: c_ulong = 0xff08;

pub struct Since {
    x: Typer,
    window: c_ulong,
    opcode: c_int,
    seen: Seen,
}

// used by one thread at a time (`&mut self`); the display is this struct's alone
unsafe impl Send for Since {}

#[repr(C)]
struct Mask {
    device: c_int,
    len: c_int,
    bits: *const u8,
}

/// XGenericEventCookie
#[repr(C)]
struct Cookie {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    dpy: Display,
    extension: c_int,
    event: c_int,
    cookie: c_uint,
    data: *mut Raw,
}

/// The beginning of XIRawEvent
#[repr(C)]
struct Raw {
    kind: c_int,
    serial: c_ulong,
    sent: c_int,
    dpy: Display,
    extension: c_int,
    event: c_int,
    time: c_ulong,
    device: c_int,
    source: c_int,
    detail: c_int,
}

impl Since {
    /// From now on. None: this server does not say, or no window has the keyboard.
    pub fn now(display: Option<&str>, chord: &str) -> Option<Since> {
        let chord = parse(chord)?;
        let x = Typer::open(display).ok()?;
        let _x = xlock();
        let (x11, xi) = (libx11().ok()?, libxi().ok()?);
        // SAFETY: the display is live; each call takes what its signature says, and the mask outlives the call.
        let opcode = unsafe {
            let ask: Symbol<unsafe extern "C" fn(Display, *const c_char, *mut c_int, *mut c_int, *mut c_int) -> c_int> = x11.get(b"XQueryExtension\0").ok()?;
            let (mut opcode, mut a, mut b) = (0, 0, 0);
            if ask(x.dpy, c"XInputExtension".as_ptr(), &mut opcode, &mut a, &mut b) == 0 {
                return None;
            }
            // from 2.1 on they come also while another program has the keyboard, as our own shortcut does; from 2.2 on touches
            let version: Symbol<unsafe extern "C" fn(Display, *mut c_int, *mut c_int) -> c_int> = xi.get(b"XIQueryVersion\0").ok()?;
            let (mut major, mut minor) = (2, 2);
            if version(x.dpy, &mut major, &mut minor) != 0 || (major, minor) < (2, 2) {
                return None;
            }
            let root_of: Symbol<unsafe extern "C" fn(Display) -> c_ulong> = x11.get(b"XDefaultRootWindow\0").ok()?;
            let select: Symbol<unsafe extern "C" fn(Display, c_ulong, *const Mask, c_int) -> c_int> = xi.get(b"XISelectEvents\0").ok()?;
            let mut bits = [0u8; 4];
            for e in [KEY_DOWN, KEY_UP, BUTTON_DOWN, TOUCH] {
                bits[e as usize / 8] |= 1 << (e % 8);
            }
            if select(x.dpy, root_of(x.dpy), &Mask { device: MASTERS, len: bits.len() as c_int, bits: bits.as_ptr() }, 1) != 0 {
                return None;
            }
            opcode
        };
        x.flush();
        let window = x.front()?;
        drop(_x);
        Some(Since { x, window, opcode, seen: Seen::new(chord) })
    }

    /// Whether nothing was pressed since, and the same window has the keyboard. Once no, it is no for good, and nothing is heard any
    /// more: it can be dropped. Asked now and then, so that what the server says does not pile up.
    pub fn untouched(&mut self) -> bool {
        self.hear(false)
    }

    /// The same while the text is taken away again letter by letter: our own Backspaces are no press.
    pub fn same_place(&mut self) -> bool {
        self.hear(true)
    }

    fn hear(&mut self, rubbing: bool) -> bool {
        let _x = xlock();
        self.x.flush();
        while let Some((event, keysym)) = self.next() {
            if !(rubbing && matches!(event, KEY_DOWN | KEY_UP) && keysym == BACKSPACE) {
                self.seen.hear(event, keysym);
            }
        }
        !self.seen.touched && self.x.front() == Some(self.window)
    }

    /// The next event waiting: what it is, and the symbol of its key
    fn next(&self) -> Option<(c_int, c_ulong)> {
        // SAFETY: the display is live; an XEvent is 24 longs, whose beginning is a Cookie where its type says so. Its data is read only
        // between XGetEventData and XFreeEventData.
        unsafe {
            let x11 = self.x.x11;
            let pending: Symbol<unsafe extern "C" fn(Display) -> c_int> = x11.get(b"XPending\0").ok()?;
            let next: Symbol<unsafe extern "C" fn(Display, *mut [c_long; 24]) -> c_int> = x11.get(b"XNextEvent\0").ok()?;
            let get: Symbol<unsafe extern "C" fn(Display, *mut c_void) -> c_int> = x11.get(b"XGetEventData\0").ok()?;
            let free: Symbol<unsafe extern "C" fn(Display, *mut c_void)> = x11.get(b"XFreeEventData\0").ok()?;
            while pending(self.x.dpy) > 0 {
                let mut ev = [0 as c_long; 24];
                next(self.x.dpy, &mut ev);
                let at = ev.as_mut_ptr() as *mut Cookie;
                if (*at).kind != GENERIC || (*at).extension != self.opcode || get(self.x.dpy, at as *mut c_void) == 0 {
                    continue;
                }
                let (event, detail) = ((*at).event, (*(*at).data).detail);
                free(self.x.dpy, at as *mut c_void);
                let keysym = if matches!(event, KEY_DOWN | KEY_UP) { self.x.level(detail as c_uint, 0) } else { 0 };
                return Some((event, keysym));
            }
            None
        }
    }
}

/// What was pressed, without which
struct Seen {
    chord: Chord,
    mods: c_uint,
    /// Ctrl, Alt, Shift or Super went down and nothing with it: let go now, it opens a menu in some apps
    alone: bool,
    /// the shortcut's key is down: it repeats
    down: bool,
    touched: bool,
}

/// As in the state the server gives
fn modifier(keysym: c_ulong) -> Option<c_uint> {
    Some(match keysym {
        0xffe1 | 0xffe2 => 1,
        0xffe3 | 0xffe4 => 4,
        0xffe7..=0xffea => 8,
        0xffeb | 0xffec => 0x40,
        _ => return None,
    })
}

impl Seen {
    fn new(chord: Chord) -> Seen {
        Seen { chord, mods: 0, alone: false, down: false, touched: false }
    }

    fn hear(&mut self, event: c_int, keysym: c_ulong) {
        match (event, modifier(keysym)) {
            (KEY_DOWN, Some(m)) => {
                self.alone = true;
                self.mods |= m;
            }
            (KEY_UP, Some(m)) => {
                self.touched |= self.alone;
                self.mods &= !m;
            }
            (KEY_DOWN, None) if keysym == self.chord.keysym && (self.down || self.mods == self.chord.mods) => (self.down, self.alone) = (true, false),
            (KEY_UP, None) => self.down &= keysym != self.chord.keysym,
            _ => self.touched = true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CTRL: c_ulong = 0xffe3;
    const ALT: c_ulong = 0xffe9;

    fn touched(events: &[(c_int, c_ulong)]) -> bool {
        let mut s = Seen::new(parse("Ctrl+Alt+Space").unwrap());
        for (e, k) in events {
            s.hear(*e, *k);
        }
        s.touched
    }

    #[test]
    fn the_shortcut_alone_is_no_press() {
        let held = [(KEY_DOWN, CTRL), (KEY_DOWN, ALT), (KEY_DOWN, 0x20), (KEY_DOWN, 0x20)];
        assert!(!touched(&held));
        // let go in any order, and it repeats until it is
        assert!(!touched(&[&held[..], &[(KEY_UP, ALT), (KEY_DOWN, 0x20), (KEY_UP, 0x20), (KEY_UP, CTRL)]].concat()));
        // twice, as it is tapped
        assert!(!touched(&[&held[..], &[(KEY_UP, 0x20), (KEY_DOWN, 0x20), (KEY_UP, 0x20), (KEY_UP, CTRL), (KEY_UP, ALT)]].concat()));
    }

    #[test]
    fn all_else_is() {
        for e in [&[(KEY_DOWN, 0x20)][..], &[(KEY_DOWN, CTRL), (KEY_DOWN, 0x20)], &[(KEY_DOWN, 0x61)], &[(KEY_DOWN, ALT), (KEY_UP, ALT)], &[(BUTTON_DOWN, 0)], &[(TOUCH, 0)]] {
            assert!(touched(e), "{e:?}");
        }
    }
}

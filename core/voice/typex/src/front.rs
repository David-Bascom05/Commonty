//! The window with the keyboard, for coming back to it: a text taken from it is written over there after the person has read the answer
//! in Commonty's own window. The window manager is asked (EWMH, `_NET_ACTIVE_WINDOW`), as a taskbar asks it. Nothing here names another
//! program's window to the X server, which may be gone by then: that would end this program.
use crate::{xlock, Display, Error, Typer};
use libloading::Symbol;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_ulong, c_void};
use std::time::{Duration, Instant};

const XA_WINDOW: c_ulong = 33;
const CLIENT_MESSAGE: c_long = 33;
/// SubstructureNotify and SubstructureRedirect: what is sent to the root this way, the window manager gets
const TO_THE_MANAGER: c_long = (1 << 19) | (1 << 20);
/// "from a pager": the person asked for it
const ASKED: c_long = 2;
const SHIFT_L: c_ulong = 0xffe1;
const BACKSPACE: c_ulong = 0xff08;
const LEFT: c_ulong = 0xff51;
const RIGHT: c_ulong = 0xff53;

impl Typer {
    /// The window in front, as the window manager says; None without one that does.
    pub fn window(&self) -> Option<u64> {
        let _x = xlock();
        // SAFETY: the display is live, and each pointer is to a value of this function's; what Xlib allocates is read and freed.
        unsafe {
            let (root, active) = self.root_and_active()?;
            #[allow(clippy::type_complexity)]
            let property: Symbol<unsafe extern "C" fn(Display, c_ulong, c_ulong, c_long, c_long, c_int, c_ulong, *mut c_ulong, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int> = self.x11.get(b"XGetWindowProperty\0").ok()?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> = self.x11.get(b"XFree\0").ok()?;
            let (mut kind, mut format, mut n, mut more, mut data) = (0, 0, 0, 0, std::ptr::null_mut());
            property(self.dpy, root, active, 0, 1, 0, XA_WINDOW, &mut kind, &mut format, &mut n, &mut more, &mut data);
            if data.is_null() {
                return None;
            }
            // Xlib gives 32 bits as a long each
            let w = (format == 32 && n == 1).then(|| *(data as *const c_ulong));
            free(data as *mut c_void);
            w.filter(|w| *w != 0)
        }
    }

    /// Asks for that window in front, and waits for it: whether it is.
    pub fn go_to(&mut self, window: u64, wait: Duration) -> bool {
        let end = Instant::now() + wait;
        if self.ask_for(window).is_none() {
            return false;
        }
        while self.window() != Some(window) {
            if Instant::now() > end {
                return false;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        // in front is not yet the keyboard's: the manager gives that a moment later, and the app its field
        std::thread::sleep(Duration::from_millis(120));
        self.window() == Some(window)
    }

    fn ask_for(&self, window: u64) -> Option<()> {
        let _x = xlock();
        // SAFETY: an XEvent is 24 longs, of which this fills XClientMessageEvent's: type, serial, send_event, display, window, message,
        // format and the data. It goes to the root window; the one it is about is only a number in it.
        unsafe {
            let (root, active) = self.root_and_active()?;
            let send: Symbol<unsafe extern "C" fn(Display, c_ulong, c_int, c_long, *mut [c_long; 24]) -> c_int> = self.x11.get(b"XSendEvent\0").ok()?;
            let mut event = [0 as c_long; 24];
            event[0] = CLIENT_MESSAGE;
            event[4] = window as c_long;
            event[5] = active as c_long;
            event[6] = 32;
            event[7] = ASKED;
            send(self.dpy, root, 0, TO_THE_MANAGER, &mut event);
        }
        self.flush();
        Some(())
    }

    // SAFETY of the caller: Xlib is held (`xlock`)
    unsafe fn root_and_active(&self) -> Option<(c_ulong, c_ulong)> {
        // SAFETY: the display is live, the name ends in a zero.
        unsafe {
            let default_root: Symbol<unsafe extern "C" fn(Display) -> c_ulong> = self.x11.get(b"XDefaultRootWindow\0").ok()?;
            let atom: Symbol<unsafe extern "C" fn(Display, *const c_char, c_int) -> c_ulong> = self.x11.get(b"XInternAtom\0").ok()?;
            Some((default_root(self.dpy), atom(self.dpy, c"_NET_ACTIVE_WINDOW".as_ptr(), 0)))
        }
    }

    /// Selects `n` characters back from the cursor, by Shift and the left arrow. `still` is asked before each.
    pub fn select_back(&mut self, n: usize, still: &dyn Fn() -> bool) -> Result<(), Error> {
        self.hold(SHIFT_L, true)?;
        let done = (0..n).try_for_each(|_| if still() { self.chord(&[], LEFT, Duration::ZERO) } else { Err(Error::Stopped) });
        self.hold(SHIFT_L, false)?;
        done
    }

    /// Takes `n` characters before the cursor away. `still` is asked before each.
    pub fn rub_out(&mut self, n: usize, still: &dyn Fn() -> bool) -> Result<(), Error> {
        (0..n).try_for_each(|_| if still() { self.chord(&[], BACKSPACE, Duration::ZERO) } else { Err(Error::Stopped) })
    }

    /// The cursor to the end of what is selected.
    pub fn to_the_end(&mut self) -> Result<(), Error> {
        self.chord(&[], RIGHT, Duration::ZERO)
    }
}

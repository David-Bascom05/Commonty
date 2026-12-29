//! The text selected in the app that has the keyboard. X keeps it apart from the clipboard, as what the middle mouse button pastes
//! (`PRIMARY`), so nothing is pressed and the clipboard is not touched. A password field gives nothing there.
use crate::{xlock, Display, Error, Typer};
use commonty_voice::select::{self, Unread};
use libloading::Symbol;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void};
use std::time::{Duration, Instant};

type Window = c_ulong;
type Atom = c_ulong;

const PRIMARY: Atom = 1;
const SELECTION_NOTIFY: c_int = 31;
/// How long the app has to answer
const ANSWER: Duration = Duration::from_millis(700);

/// The beginning of Xlib's `Display`, which its own macros read (Xlib.h, `_XPrivDisplay`): every client's windows have numbers that
/// begin with what is its own.
#[repr(C)]
struct Beginning {
    ext_data: *mut c_void,
    private1: *mut c_void,
    fd: c_int,
    private2: c_int,
    version: [c_int; 2],
    vendor: *mut c_char,
    base: c_ulong,
    mask: c_ulong,
}

impl Typer {
    /// The text that is selected in the app that has the keyboard.
    pub fn selected(&self) -> Result<String, Unread> {
        let library = |e: libloading::Error| Unread::Failed(e.to_string());
        let _x = xlock();
        // SAFETY: the display is live; each call takes what its signature says; the window is this function's own and destroyed; what
        // Xlib allocates is copied and freed with XFree. No call names another program's window, which may be gone by then.
        unsafe {
            let default_root: Symbol<unsafe extern "C" fn(Display) -> Window> = self.x11.get(b"XDefaultRootWindow\0").map_err(library)?;
            let simple: Symbol<unsafe extern "C" fn(Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window> = self.x11.get(b"XCreateSimpleWindow\0").map_err(library)?;
            let destroy: Symbol<unsafe extern "C" fn(Display, Window) -> c_int> = self.x11.get(b"XDestroyWindow\0").map_err(library)?;
            let focus: Symbol<unsafe extern "C" fn(Display, *mut Window, *mut c_int) -> c_int> = self.x11.get(b"XGetInputFocus\0").map_err(library)?;
            let owner: Symbol<unsafe extern "C" fn(Display, Atom) -> Window> = self.x11.get(b"XGetSelectionOwner\0").map_err(library)?;
            let atom: Symbol<unsafe extern "C" fn(Display, *const c_char, c_int) -> Atom> = self.x11.get(b"XInternAtom\0").map_err(library)?;
            let convert: Symbol<unsafe extern "C" fn(Display, Atom, Atom, Atom, Window, c_ulong) -> c_int> = self.x11.get(b"XConvertSelection\0").map_err(library)?;
            let typed: Symbol<unsafe extern "C" fn(Display, Window, c_int, *mut [c_long; 24]) -> c_int> = self.x11.get(b"XCheckTypedWindowEvent\0").map_err(library)?;
            #[allow(clippy::type_complexity)]
            let property: Symbol<unsafe extern "C" fn(Display, Window, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int> = self.x11.get(b"XGetWindowProperty\0").map_err(library)?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> = self.x11.get(b"XFree\0").map_err(library)?;

            let mine = simple(self.dpy, default_root(self.dpy), -9, -9, 1, 1, 0, 0, 0);
            let said = (|| {
                let (base, mask) = { let d = &*(self.dpy as *const Beginning); (d.base, d.mask) };
                if mask == 0 || !(mask + 1).is_power_of_two() || mine & !mask != base {
                    return Err(Unread::Failed("this X library is not one we know".into()));
                }
                let has = owner(self.dpy, PRIMARY);
                if has == 0 {
                    return Err(Unread::Nothing);
                }
                let (mut front, mut revert) = (0, 0);
                focus(self.dpy, &mut front, &mut revert);
                if front <= 1 {
                    front = self.under_the_pointer().map_err(|e: Error| Unread::Failed(e.to_string()))?;
                }
                // the last text selected anywhere stays until another is: only the app's in front is meant. (In GNOME on Wayland both
                // are the desktop's, for every app that is not an X one)
                if front <= 1 || (has ^ front) & !mask != 0 {
                    return Err(Unread::Nothing);
                }
                let (utf8, into) = (atom(self.dpy, c"UTF8_STRING".as_ptr(), 0), atom(self.dpy, c"COMMONTY_SELECTED".as_ptr(), 0));
                convert(self.dpy, PRIMARY, utf8, into, mine, 0);
                self.flush();
                let end = Instant::now() + ANSWER;
                let mut event = [0 as c_long; 24];
                while typed(self.dpy, mine, SELECTION_NOTIFY, &mut event) == 0 {
                    if Instant::now() > end {
                        return Err(Unread::Silent);
                    }
                    std::thread::sleep(Duration::from_millis(2));
                }
                // XSelectionEvent's property; none: it has no text
                if event[7] == 0 {
                    return Err(Unread::Nothing);
                }
                let (mut kind, mut format, mut n, mut more, mut data) = (0, 0, 0, 0, std::ptr::null_mut());
                // four bytes a character at the most, counted in fours
                property(self.dpy, mine, into, 0, select::MOST as c_long + 1, 1, 0, &mut kind, &mut format, &mut n, &mut more, &mut data);
                let bytes = if data.is_null() { vec![] } else { std::slice::from_raw_parts(data, if format == 8 { n as usize } else { 0 }).to_vec() };
                if !data.is_null() {
                    free(data as *mut c_void);
                }
                // what is long comes in parts, under another name
                if more > 0 || kind == atom(self.dpy, c"INCR".as_ptr(), 0) {
                    return Err(Unread::TooLong);
                }
                select::text(String::from_utf8(bytes).map_err(|_| Unread::Failed("it is not text".into()))?)
            })();
            destroy(self.dpy, mine);
            self.flush();
            said
        }
    }

    // the window under the pointer has the keyboard where nothing is focused, as with no window manager
    unsafe fn under_the_pointer(&self) -> Result<Window, Error> {
        // SAFETY: the display is live, and each pointer is to a value of this function's
        unsafe {
            let default_root: Symbol<unsafe extern "C" fn(Display) -> Window> = self.x11.get(b"XDefaultRootWindow\0").map_err(|_| Error::NoLibraries)?;
            #[allow(clippy::type_complexity)]
            let pointer: Symbol<unsafe extern "C" fn(Display, Window, *mut Window, *mut Window, *mut c_int, *mut c_int, *mut c_int, *mut c_int, *mut c_uint) -> c_int> = self.x11.get(b"XQueryPointer\0").map_err(|_| Error::NoLibraries)?;
            let (mut r, mut child, mut a, mut b, mut c, mut d, mut mask) = (0, 0, 0, 0, 0, 0, 0);
            pointer(self.dpy, default_root(self.dpy), &mut r, &mut child, &mut a, &mut b, &mut c, &mut d, &mut mask);
            Ok(child)
        }
    }
}

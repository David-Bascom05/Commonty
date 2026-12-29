//! Pasting a text in one go (docs/design/dictation.md, Commands on selected text): where it is not known whether the place takes text, a
//! letter typed could be a shortcut there (archive, delete); Ctrl+V into a text that can only be read does nothing. What was on the
//! clipboard, in every form it was there, is put back after. In GNOME on Wayland the desktop hands X's clipboard to every app, and back.
use crate::{libx11, xlock, Display, Typer};
use commonty_voice::select::{LARGE, UNREAD, UNTAKEN};
use libloading::Symbol;
use std::ffi::{c_char, c_int, c_long, c_uchar, c_uint, c_ulong, c_void, CString};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

type Atom = c_ulong;
type Window = c_ulong;
type Event = [c_long; 24];

const ATOM: Atom = 4;
const CLEAR: c_int = 29;
const REQUEST: c_int = 30;
const NOTIFY: c_int = 31;
/// How long an app has to answer
const ANSWER: Duration = Duration::from_millis(700);
/// How long an app has to ask for the text once Ctrl+V was pressed. One that is slower gets what the person had copied, and `UNTAKEN` says so
const ASKS: Duration = Duration::from_secs(3);
/// No more questions for so long: it has what it wanted
const QUIET: Duration = Duration::from_millis(150);
/// What is larger comes and goes in parts, which this does not do
const MOST: usize = 250_000;
/// What a clipboard says of itself, or by a number that is only good there
const NOT_KEPT: &[&str] = &["TARGETS", "TIMESTAMP", "MULTIPLE", "SAVE_TARGETS", "DELETE", "INSERT_SELECTION", "INSERT_PROPERTY", "PIXMAP", "BITMAP", "DRAWABLE", "COLORMAP"];

/// One form of what is on the clipboard
struct Item {
    form: Atom,
    kind: Atom,
    format: c_int,
    data: Vec<u8>,
}

/// The displays that answer other programs' windows, which may be gone by then: that is an error, and Xlib's own answer to one is to
/// end the program
static ANSWERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
type OnError = unsafe extern "C" fn(Display, *mut c_void) -> c_int;
static BEFORE: OnceLock<Option<OnError>> = OnceLock::new();
type OnEnd = unsafe extern "C" fn(Display) -> c_int;
static BEFORE_END: OnceLock<Option<OnEnd>> = OnceLock::new();

unsafe extern "C" fn on_error(dpy: Display, event: *mut c_void) -> c_int {
    if ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).contains(&(dpy as usize)) {
        return 0;
    }
    match BEFORE.get().copied().flatten() {
        // SAFETY: what Xlib had, given what Xlib gave
        Some(f) => unsafe { f(dpy, event) },
        None => 0,
    }
}

/// The X server is gone. In GNOME on Wayland that is not the end of the session, and Xlib would end the program: after this its calls
/// fail, and what was held is let go. Asked twice: first for the whole program, then for the display
unsafe extern "C" fn on_end(dpy: Display) -> c_int {
    if ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).contains(&(dpy as usize)) {
        return 0;
    }
    match BEFORE_END.get().copied().flatten() {
        // SAFETY: what Xlib had, given what Xlib gave
        Some(f) => unsafe { f(dpy) },
        None => 0,
    }
}

unsafe extern "C" fn on_gone(_: Display, _: *mut c_void) {}

struct Clip {
    x: Typer,
    mine: Window,
    clipboard: Atom,
    targets: Atom,
}

impl Drop for Clip {
    fn drop(&mut self) {
        let dpy = self.x.dpy as usize;
        self.x.flush();
        self.x.close();
        ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).retain(|d| *d != dpy);
    }
}

/// Puts `text` on the clipboard, has it pasted by `press`, and puts back what was there. An error: the text was not written; after `UNTAKEN`
/// a slow app may still paste what was there.
pub fn paste(display: Option<&str>, text: &str, press: &mut dyn FnMut() -> Result<(), String>) -> Result<(), String> {
    let clip = Clip::open(display).ok_or("The clipboard could not be reached, so nothing was written")?;
    let was = clip.all()?;
    let forms = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain"].map(|f| clip.atom(f));
    let mut ours: Vec<Item> = forms.map(|f| Item { form: f, kind: forms[0], format: 8, data: text.into() }).into();
    // so that no clipboard manager keeps it
    let hint = clip.atom("x-kde-passwordManagerHint");
    ours.push(Item { form: hint, kind: hint, format: 8, data: b"secret".into() });
    if !clip.take() {
        return Err(UNREAD.into());
    }
    // a desktop that reads whatever is new there does so now
    let _ = clip.answer(&ours, &forms, QUIET, QUIET);
    // somebody copied something this moment: that would be pasted
    if clip.owner() != clip.mine {
        return Err(UNREAD.into());
    }
    let done = press().and_then(|()| match clip.answer(&ours, &forms, ASKS, QUIET) {
        true => Ok(()),
        false => Err(UNTAKEN.into()),
    });
    clip.give_back(was);
    done
}

impl Clip {
    fn open(display: Option<&str>) -> Option<Clip> {
        let x = Typer::open(display).ok()?;
        let mine = {
            let _x = xlock();
            // SAFETY: the display is live; each call takes what its signature says. The handler is a function of this program's
            unsafe {
                BEFORE.get_or_init(|| {
                    let set: Symbol<unsafe extern "C" fn(OnError) -> Option<OnError>> = libx11().ok()?.get(b"XSetErrorHandler\0").ok()?;
                    set(on_error)
                });
                ANSWERS.lock().unwrap_or_else(|e| e.into_inner()).push(x.dpy as usize);
                // from libX11 1.7 on
                if let Ok(set) = x.x11.get::<unsafe extern "C" fn(Display, unsafe extern "C" fn(Display, *mut c_void), *mut c_void)>(b"XSetIOErrorExitHandler\0") {
                    set(x.dpy, on_gone, std::ptr::null_mut());
                    BEFORE_END.get_or_init(|| {
                        let set: Symbol<unsafe extern "C" fn(OnEnd) -> Option<OnEnd>> = libx11().ok()?.get(b"XSetIOErrorHandler\0").ok()?;
                        set(on_end)
                    });
                }
                let root: Symbol<unsafe extern "C" fn(Display) -> Window> = x.x11.get(b"XDefaultRootWindow\0").ok()?;
                let simple: Symbol<unsafe extern "C" fn(Display, Window, c_int, c_int, c_uint, c_uint, c_uint, c_ulong, c_ulong) -> Window> = x.x11.get(b"XCreateSimpleWindow\0").ok()?;
                simple(x.dpy, root(x.dpy), -9, -9, 1, 1, 0, 0, 0)
            }
        };
        let mut clip = Clip { x, mine, clipboard: 0, targets: 0 };
        (clip.clipboard, clip.targets) = (clip.atom("CLIPBOARD"), clip.atom("TARGETS"));
        (clip.clipboard != 0 && clip.targets != 0).then_some(clip)
    }

    fn atom(&self, name: &str) -> Atom {
        let (_x, name) = (xlock(), CString::new(name).unwrap_or_default());
        // SAFETY: the display is live, the name ends in a zero.
        unsafe { self.x.x11.get::<unsafe extern "C" fn(Display, *const c_char, c_int) -> Atom>(b"XInternAtom\0").map_or(0, |f| f(self.x.dpy, name.as_ptr(), 0)) }
    }

    fn owner(&self) -> Window {
        let _x = xlock();
        // SAFETY: as above.
        unsafe { self.x.x11.get::<unsafe extern "C" fn(Display, Atom) -> Window>(b"XGetSelectionOwner\0").map_or(0, |f| f(self.x.dpy, self.clipboard)) }
    }

    fn own(&self, window: Window) {
        let _x = xlock();
        // SAFETY: as above; the window is this one's own, or none.
        unsafe {
            if let Ok(f) = self.x.x11.get::<unsafe extern "C" fn(Display, Atom, Window, c_ulong) -> c_int>(b"XSetSelectionOwner\0") {
                f(self.x.dpy, self.clipboard, window, 0);
            }
        }
        self.x.flush();
    }

    fn take(&self) -> bool {
        self.own(self.mine);
        self.owner() == self.mine
    }

    /// The next event of one of these kinds
    fn event(&self, kinds: &[c_int]) -> Option<(c_int, Event)> {
        let _x = xlock();
        // SAFETY: as above; an XEvent is 24 longs.
        unsafe {
            let typed: Symbol<unsafe extern "C" fn(Display, Window, c_int, *mut Event) -> c_int> = self.x.x11.get(b"XCheckTypedWindowEvent\0").ok()?;
            let mut e: Event = [0; 24];
            kinds.iter().find(|k| typed(self.x.dpy, self.mine, **k, &mut e) != 0).map(|k| (*k, e))
        }
    }

    /// All that is on the clipboard
    fn all(&self) -> Result<Vec<Item>, String> {
        if self.owner() == 0 {
            return Ok(vec![]);
        }
        // one that does not say what it has may have anything
        let forms = self.read(self.targets)?.filter(|i| i.format == 32).ok_or(UNREAD)?;
        let not = NOT_KEPT.iter().map(|n| self.atom(n)).collect::<Vec<_>>();
        let forms = forms.data.as_chunks().0.iter().map(|b| c_ulong::from_ne_bytes(*b));
        let mut all: Vec<Item> = vec![];
        for f in forms.filter(|f| *f != 0 && !not.contains(f)).take(64) {
            if !all.iter().any(|i| i.form == f) {
                all.extend(self.read(f)?);
            }
        }
        Ok(all)
    }

    /// One form of it. None: it has none, whatever it said
    fn read(&self, form: Atom) -> Result<Option<Item>, String> {
        let into = self.atom("COMMONTY_CLIPBOARD");
        {
            let _x = xlock();
            // SAFETY: as above.
            unsafe {
                let convert: Symbol<unsafe extern "C" fn(Display, Atom, Atom, Atom, Window, c_ulong) -> c_int> = self.x.x11.get(b"XConvertSelection\0").map_err(|e| e.to_string())?;
                convert(self.x.dpy, self.clipboard, form, into, self.mine, 0);
            }
            self.x.flush();
        }
        let end = Instant::now() + ANSWER;
        let event = loop {
            if let Some((_, e)) = self.event(&[NOTIFY]) {
                break e;
            }
            if Instant::now() > end {
                return Err(UNREAD.into());
            }
            std::thread::sleep(Duration::from_millis(2));
        };
        // XSelectionEvent's property
        if event[7] == 0 {
            return Ok(None);
        }
        let incr = self.atom("INCR");
        let _x = xlock();
        // SAFETY: as above; each pointer is to a value of this function's, and what Xlib allocates is copied and freed. Of 32 bits it
        // gives a long each.
        unsafe {
            #[allow(clippy::type_complexity)]
            let property: Symbol<unsafe extern "C" fn(Display, Window, Atom, c_long, c_long, c_int, Atom, *mut Atom, *mut c_int, *mut c_ulong, *mut c_ulong, *mut *mut c_uchar) -> c_int> = self.x.x11.get(b"XGetWindowProperty\0").map_err(|e| e.to_string())?;
            let free: Symbol<unsafe extern "C" fn(*mut c_void) -> c_int> = self.x.x11.get(b"XFree\0").map_err(|e| e.to_string())?;
            let (mut kind, mut format, mut n, mut more, mut data) = (0, 0, 0, 0, std::ptr::null_mut());
            property(self.x.dpy, self.mine, into, 0, MOST as c_long / 4, 1, 0, &mut kind, &mut format, &mut n, &mut more, &mut data);
            let each = match format {
                8 => 1,
                16 => 2,
                32 => size_of::<c_long>(),
                _ => 0,
            };
            let bytes = if data.is_null() { vec![] } else { std::slice::from_raw_parts(data, n as usize * each).to_vec() };
            if !data.is_null() {
                free(data as *mut c_void);
            }
            if more > 0 || kind == incr {
                return Err(LARGE.into());
            }
            Ok((format != 0).then_some(Item { form, kind, format, data: bytes }))
        }
    }

    /// Answers whoever asks, for `first` until one of `counted` is asked for, and from then until `quiet` passes with no question.
    /// Whether one was
    fn answer(&self, items: &[Item], counted: &[Atom], first: Duration, quiet: Duration) -> bool {
        let (mut end, mut asked) = (Instant::now() + first, false);
        while Instant::now() < end {
            match self.event(&[REQUEST, CLEAR]) {
                Some((REQUEST, e)) => {
                    let form = self.give(items, &e);
                    if counted.contains(&form) {
                        asked = true;
                    }
                    if asked {
                        end = Instant::now() + quiet;
                    }
                }
                // somebody copied something
                Some(_) => return asked,
                None => std::thread::sleep(Duration::from_millis(2)),
            }
        }
        asked
    }

    /// Answers one question; what was asked for
    fn give(&self, items: &[Item], e: &Event) -> Atom {
        // XSelectionRequestEvent: owner, requestor, selection, target, property, time
        let (who, form, time) = (e[5] as Window, e[7] as Atom, e[9]);
        let into = if e[8] == 0 { form } else { e[8] as Atom };
        let list: Vec<c_ulong> = std::iter::once(self.targets).chain(items.iter().map(|i| i.form)).collect();
        let _x = xlock();
        // SAFETY: as above. The window is another program's, and gone perhaps: `on_error`. The data is as long as said.
        unsafe {
            #[allow(clippy::type_complexity)]
            let (Ok(change), Ok(send)) = (
                self.x.x11.get::<unsafe extern "C" fn(Display, Window, Atom, Atom, c_int, c_int, *const c_uchar, c_int) -> c_int>(b"XChangeProperty\0"),
                self.x.x11.get::<unsafe extern "C" fn(Display, Window, c_int, c_long, *mut Event) -> c_int>(b"XSendEvent\0"),
            ) else {
                return form;
            };
            let given = if form == self.targets {
                change(self.x.dpy, who, into, ATOM, 32, 0, list.as_ptr() as *const c_uchar, list.len() as c_int);
                true
            } else if let Some(i) = items.iter().find(|i| i.form == form) {
                let each = if i.format == 32 { size_of::<c_long>() } else { i.format as usize / 8 };
                change(self.x.dpy, who, into, i.kind, i.format, 0, i.data.as_ptr(), (i.data.len() / each) as c_int);
                true
            } else {
                false
            };
            // XSelectionEvent: requestor, selection, target, property, time
            let mut answer: Event = [0; 24];
            (answer[0], answer[4], answer[5], answer[6], answer[7], answer[8]) = (NOTIFY as c_long, e[5], e[6], e[7], if given { into as c_long } else { 0 }, time);
            send(self.x.dpy, who, 0, 0, &mut answer);
        }
        self.x.flush();
        form
    }

    /// Puts back what was there. An X program that puts something on the clipboard hands it out itself for as long as it is there
    fn give_back(self, was: Vec<Item>) {
        // copied by somebody meanwhile: that stays
        if self.owner() != self.mine {
            return;
        }
        if was.is_empty() {
            return self.own(0);
        }
        // said anew, so that a desktop that reads what is new reads this
        if self.take() {
            std::thread::spawn(move || while self.owner() == self.mine {
                while let Some((REQUEST, e)) = self.event(&[REQUEST]) {
                    self.give(&was, &e);
                }
                std::thread::sleep(Duration::from_millis(50));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Child, Command, Stdio};

    struct Server(Child, String);
    impl Drop for Server {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    fn server() -> Server {
        // far from a real session's, and from those of tests/x11.rs
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let name = format!(":{}", 50_000 + (std::process::id() % 1500) * 8 + NEXT.fetch_add(1, std::sync::atomic::Ordering::SeqCst));
        let s = Server(Command::new("Xvfb").args([&name, "-screen", "0", "800x600x24", "-nolisten", "tcp", "-noreset"]).stdout(Stdio::null()).stderr(Stdio::null()).spawn().expect("Xvfb on the path (Ubuntu: xvfb)"), name);
        let end = Instant::now() + Duration::from_secs(120);
        while Typer::open(Some(&s.1)).is_err() {
            assert!(Instant::now() < end, "Xvfb did not open in two minutes");
            std::thread::sleep(Duration::from_millis(50));
        }
        s
    }

    /// Another program has copied these: a form and its bytes
    fn copied(display: &str, forms: &[(&str, &[u8])]) {
        let c = Clip::open(Some(display)).unwrap();
        let items = forms.iter().map(|(f, d)| Item { form: c.atom(f), kind: c.atom(f), format: 8, data: d.to_vec() }).collect();
        assert!(c.take());
        c.give_back(items);
    }

    fn there(display: &str) -> Vec<(Atom, Vec<u8>)> {
        Clip::open(Some(display)).unwrap().all().unwrap().into_iter().map(|i| (i.form, i.data)).collect()
    }

    /// An app that reads the clipboard when Ctrl+V is pressed
    fn app(display: &str) -> std::thread::JoinHandle<Vec<u8>> {
        let d = display.to_string();
        std::thread::spawn(move || {
            let c = Clip::open(Some(&d)).unwrap();
            c.read(c.atom("UTF8_STRING")).unwrap().unwrap().data
        })
    }

    #[test]
    fn a_text_is_pasted_and_what_was_there_comes_back_in_every_form() {
        let s = server();
        copied(&s.1, &[("UTF8_STRING", b"mine"), ("text/html", b"<b>mine</b>"), ("image/png", &[0, 159, 146, 150])]);
        let was = there(&s.1);
        assert_eq!(was.len(), 3);
        let mut reads = None;
        paste(Some(&s.1), "It is late, 会", &mut || {
            reads = Some(app(&s.1));
            Ok(())
        })
        .unwrap();
        assert_eq!(reads.unwrap().join().unwrap(), "It is late, 会".as_bytes());
        assert_eq!(there(&s.1), was);
    }

    #[test]
    fn an_app_that_takes_two_seconds_to_paste_gets_the_text_and_not_what_was_copied() {
        let s = server();
        copied(&s.1, &[("UTF8_STRING", b"mine")]);
        let (mut reads, at) = (None, s.1.clone());
        paste(Some(&s.1), "It is late", &mut || {
            let at = at.clone();
            reads = Some(std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(2));
                app(&at).join().unwrap()
            }));
            Ok(())
        })
        .unwrap();
        assert_eq!(reads.unwrap().join().unwrap(), b"It is late");
        assert_eq!(there(&s.1)[0].1, b"mine");
    }

    #[test]
    fn where_nothing_asks_for_it_nothing_was_written_and_an_empty_clipboard_is_empty_again() {
        let s = server();
        assert_eq!(paste(Some(&s.1), "It is late", &mut || Ok(())), Err(UNTAKEN.into()));
        assert_eq!(Clip::open(Some(&s.1)).unwrap().owner(), 0);
        copied(&s.1, &[("UTF8_STRING", b"mine")]);
        assert_eq!(paste(Some(&s.1), "It is late", &mut || Err("held".into())), Err("held".into()));
        assert_eq!(there(&s.1)[0].1, b"mine");
    }

    #[test]
    fn what_is_too_large_to_be_put_back_is_left_where_it_is() {
        let s = server();
        copied(&s.1, &[("image/png", &vec![7; MOST + 8])]);
        assert_eq!(paste(Some(&s.1), "It is late", &mut || panic!("pasted")), Err(LARGE.into()));
        assert_ne!(Clip::open(Some(&s.1)).unwrap().owner(), 0);
    }

    #[test]
    fn a_server_that_is_gone_does_not_end_this_program() {
        let s = server();
        copied(&s.1, &[("UTF8_STRING", b"mine")]);
        let c = Clip::open(Some(&s.1)).unwrap();
        drop(s);
        assert!(!c.take() && c.all().is_ok_and(|a| a.is_empty()));
        // the thread that held what was copied looks too
        std::thread::sleep(Duration::from_millis(200));
    }

    #[test]
    fn a_program_that_asks_and_is_gone_does_not_end_this_one() {
        let s = server();
        let c = Clip::open(Some(&s.1)).unwrap();
        assert!(c.take());
        let mut question: Event = [0; 24];
        // a window that is no more
        (question[5], question[6], question[7]) = (0x3f_fff0, c.clipboard as c_long, c.targets as c_long);
        assert_eq!(c.give(&[], &question), c.targets);
        assert_eq!(c.owner(), c.mine);
    }
}

use commonty_voice::keys::{self, mac, Chord, Key};
use commonty_voice::typing::{while_still, Action, Clipboard, paste_through};
use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString, NSWorkspace};
use objc2_foundation::NSString;
use std::ffi::c_void;
use std::sync::mpsc::{self, Sender};
use std::time::Duration;

type Ptr = *mut c_void;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventCreateKeyboardEvent(source: Ptr, keycode: u16, down: bool) -> Ptr;
    fn CGEventKeyboardSetUnicodeString(event: Ptr, len: usize, s: *const u16);
    fn CGEventSetFlags(event: Ptr, flags: u64);
    fn CGEventPost(tap: u32, event: Ptr);
    fn CGEventGetFlags(event: Ptr) -> u64;
    fn CGEventSourceFlagsState(state: i32) -> u64;
    fn CGEventGetIntegerValueField(event: Ptr, field: u32) -> i64;
    fn CGEventTapCreate(tap: u32, place: u32, options: u32, events_of_interest: u64, callback: extern "C" fn(Ptr, u32, Ptr, Ptr) -> Ptr, user: Ptr) -> Ptr;
    fn CGEventTapEnable(tap: Ptr, enable: bool);
    fn CGPreflightListenEventAccess() -> bool;
    fn CGRequestListenEventAccess() -> bool;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFRunLoopDefaultMode: Ptr;
    fn CFMachPortCreateRunLoopSource(allocator: Ptr, port: Ptr, order: isize) -> Ptr;
    fn CFRunLoopGetCurrent() -> Ptr;
    fn CFRunLoopAddSource(rl: Ptr, source: Ptr, mode: Ptr);
    fn CFRunLoopRunInMode(mode: Ptr, seconds: f64, return_after_source_handled: bool) -> i32;
    fn CFRelease(cf: Ptr);
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> bool;
}

const SESSION_TAP: u32 = 1;
const HEAD_INSERT: u32 = 0;
const LISTEN_ONLY: u32 = 1;
const HID_TAP: u32 = 0;
const KEY_DOWN: u32 = 10;
const KEY_UP: u32 = 11;
const FLAGS_CHANGED: u32 = 12;
const FIELD_KEYCODE: u32 = 9;
const FIELD_AUTOREPEAT: u32 = 8;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    NotAChord,
    /// Input Monitoring is not allowed: the system's own prompt is asked once
    NeedsInputMonitoring,
    /// Accessibility is not allowed to this app
    NeedsAccessibility,
    /// a password field has the keyboard: the system refuses synthetic keys there
    SecureInput,
    Tap,
    /// locked, or Dictation turned off, while it was typed: the rest is not
    Stopped,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Error::NotAChord => "not a shortcut macOS can hold",
            Error::NeedsInputMonitoring => "allow Commonty in System Settings, Privacy, Input Monitoring",
            Error::NeedsAccessibility => "allow Commonty in System Settings, Privacy, Accessibility",
            Error::SecureInput => "a password field has the keyboard, and macOS does not allow typing there",
            Error::Tap => "the keyboard could not be listened to",
            Error::Stopped => "Commonty was locked, or Dictation turned off, so not all of it was typed",
        })
    }
}
impl std::error::Error for Error {}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Edge {
    Down,
    Up,
}

// The tap's callback gets this back from the system, so nothing is kept in a static
struct Tap {
    chord: Chord,
    code: Option<u16>,
    tx: Sender<Edge>,
    down: bool,
}

extern "C" fn tapped(_proxy: Ptr, kind: u32, event: Ptr, user: Ptr) -> Ptr {
    // SAFETY: `user` is the Tap `run` made and keeps alive until the tap is gone; the event is the system's for this call.
    unsafe {
        let t = &mut *(user as *mut Tap);
        let flags = CGEventGetFlags(event);
        match (kind, t.chord.key) {
            (FLAGS_CHANGED, Key::Fn) => {
                let fn_down = flags & mac::FLAG_FN != 0;
                // the Fn key alone: no other modifier with it
                let alone = mac::mods_of(flags).none();
                if fn_down && alone && !t.down {
                    t.down = true;
                    let _ = t.tx.send(Edge::Down);
                } else if !fn_down && t.down {
                    t.down = false;
                    let _ = t.tx.send(Edge::Up);
                }
            }
            (KEY_DOWN, _) | (KEY_UP, _) => {
                let code = CGEventGetIntegerValueField(event, FIELD_KEYCODE) as u16;
                if Some(code) == t.code {
                    if kind == KEY_DOWN {
                        let repeat = CGEventGetIntegerValueField(event, FIELD_AUTOREPEAT) != 0;
                        if !repeat && !t.down && mac::mods_of(flags) == t.chord.mods {
                            t.down = true;
                            let _ = t.tx.send(Edge::Down);
                        }
                    } else if t.down {
                        t.down = false;
                        let _ = t.tx.send(Edge::Up);
                    }
                }
            }
            _ => {}
        }
    }
    // a listen-only tap cannot change the event: it goes on as it was
    event
}

/// Holds the chord: `run` blocks on the calling thread (a thread of the sitting; `still` is asked
/// each moment), listening only, and reports the chord's press and release to `on`. The tap is
/// gone when it returns. Needs Input Monitoring: asked once, with the system's own prompt.
pub fn run(chord: &str, still: &dyn Fn() -> bool, mut on: impl FnMut(Edge)) -> Result<(), Error> {
    let c = keys::parse(chord).map_err(|_| Error::NotAChord)?;
    let code = mac::keycode(c.key);
    if code.is_none() && c.key != Key::Fn {
        return Err(Error::NotAChord);
    }
    // SAFETY: plain system calls with no arguments of ours.
    unsafe {
        if !CGPreflightListenEventAccess() {
            let _ = CGRequestListenEventAccess();
            return Err(Error::NeedsInputMonitoring);
        }
    }
    let (tx, rx) = mpsc::channel();
    let mut state = Box::new(Tap { chord: c, code, tx, down: false });
    let mask: u64 = (1 << KEY_DOWN) | (1 << KEY_UP) | (1 << FLAGS_CHANGED);
    // SAFETY: the state outlives the tap (it is dropped after the tap and its source are released below);
    // the run loop is this thread's own.
    unsafe {
        let tap = CGEventTapCreate(SESSION_TAP, HEAD_INSERT, LISTEN_ONLY, mask, tapped, &mut *state as *mut Tap as Ptr);
        if tap.is_null() {
            return Err(Error::Tap);
        }
        let source = CFMachPortCreateRunLoopSource(std::ptr::null_mut(), tap, 0);
        if source.is_null() {
            CFRelease(tap);
            return Err(Error::Tap);
        }
        let rl = CFRunLoopGetCurrent();
        CFRunLoopAddSource(rl, source, kCFRunLoopDefaultMode);
        CGEventTapEnable(tap, true);
        while still() {
            CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0.1, false);
            while let Ok(e) = rx.try_recv() {
                on(e);
            }
        }
        CGEventTapEnable(tap, false);
        CFRelease(source);
        CFRelease(tap);
    }
    drop(state);
    Ok(())
}

/// Whether a password field has the keyboard, in whatever app: macOS lets nothing be typed there.
pub fn secure_input() -> bool {
    // SAFETY: a plain system call.
    unsafe { IsSecureEventInputEnabled() }
}

/// Whether Control, Option, Shift or Command is held down now.
pub fn keys_held() -> bool {
    // SAFETY: takes which state is asked for (1: the keyboard's own) and has no other effect.
    !mac::mods_of(unsafe { CGEventSourceFlagsState(1) }).none()
}

fn post(code: u16, down: bool, flags: u64, text: Option<&[u16]>) {
    // SAFETY: an event made, given its text and flags, posted, and released, each once.
    unsafe {
        let e = CGEventCreateKeyboardEvent(std::ptr::null_mut(), code, down);
        if e.is_null() {
            return;
        }
        if let Some(t) = text {
            CGEventKeyboardSetUnicodeString(e, t.len(), t.as_ptr());
        }
        CGEventSetFlags(e, flags);
        CGEventPost(HID_TAP, e);
        CFRelease(e);
    }
}

/// What `commonty_voice::typing::plan` says, typed: text in runs of 20 UTF-16 units as the text of
/// posted key events, a line break as the Return key. Refused in a password field (secure input).
/// `still` is asked before each event, and its no ends it there.
pub fn type_plan(plan: &[Action], still: &dyn Fn() -> bool) -> Result<(), Error> {
    // SAFETY: plain system calls.
    unsafe {
        if !AXIsProcessTrusted() {
            return Err(Error::NeedsAccessibility);
        }
        if IsSecureEventInputEnabled() {
            return Err(Error::SecureInput);
        }
    }
    let keys = plan.iter().flat_map(|a| match a {
        Action::Return => vec![(mac::KEY_RETURN, None)],
        Action::Text(t) => mac::runs(t).into_iter().map(|run| (0, Some(run))).collect(),
    });
    while_still(keys, still, Error::Stopped, |(code, text)| {
        post(code, true, 0, text.as_deref());
        post(code, false, 0, text.as_deref());
        Ok(())
    })
}

/// The name of the app in front, as the person knows it ("KeePassXC"); never a window's title.
pub fn active_app() -> Option<String> {
    let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
    let (id, shown) = (app.bundleIdentifier().map(|i| i.to_string()), app.localizedName().map(|n| n.to_string()));
    commonty_voice::settings::mac_app(id.as_deref(), shown.as_deref())
}

/// The general pasteboard, for the paste fallback: text in and out, the text placed marked
/// concealed (clipboard managers that honour the mark do not keep it).
pub struct SystemClipboard;

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        // SAFETY: NSPasteboardTypeString is a constant of AppKit.
        let t = unsafe { NSPasteboardTypeString };
        NSPasteboard::generalPasteboard().stringForType(t).map(|s| s.to_string())
    }

    fn set_concealed(&mut self, text: &str) {
        let pb = NSPasteboard::generalPasteboard();
        pb.clearContents();
        // SAFETY: as above.
        let t = unsafe { NSPasteboardTypeString };
        pb.setString_forType(&NSString::from_str(text), t);
        let mark = NSString::from_str("org.nspasteboard.ConcealedType");
        pb.setString_forType(&NSString::from_str(""), &mark);
    }

    fn clear(&mut self) {
        NSPasteboard::generalPasteboard().clearContents();
    }
}

/// Pastes with Command+V into the app in front.
pub fn paste_keys() -> Result<(), Error> {
    // SAFETY: plain system calls.
    unsafe {
        if !AXIsProcessTrusted() {
            return Err(Error::NeedsAccessibility);
        }
        if IsSecureEventInputEnabled() {
            return Err(Error::SecureInput);
        }
    }
    post(mac::KEY_V, true, mac::FLAG_COMMAND, None);
    post(mac::KEY_V, false, mac::FLAG_COMMAND, None);
    Ok(())
}

/// Types through the clipboard: the previous text is put back after `after`.
pub fn paste_text(text: &str, after: Duration) -> Result<(), Error> {
    let mut r = Ok(());
    paste_through(&mut SystemClipboard, text, || {
        r = paste_keys();
        std::thread::sleep(after);
        r.is_ok()
    });
    r
}

use commonty_voice::keys::{self, windows as w, Chord, Mods};
use commonty_voice::typing::{while_still, Action, Clipboard, paste_through};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, HGLOBAL, HINSTANCE, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYBD_EVENT_FLAGS, KEYEVENTF_KEYUP, KEYEVENTF_UNICODE, VIRTUAL_KEY};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, GetForegroundWindow, GetWindowThreadProcessId, MsgWaitForMultipleObjects, PeekMessageW, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, HHOOK, KBDLLHOOKSTRUCT,
    MSG, PM_REMOVE, QS_ALLINPUT, WH_KEYBOARD_LL, WM_KEYDOWN, WM_KEYUP, WM_SYSKEYDOWN, WM_SYSKEYUP,
};
use windows::core::{w, PWSTR};

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// not a chord with a key Windows has a code for
    NotAChord,
    /// the hook could not be set
    Hook(String),
    /// Windows took none of the input: the window with the keyboard is elevated (UIPI)
    Blocked,
    Clipboard(String),
    /// locked, or Dictation turned off, while it was typed: the rest is not
    Stopped,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotAChord => write!(f, "not a shortcut Windows can hold"),
            Error::Hook(e) => write!(f, "the keyboard hook could not be set: {e}"),
            Error::Blocked => write!(f, "Windows does not let this type into that window (it runs as administrator)"),
            Error::Clipboard(e) => write!(f, "the clipboard: {e}"),
            Error::Stopped => write!(f, "Commonty was locked, or Dictation turned off, so not all of it was typed"),
        }
    }
}
impl std::error::Error for Error {}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Edge {
    Down,
    Up,
}

// What the hook procedure needs: Windows calls it with no argument of ours, so
// the one hook of this process keeps its chords and their channel here. It holds
// key codes, flags and senders: nothing of a person's.
struct Hooked {
    vk: u16,
    mods: Mods,
    tx: Sender<(usize, Edge)>,
    down: AtomicBool,
}

static HOOKED: Mutex<Vec<Hooked>> = Mutex::new(Vec::new());

fn held(vk: u16) -> bool {
    // SAFETY: GetAsyncKeyState takes a key code and has no other effect.
    unsafe { GetAsyncKeyState(i32::from(vk)) as u16 & 0x8000 != 0 }
}

fn mods_now() -> Mods {
    Mods { ctrl: held(w::VK_CONTROL), alt: held(w::VK_MENU), shift: held(w::VK_SHIFT), super_: held(w::VK_LWIN) || held(w::VK_RWIN) }
}

/// Whether Ctrl, Alt, Shift or a Windows key is held down now.
pub fn keys_held() -> bool {
    mods_now() != Mods::default()
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // SAFETY: for WH_KEYBOARD_LL, lparam points at a KBDLLHOOKSTRUCT for the call.
        let k = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let msg = wparam.0 as u32;
        let (is_down, is_up) = (msg == WM_KEYDOWN || msg == WM_SYSKEYDOWN, msg == WM_KEYUP || msg == WM_SYSKEYUP);
        if let Ok(guard) = HOOKED.lock() {
            for (i, h) in guard.iter().enumerate() {
                if k.vkCode == u32::from(h.vk) {
                    if is_down && w::mods_match(&mods_now(), &h.mods) {
                        // a held key repeats its press: only the first is an edge
                        if !h.down.swap(true, Ordering::SeqCst) {
                            let _ = h.tx.send((i, Edge::Down));
                        }
                        // the chord's own key is taken; nothing else is
                        return LRESULT(1);
                    }
                    if is_up && h.down.swap(false, Ordering::SeqCst) {
                        let _ = h.tx.send((i, Edge::Up));
                        return LRESULT(1);
                    }
                }
            }
        }
    }
    // SAFETY: passes the call on, as a hook must.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Holds the chords: `run` blocks on the calling thread (a thread of the sitting, which
/// the lock ends: `still` is asked each moment), pumping the messages a low-level hook needs,
/// and reports the press and release of each to `on`, by its place among them. The hook is taken off when it returns.
pub fn run(chords: &[&str], still: &dyn Fn() -> bool, mut on: impl FnMut(usize, Edge)) -> Result<(), Error> {
    let (tx, rx): (Sender<(usize, Edge)>, Receiver<(usize, Edge)>) = mpsc::channel();
    let all = chords.iter().map(|chord| {
        let c: Chord = keys::parse(chord).map_err(|_| Error::NotAChord)?;
        Ok(Hooked { vk: w::vk(c.key).ok_or(Error::NotAChord)?, mods: c.mods, tx: tx.clone(), down: AtomicBool::new(false) })
    });
    *HOOKED.lock().unwrap_or_else(|e| e.into_inner()) = all.collect::<Result<_, Error>>()?;
    // SAFETY: the procedure is `hook` above; module and thread are this process's own.
    let h: HHOOK = match unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), Some(HINSTANCE::default()), 0) } {
        Ok(h) => h,
        Err(e) => {
            HOOKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
            return Err(Error::Hook(e.to_string()));
        }
    };
    while still() {
        // SAFETY: waits for messages on this thread for a moment, then drains them.
        unsafe {
            let _ = MsgWaitForMultipleObjects(None, false, 100, QS_ALLINPUT);
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        while let Ok(e) = rx.try_recv() {
            on(e.0, e.1);
        }
    }
    // SAFETY: the hook set above, removed once.
    unsafe {
        let _ = UnhookWindowsHookEx(h);
    }
    HOOKED.lock().unwrap_or_else(|e| e.into_inner()).clear();
    Ok(())
}

pub(crate) fn key_input(vk: u16, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: scan, dwFlags: flags, time: 0, dwExtraInfo: 0 } } }
}

pub(crate) fn send(inputs: &[INPUT]) -> Result<(), Error> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: the slice is valid INPUT structures and the size is theirs.
    let n = unsafe { SendInput(inputs, std::mem::size_of::<INPUT>() as i32) };
    if n as usize == inputs.len() { Ok(()) } else { Err(Error::Blocked) }
}

/// What `commonty_voice::typing::plan` says, typed: text as Unicode events (surrogate
/// pairs for what is outside the first plane), a line break as the Return key. `still` is asked before each
/// character, and its no ends it there.
pub fn type_plan(plan: &[Action], still: &dyn Fn() -> bool) -> Result<(), Error> {
    let keys = plan.iter().flat_map(|a| match a {
        Action::Return => vec![vec![key_input(w::VK_RETURN, 0, KEYBD_EVENT_FLAGS(0)), key_input(w::VK_RETURN, 0, KEYEVENTF_KEYUP)]],
        // a character's units go in together: half a pair is none
        Action::Text(t) => t.chars().map(|c| w::units(c).into_iter().flat_map(|u| [key_input(0, u, KEYEVENTF_UNICODE), key_input(0, u, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP)]).collect()).collect(),
    });
    while_still(keys, still, Error::Stopped, |k: Vec<INPUT>| send(&k))
}

/// The name of the program that has the keyboard, without ".exe" ("KeePassXC"): never a window's title.
pub fn active_app() -> Option<String> {
    // SAFETY: each call is made with the handles the one before returned, and the handle is closed.
    unsafe {
        let win = GetForegroundWindow();
        let mut pid = 0u32;
        GetWindowThreadProcessId(win, Some(&mut pid));
        if pid == 0 {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 520];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
        let _ = windows::Win32::Foundation::CloseHandle(process);
        if !ok {
            return None;
        }
        let path = String::from_utf16_lossy(&buf[..len as usize]);
        let file = path.rsplit(['\\', '/']).next()?;
        Some(file.strip_suffix(".exe").or_else(|| file.strip_suffix(".EXE")).unwrap_or(file).to_string())
    }
}

const CF_UNICODETEXT: u32 = 13;

/// The system clipboard, for the paste fallback: text in and out, the text placed with the
/// "do not keep" marks (history, cloud sync and monitors skip it).
pub struct SystemClipboard;

fn open() -> Result<(), String> {
    // another program may hold it for a moment
    let end = Instant::now() + Duration::from_millis(500);
    loop {
        // SAFETY: opens the clipboard for this process, closed by the caller.
        if unsafe { OpenClipboard(None) }.is_ok() {
            return Ok(());
        }
        if Instant::now() > end {
            return Err("it is held by another program".into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn put_text(text: &str) -> Result<(), String> {
    open()?;
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: the clipboard is open; the memory is Windows' own, filled while locked, and given to the clipboard.
    let out = unsafe {
        (|| -> Result<(), String> {
            EmptyClipboard().map_err(|e| e.to_string())?;
            let mem: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, units.len() * 2).map_err(|e| e.to_string())?;
            let p = GlobalLock(mem) as *mut u16;
            if p.is_null() {
                return Err("no memory".into());
            }
            std::ptr::copy_nonoverlapping(units.as_ptr(), p, units.len());
            let _ = GlobalUnlock(mem);
            SetClipboardData(CF_UNICODETEXT, Some(HANDLE(mem.0))).map_err(|e| e.to_string())?;
            // marks that keep it out of the clipboard history, the cloud and monitors
            for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                let f = RegisterClipboardFormatW(name);
                if f != 0 {
                    let m: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, 4).map_err(|e| e.to_string())?;
                    let q = GlobalLock(m) as *mut u32;
                    if !q.is_null() {
                        *q = 0;
                        let _ = GlobalUnlock(m);
                        let _ = SetClipboardData(f, Some(HANDLE(m.0)));
                    }
                }
            }
            Ok(())
        })()
    };
    // SAFETY: closes what `open` opened.
    unsafe {
        let _ = CloseClipboard();
    }
    out
}

impl Clipboard for SystemClipboard {
    fn get(&mut self) -> Option<String> {
        open().ok()?;
        // SAFETY: the clipboard is open; the text is copied out while locked.
        let text = unsafe {
            if IsClipboardFormatAvailable(CF_UNICODETEXT).is_err() {
                None
            } else {
                GetClipboardData(CF_UNICODETEXT).ok().and_then(|h| {
                    let mem = HGLOBAL(h.0);
                    let p = GlobalLock(mem) as *const u16;
                    if p.is_null() {
                        return None;
                    }
                    let mut n = 0;
                    while *p.add(n) != 0 && n < 1 << 24 {
                        n += 1;
                    }
                    let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
                    let _ = GlobalUnlock(mem);
                    Some(s)
                })
            }
        };
        // SAFETY: closes what `open` opened.
        unsafe {
            let _ = CloseClipboard();
        }
        text
    }

    fn set_concealed(&mut self, text: &str) {
        let _ = put_text(text);
    }

    fn clear(&mut self) {
        if open().is_ok() {
            // SAFETY: the clipboard is open, then closed.
            unsafe {
                let _ = EmptyClipboard();
                let _ = CloseClipboard();
            }
        }
    }
}

/// Pastes with Ctrl+V into the window that has the keyboard.
pub fn paste_keys() -> Result<(), Error> {
    send(&[
        key_input(w::VK_CONTROL, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(w::VK_V, 0, KEYBD_EVENT_FLAGS(0)),
        key_input(w::VK_V, 0, KEYEVENTF_KEYUP),
        key_input(w::VK_CONTROL, 0, KEYEVENTF_KEYUP),
    ])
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

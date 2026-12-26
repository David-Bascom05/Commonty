//! A secret on the system's clipboard, and taken away again only if it is
//! still the one put there (docs/design/passwords.md, Copying). Each system
//! says so itself: Linux by who owns the clipboard, Windows and macOS by a
//! count of its changes; what others copied is never read. All of it on the
//! window's own thread. No Tauri here: copying.rs has the app's side

use zeroize::Zeroizing;

/// What a program behind another window is told where the desktop lets only
/// the one in front copy (Wayland's rule; GNOME's X11 side is a way past it)
pub const BEHIND: &str = commonty_agent::proto::COPY_IN_FRONT;

#[cfg(target_os = "linux")]
mod system {
    use super::*;
    use gtk::{gdk, prelude::*};
    use std::cell::RefCell;
    use std::rc::{Rc, Weak};

    /// How a text gets onto the clipboard
    #[derive(Debug, PartialEq, Eq, Clone, Copy)]
    pub enum Way {
        /// by the window's own connection
        Own,
        /// by a second one, to the desktop's X11 side
        X11,
        None,
    }

    /// GNOME takes a program's text from its X11 side whatever is in front,
    /// and there alone takes it back too: of a text copied its own way it
    /// keeps a copy. The others keep none, and take one from the front only
    pub fn way(wayland: bool, desktop: &str, x11: bool, front: bool) -> Way {
        match (wayland, x11 && desktop.split(':').any(|d| d.eq_ignore_ascii_case("gnome"))) {
            (false, _) => Way::Own,
            (true, true) => Way::X11,
            (true, false) if front => Way::Own,
            _ => Way::None,
        }
    }

    fn way_now(front: bool) -> Way {
        let wayland = gdk::Display::default().is_some_and(|d| d.type_().name().contains("Wayland"));
        way(wayland, &std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(), std::env::var_os("DISPLAY").is_some(), front)
    }

    struct Held {
        clipboard: gtk::Clipboard,
        // alive while the clipboard is ours: whoever copies next ends it
        ours: Weak<()>,
        // the second connection, closed with the text: were its server to
        // end while it is open, GDK would end the app
        x11: Option<gdk::Display>,
    }

    impl Drop for Held {
        fn drop(&mut self) {
            if self.ours.upgrade().is_some() {
                self.clipboard.clear();
            }
            if let Some(d) = &self.x11 {
                d.sync();
                d.close();
            }
        }
    }

    thread_local!(static HELD: RefCell<Option<Held>> = const { RefCell::new(None) });

    pub fn can(front: bool) -> bool {
        way_now(front) != Way::None
    }

    pub fn put(text: Zeroizing<String>, front: bool) -> Result<(), String> {
        let way = way_now(front);
        if way == Way::None {
            return Err(BEHIND.into());
        }
        take();
        let x11 = match way {
            Way::X11 => Some(gdk::Display::open(&std::env::var("DISPLAY").unwrap_or_default()).ok_or("the clipboard is not reached")?),
            _ => None,
        };
        let clipboard = match &x11 {
            Some(d) => gtk::Clipboard::for_display(d, &gdk::SELECTION_CLIPBOARD),
            None => gtk::Clipboard::get(&gdk::SELECTION_CLIPBOARD),
        };
        // the last: what keeps a clipboard's history leaves it out of that
        const HINT: &str = "x-kde-passwordManagerHint";
        let as_text = ["UTF8_STRING", "text/plain;charset=utf-8", "text/plain", "STRING", "TEXT", HINT];
        let targets: Vec<_> = as_text.iter().map(|t| gtk::TargetEntry::new(t, gtk::TargetFlags::empty(), 0)).collect();
        let token = Rc::new(());
        let ours = Rc::downgrade(&token);
        let set = clipboard.set_with_data(&targets, move |_, to, _| {
            let _ours = &token;
            if to.target().name() == HINT {
                to.set(&to.target(), 8, b"secret");
            } else {
                to.set_text(&text);
            }
        });
        if !set {
            return Err("the clipboard is not reached".into());
        }
        if let Some(d) = &x11 {
            d.flush();
        }
        HELD.with(|h| *h.borrow_mut() = Some(Held { clipboard, ours, x11 }));
        Ok(())
    }

    pub fn take() {
        // out of the cell first: clearing runs the toolkit's own callbacks
        let held = HELD.with(|h| h.borrow_mut().take());
        drop(held);
    }
}

#[cfg(windows)]
mod system {
    use super::*;
    use std::cell::Cell;
    use windows::core::w;
    use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
    use windows::Win32::System::DataExchange::{CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard, RegisterClipboardFormatW, SetClipboardData};
    use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
    use windows::Win32::UI::WindowsAndMessaging::{CreateWindowExW, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE};

    const UNICODE_TEXT: u32 = 13; // CF_UNICODETEXT

    // the clipboard's count when the text was put there
    thread_local!(static HELD: Cell<Option<u32>> = const { Cell::new(None) });
    // the clipboard has to have an owner: a window of no size, for this alone
    thread_local!(static OWNER: Option<HWND> = unsafe {
        CreateWindowExW(WINDOW_EX_STYLE(0), w!("STATIC"), w!(""), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, None, None).ok()
    });

    pub fn can(_front: bool) -> bool {
        true
    }

    // the clipboard opened, by turns with other programs, and closed again
    fn opened<T>(f: impl FnOnce() -> windows::core::Result<T>) -> Result<T, String> {
        let owner = OWNER.with(|o| *o).ok_or("the clipboard is not reached")?;
        let mut tries = 0;
        while let Err(e) = unsafe { OpenClipboard(Some(owner)) } {
            tries += 1;
            if tries == 10 {
                return Err(e.to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let done = f().map_err(|e| e.to_string());
        let _ = unsafe { CloseClipboard() };
        done
    }

    fn set(format: u32, bytes: &[u8]) -> windows::core::Result<()> {
        unsafe {
            let m: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let to = GlobalLock(m).cast::<u8>();
            if to.is_null() {
                let _ = GlobalFree(Some(m));
                return Err(windows::core::Error::from_thread());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let _ = GlobalUnlock(m);
            // the system's from here on
            SetClipboardData(format, Some(HANDLE(m.0))).map(|_| ()).inspect_err(|_| {
                let _ = GlobalFree(Some(m));
            })
        }
    }

    pub fn put(text: Zeroizing<String>, _front: bool) -> Result<(), String> {
        let bytes: Zeroizing<Vec<u8>> = Zeroizing::new(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes).collect());
        opened(|| {
            unsafe { EmptyClipboard()? };
            // before the text: out of the clipboard's history and off the
            // person's other computers
            for name in [w!("ExcludeClipboardContentFromMonitorProcessing"), w!("CanIncludeInClipboardHistory"), w!("CanUploadToCloudClipboard")] {
                set(unsafe { RegisterClipboardFormatW(name) }, &0u32.to_le_bytes())?;
            }
            set(UNICODE_TEXT, &bytes)
        })?;
        HELD.with(|h| h.set(Some(unsafe { GetClipboardSequenceNumber() })));
        Ok(())
    }

    pub fn take() {
        if HELD.with(Cell::take).is_some_and(|n| n == unsafe { GetClipboardSequenceNumber() }) {
            let _ = opened(|| unsafe { EmptyClipboard() });
        }
    }
}

#[cfg(target_os = "macos")]
mod system {
    use super::*;
    use objc2_app_kit::{NSPasteboard, NSPasteboardTypeString};
    use objc2_foundation::{ns_string, NSString};
    use std::cell::Cell;

    // the clipboard's count when the text was put there
    thread_local!(static HELD: Cell<Option<isize>> = const { Cell::new(None) });

    pub fn can(_front: bool) -> bool {
        true
    }

    pub fn put(text: Zeroizing<String>, _front: bool) -> Result<(), String> {
        let board = NSPasteboard::generalPasteboard();
        board.clearContents();
        let put = board.setString_forType(&NSString::from_str(&text), unsafe { NSPasteboardTypeString });
        // what keeps a clipboard's history leaves it out of that
        board.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"));
        HELD.with(|h| h.set(Some(board.changeCount())));
        put.then_some(()).ok_or_else(|| "the clipboard is not reached".into())
    }

    pub fn take() {
        let board = NSPasteboard::generalPasteboard();
        if HELD.with(Cell::take).is_some_and(|n| n == board.changeCount()) {
            board.clearContents();
        }
    }
}

/// Whether a text can be put there now; `front`: the app's window is in front
pub use system::can;
/// The text on the clipboard, in the place of one put there before
pub use system::put;
/// Taken away, if it is still there
pub use system::take;

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::system::{way, Way};

    #[test]
    fn each_desktop_its_way() {
        for front in [true, false] {
            assert_eq!(way(false, "XFCE", true, front), Way::Own);
            assert_eq!(way(false, "GNOME", true, front), Way::Own);
            assert_eq!(way(true, "ubuntu:GNOME", true, front), Way::X11);
        }
        for (desktop, x11) in [("KDE", true), ("sway", true), ("", true), ("GNOME", false)] {
            assert_eq!(way(true, desktop, x11, true), Way::Own, "{desktop}");
            assert_eq!(way(true, desktop, x11, false), Way::None, "{desktop}");
        }
    }
}

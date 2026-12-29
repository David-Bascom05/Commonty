//! The window with the keyboard, for coming back to it: a text taken from it is written over there after the person has read the answer
//! in Commonty's own window.
use crate::imp::{key_input, send, Error};
use commonty_voice::keys::windows as w;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Input::KeyboardAndMouse::{KEYBD_EVENT_FLAGS, KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow};

const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;

/// The window in front.
pub fn window() -> Option<u64> {
    // SAFETY: it takes nothing and gives a number.
    let h = unsafe { GetForegroundWindow() };
    (!h.is_invalid()).then_some(h.0 as usize as u64)
}

/// Asks for that window in front, and waits for it: whether it is. Windows allows it to the program whose own window is in front.
pub fn go_to(it: u64, wait: Duration) -> bool {
    // SAFETY: a window that is gone by now is refused.
    let _ = unsafe { SetForegroundWindow(HWND(it as usize as *mut _)) };
    let end = Instant::now() + wait;
    while window() != Some(it) {
        if Instant::now() > end {
            return false;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    // the app gives the keyboard to its field a moment later
    std::thread::sleep(Duration::from_millis(120));
    window() == Some(it)
}

// an arrow without the extended flag is the number pad's, which Shift turns into a digit
fn arrow(vk: u16) -> Result<(), Error> {
    send(&[key_input(vk, 0, KEYEVENTF_EXTENDEDKEY), key_input(vk, 0, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP)])
}

/// Selects `n` characters back from the cursor, by Shift and the left arrow. `still` is asked before each.
pub fn select_back(n: usize, still: &dyn Fn() -> bool) -> Result<(), Error> {
    send(&[key_input(w::VK_SHIFT, 0, KEYBD_EVENT_FLAGS(0))])?;
    let done = (0..n).try_for_each(|_| if still() { arrow(VK_LEFT) } else { Err(Error::Stopped) });
    send(&[key_input(w::VK_SHIFT, 0, KEYEVENTF_KEYUP)])?;
    done
}

/// The cursor to the end of what is selected.
pub fn to_the_end() -> Result<(), Error> {
    arrow(VK_RIGHT)
}

//! What is selected in a field of Windows' own, read as from another app; and nothing from one that hides its letters.
#![cfg(windows)]
use commonty_voice::select::Unread;
use commonty_voice_typewin::selected;
use std::time::{Duration, Instant};
use windows::core::w;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, DispatchMessageW, PeekMessageW, SendMessageW, SetForegroundWindow, TranslateMessage, ES_PASSWORD, MSG, PM_REMOVE, WINDOW_EX_STYLE, WINDOW_STYLE, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};

const EM_SETSEL: u32 = 0xB1;

/// Asks on another thread, and goes on answering for the window meanwhile
fn asked() -> Result<String, Unread> {
    let asking = std::thread::spawn(selected);
    let end = Instant::now() + Duration::from_secs(20);
    while !asking.is_finished() {
        assert!(Instant::now() < end, "no answer in 20 s");
        // SAFETY: this thread's own messages.
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    asking.join().unwrap()
}

#[test]
fn the_selected_words_are_read_and_a_password_is_not() {
    for (hidden, words) in [(0, Ok("it are late, w\u{f6}rld".to_string())), (ES_PASSWORD, Err(Unread::Nothing))] {
        // SAFETY: a field that is a window of its own, made, asked and destroyed on this thread.
        unsafe {
            let field = CreateWindowExW(WINDOW_EX_STYLE(0), w!("EDIT"), w!("Ann, it are late, w\u{f6}rld"), WS_OVERLAPPEDWINDOW | WS_VISIBLE | WINDOW_STYLE(hidden as u32), 0, 0, 500, 200, None, None, None, None).unwrap();
            let _ = SetForegroundWindow(field);
            let _ = SetFocus(Some(field));
            SendMessageW(field, EM_SETSEL, Some(WPARAM(5)), Some(LPARAM(-1)));
            assert_eq!(asked(), words);
            SendMessageW(field, EM_SETSEL, Some(WPARAM(5)), Some(LPARAM(5)));
            assert_eq!(asked(), Err(Unread::Nothing));
            DestroyWindow(field).unwrap();
        }
    }
}

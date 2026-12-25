//! A touchpad's pinch, given to the page (docs/design/photos.md, Zoom).
//!
//! WebKitGTK takes the pinch itself and magnifies the whole window, bars and
//! all, and the page never hears of it. Here it goes to the page instead, as
//! the wheel with Ctrl that a touchpad's pinch is in every other browser: the
//! photo or the map under it zooms, and anywhere else nothing does. A pinch
//! on a touch screen reaches the page by itself, as its fingers.
//!
//! Linux only: the other engines are told not to zoom by wry (WebView2) or do
//! not (WKWebView), and give the page their own events.

use gtk::prelude::*;
use gtk::{gdk, glib};
use std::cell::Cell;
use tauri::Manager;

/// Takes the main window's pinches from now on
pub(crate) fn watch(app: &tauri::AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    let page = window.clone();
    let _ = window.with_webview(move |platform| {
        let last = Cell::new(1.0);
        platform.inner().connect_event(move |_, e| {
            let Some(p) = e.downcast_ref::<gdk::EventTouchpadPinch>() else { return glib::Propagation::Proceed };
            if p.as_ref().phase == BEGIN { last.set(1.0); }
            let (x, y) = p.position();
            if let Some(turn) = wheel(last.replace(p.scale()), p.scale()) {
                let _ = page.eval(format!("(document.elementFromPoint({x}, {y}) ?? document).dispatchEvent(new WheelEvent('wheel', {{ deltaY: {turn}, ctrlKey: true, clientX: {x}, clientY: {y}, bubbles: true, cancelable: true }}))"));
            }
            // WebKit's own zoom, which would hear it next, does not
            glib::Propagation::Stop
        });
    });
}

// GDK_TOUCHPAD_GESTURE_PHASE_BEGIN and _UPDATE
const BEGIN: i8 = 0;
const UPDATE: i8 = 1;

// the wheel's turn for a pinch from `was` to `now` times its start, as look.js
// and the map read it: e^(-turn / 100) times larger
fn wheel(was: f64, now: f64) -> Option<f64> {
    let turn = -100.0 * (now / was).ln();
    (turn.is_finite() && turn != 0.0).then_some(turn)
}

/// The walk's: two fingers opened to `most` times at (x, y) of the page, as
/// the touchpad's own events come
pub(crate) fn play(app: &tauri::AppHandle, x: f64, y: f64, most: f64) {
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(move |platform| {
        let view = platform.inner();
        let Some(over) = view.window() else { return };
        let pointer = gdk::Display::default().and_then(|d| d.default_seat()).and_then(|s| s.pointer());
        for n in 0..=10 {
            let mut e = gdk::Event::new(gdk::EventType::TouchpadPinch);
            // SAFETY: an event of this type is this struct, and it owns its window
            unsafe {
                use glib::translate::{ToGlibPtr, ToGlibPtrMut};
                let raw: *mut gdk::ffi::GdkEvent = e.to_glib_none_mut().0;
                let p = &mut *raw.cast::<gdk::ffi::GdkEventTouchpadPinch>();
                (p.window, p.phase, p.n_fingers) = (over.to_glib_full(), if n == 0 { BEGIN } else { UPDATE }, 2);
                (p.x, p.y, p.scale) = (x, y, 1.0 + (most - 1.0) * f64::from(n) / 10.0);
            }
            e.set_device(pointer.as_ref());
            gtk::main_do_event(&mut e);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::wheel;

    #[test]
    fn a_pinch_is_the_wheel_that_zooms_as_much() {
        let steps = [1.0, 1.1, 1.6, 2.0, 0.5];
        let much: f64 = steps.windows(2).filter_map(|w| wheel(w[0], w[1])).map(|t| (-t / 100.0).exp()).product();
        assert!((much - 0.5).abs() < 1e-9, "{much}");
    }

    #[test]
    fn nothing_that_is_not_a_size_reaches_the_page() {
        for (was, now) in [(1.0, 1.0), (1.0, 0.0), (0.0, 1.0), (1.0, -2.0), (1.0, f64::NAN)] {
            assert_eq!(wheel(was, now), None, "{was} to {now}");
        }
    }
}

//! A pinch on the touchpad (Linux): WebKitGTK takes it at the web view, as
//! its own magnification of the whole page, and the page never hears of it.
//! Taken here before that, and handed to the page as a `commonty-pinch`
//! where the pointer is: only what listens for it zooms (a photo,
//! app/web/shared/photo/look.js), the app itself never.
#[cfg(target_os = "linux")]
use gtk::{gdk, prelude::*};

#[cfg(target_os = "linux")]
pub(crate) fn watch(app: &tauri::AppHandle) {
    use tauri::Manager;
    let Some(window) = app.get_webview_window("main") else { return };
    let page = window.clone();
    let _ = window.with_webview(move |platform| {
        platform.inner().connect_event(move |_, event| {
            let Some(pinch) = event.downcast_ref::<gdk::EventTouchpadPinch>() else { return gtk::glib::Propagation::Proceed };
            let _ = page.eval(told(pinch.as_ref().phase.into(), pinch.position(), pinch.scale()));
            gtk::glib::Propagation::Stop
        });
    });
}

/// What the page is told: whether the pinch begins, and how much wider the
/// fingers are than they were then
#[cfg(target_os = "linux")]
fn told(phase: gdk::ffi::GdkTouchpadGesturePhase, (x, y): (f64, f64), scale: f64) -> String {
    let begins = phase == gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_BEGIN;
    let scale = if scale.is_finite() && scale > 0.0 { scale } else { 1.0 };
    format!(
        "document.elementFromPoint({x:.1}, {y:.1})?.dispatchEvent(new CustomEvent('commonty-pinch', {{ bubbles: true, detail: {{ begins: {begins}, scale: {scale:.4}, clientX: {x:.1}, clientY: {y:.1} }} }}))"
    )
}

/// For the walk: a pinch as the touchpad's own events, through GTK, at a
/// place of the web view
#[cfg(target_os = "linux")]
pub(crate) fn made(app: &tauri::AppHandle, x: f64, y: f64, scale: f64) {
    use gtk::glib::translate::{IntoGlib, ToGlibPtr};
    use tauri::Manager;
    let Some(window) = app.get_webview_window("main") else { return };
    let _ = window.with_webview(move |platform| {
        let view = platform.inner();
        let Some(win) = view.window() else { return };
        let pointer = win.display().default_seat().and_then(|s| s.pointer());
        let steps = 10;
        for i in 0..=steps + 1 {
            let mut event = gdk::Event::new(gdk::EventType::TouchpadPinch);
            event.set_device(pointer.as_ref());
            let raw: *mut gdk::ffi::GdkEvent = event.to_glib_none().0;
            // SAFETY: the event was made with this type above, and is ours alone
            let p = unsafe { &mut *raw.cast::<gdk::ffi::GdkEventTouchpadPinch>() };
            debug_assert_eq!(p.type_, gdk::EventType::TouchpadPinch.into_glib());
            p.window = win.to_glib_full();
            p.phase = match i {
                0 => gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_BEGIN,
                i if i > steps => gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_END,
                _ => gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE,
            } as i8;
            p.n_fingers = 2;
            (p.x, p.y) = (x, y);
            p.scale = 1.0 + (scale - 1.0) * f64::from(i.min(steps)) / f64::from(steps);
            gtk::main_do_event(&mut event);
        }
    });
}

#[cfg(not(target_os = "linux"))]
pub(crate) fn watch(_app: &tauri::AppHandle) {}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_told_numbers_only() {
        let said = told(gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_BEGIN, (10.0, 20.5), 1.0);
        assert!(said.starts_with("document.elementFromPoint(10.0, 20.5)?."), "{said}");
        assert!(said.contains("begins: true, scale: 1.0000,"), "{said}");
        for odd in [f64::NAN, f64::INFINITY, 0.0, -2.0] {
            assert!(told(gdk::ffi::GDK_TOUCHPAD_GESTURE_PHASE_UPDATE, (1.0, 1.0), odd).contains("begins: false, scale: 1.0000,"));
        }
    }
}

//! The title bar's buttons on Linux. The app's own GTK (built by Nix) cannot
//! read the desktop's button layout and falls back to GNOME's default,
//! close alone. Where that fallback is what GTK has,
//! the app sets minimize, maximize and close; a layout the desktop gave is
//! kept. Called on the main thread once GTK is up, before the event loop
//! first draws the window
#[allow(unused_imports)]
use crate::services::prelude::*;

/// GNOME's and GTK's defaults with close alone, which mean nobody chose one
#[cfg(target_os = "linux")]
const FALLBACKS: &[&str] = &["", "menu:close", "appmenu:close", ":close"];

#[cfg(target_os = "linux")]
pub fn buttons() {
    use std::ffi::{c_char, c_void, CStr};
    use std::ptr::{null, null_mut};

    // GTK and GLib are linked already, through the window's own crates
    unsafe extern "C" {
        fn gtk_settings_get_default() -> *mut c_void;
        fn g_object_get(object: *mut c_void, first: *const c_char, ...);
        fn g_object_set(object: *mut c_void, first: *const c_char, ...);
        fn g_free(mem: *mut c_void);
    }
    const KEY: &CStr = c"gtk-decoration-layout";
    const LAYOUT: &CStr = c":minimize,maximize,close";

    let read = |settings: *mut c_void| -> String {
        let mut v: *mut c_char = null_mut();
        // a string property comes back as a copy the caller frees
        unsafe {
            g_object_get(settings, KEY.as_ptr(), &mut v as *mut *mut c_char, null::<c_char>());
            if v.is_null() {
                return String::new();
            }
            let s = CStr::from_ptr(v).to_string_lossy().into_owned();
            g_free(v.cast());
            s
        }
    };
    let settings = unsafe { gtk_settings_get_default() };
    if settings.is_null() {
        eprintln!("title bar: no GTK settings, buttons left as they are");
        return;
    }
    let was = read(settings);
    if !FALLBACKS.contains(&was.as_str()) {
        eprintln!("title bar: the desktop's layout {was:?}");
        return;
    }
    unsafe { g_object_set(settings, KEY.as_ptr(), LAYOUT.as_ptr(), null::<c_char>()) };
    eprintln!("title bar: {was:?} set to {:?}", read(settings));
}

#[cfg(not(target_os = "linux"))]
pub fn buttons() {}

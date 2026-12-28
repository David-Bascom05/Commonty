//! The person's hand in the system's own dialogs for files, for the walk:
//! where to save, and which file to take; each
//! it is a window of GTK's beside the app's, which the page's steps cannot reach
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The dialog about to be on the screen is answered as a person would, until
/// it is gone: a press, and another a while later (it takes no Save while it
/// reads a folder), and yes where it asks whether to replace a file.
/// `Some(folder)`: that folder and Save; `Some(file)`: that file and Open;
/// `None`: Cancel. Its picture is `name`'s
pub fn answer(folder: Option<PathBuf>, name: &'static str) {
    std::thread::spawn(move || {
        let mut seen = false;
        for turn in 0..150 {
            std::thread::sleep(std::time::Duration::from_millis(200));
            let (folder, (say, said)) = (folder.clone(), std::sync::mpsc::channel());
            // (looked at before anything is pressed)
            let press = seen && turn % 10 == 0;
            on_gtk(move || { let _ = say.send(hand(folder.as_deref(), press)); });
            let there = said.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false);
            if seen && !there { return; }
            if there && !seen {
                std::thread::sleep(std::time::Duration::from_millis(400));
                crate::walk::shot(name);
            }
            seen |= there;
        }
        eprintln!("walk: {}", if seen { "the system's dialog for files did not close" } else { "no system dialog for files came" });
    });
}

// `f` on GTK's thread. By GLib itself: while the question whether to replace a
// file is open its loop runs inside the window's, which takes nothing then
fn on_gtk(f: impl FnOnce() + Send + 'static) {
    unsafe extern "C" fn run(f: *mut c_void) -> c_int {
        // SAFETY: the box made below, given to this one call
        let f = unsafe { Box::from_raw(f.cast::<Box<dyn FnOnce() + Send>>()) };
        f();
        0
    }
    let f: Box<dyn FnOnce() + Send> = Box::new(f);
    // SAFETY: may be called from any thread; `run` answers 0, so it is called once
    unsafe { g_idle_add(run, Box::into_raw(Box::new(f)).cast()) };
}

#[repr(C)]
struct List { data: *mut c_void, next: *mut List, prev: *mut List }
// GTK and GLib are linked already, through the window's own crates
unsafe extern "C" {
    fn gtk_window_list_toplevels() -> *mut List;
    fn g_list_free(l: *mut List);
    fn g_free(p: *mut c_void);
    fn g_idle_add(f: unsafe extern "C" fn(*mut c_void) -> c_int, data: *mut c_void) -> u32;
    fn g_type_name_from_instance(i: *mut c_void) -> *const c_char;
    fn gtk_widget_get_mapped(w: *mut c_void) -> c_int;
    fn gtk_file_chooser_set_current_folder(c: *mut c_void, f: *const c_char) -> c_int;
    fn gtk_file_chooser_get_current_folder(c: *mut c_void) -> *mut c_char;
    fn gtk_file_chooser_set_filename(c: *mut c_void, f: *const c_char) -> c_int;
    fn gtk_file_chooser_get_filename(c: *mut c_void) -> *mut c_char;
    fn gtk_dialog_response(d: *mut c_void, response: c_int);
}
const ACCEPT: c_int = -3;
const CANCEL: c_int = -6;

// whether the dialog is open; when it is, the next thing is done in it. On the main thread
fn hand(folder: Option<&Path>, press: bool) -> bool {
    // SAFETY: GTK's own calls, on its thread, on widgets it lists as alive
    unsafe {
        let all = gtk_window_list_toplevels();
        let (mut l, mut dialog, mut replace) = (all, None, None);
        while !l.is_null() {
            let w = (*l).data;
            let kind = g_type_name_from_instance(w);
            if !kind.is_null() && gtk_widget_get_mapped(w) != 0 {
                match CStr::from_ptr(kind).to_bytes() { b"GtkFileChooserDialog" => dialog = Some(w), b"GtkMessageDialog" => replace = Some(w), _ => {} }
            }
            l = (*l).next;
        }
        g_list_free(all);
        let Some(dialog) = dialog else { return false };
        if let Some(q) = replace { gtk_dialog_response(q, ACCEPT); return true; }
        let Some(folder) = folder else {
            if press { gtk_dialog_response(dialog, CANCEL); }
            return true;
        };
        let file = folder.is_file();
        let now = if file { gtk_file_chooser_get_filename(dialog) } else { gtk_file_chooser_get_current_folder(dialog) };
        let there = !now.is_null() && CStr::from_ptr(now).to_bytes() == folder.as_os_str().as_bytes();
        g_free(now.cast());
        if !there {
            if let Ok(f) = CString::new(folder.as_os_str().as_bytes()) {
                if file { gtk_file_chooser_set_filename(dialog, f.as_ptr()); } else { gtk_file_chooser_set_current_folder(dialog, f.as_ptr()); }
            }
        } else if press { gtk_dialog_response(dialog, ACCEPT); }
        true
    }
}

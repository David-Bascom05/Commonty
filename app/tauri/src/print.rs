//! A message on paper (docs/design/email.md, Printing).
//!
//! The message's frame keeps its limits: it cannot print. What is printed is a
//! page of its own, made by the app (`message::print_page`): a heading and the
//! message as it was cleaned. It stands in a window of its own that can do
//! nothing: no script runs in it, no capability names it, so no command
//! answers it; its page is given out once, to it alone, under a policy that
//! loads nothing but the pictures written into it; and it goes nowhere else.
//! The app prints it through the web view's own print call.
//!
//! On Linux the window is never seen: the system's print dialog is one of its
//! own. On Windows the dialog is drawn inside the window and on macOS it hangs
//! from it, so there the window shows, and the person closes it.
use crate::device::Device;
use commonty_app_core::message::PRINT_POLICY;
use commonty_app_device::sitting::{OfSitting, Sitting};
use std::sync::atomic::{AtomicU64, Ordering};
use tauri::http::{Response, StatusCode};
use tauri::webview::{NewWindowResponse, PageLoadEvent};
use tauri::Manager;

/// What the windows for printing are called, with a number behind it
const LABEL: &str = "print-";
/// How soon after a lock the window is gone, at most
const LOOK: std::time::Duration = std::time::Duration::from_millis(200);

/// Round the text on every sheet, in millimetres: as `PRINT_STYLE` has it
#[cfg(target_os = "linux")]
const MARGIN: f64 = 16.0;

/// The page that waits for its window. In the device's memory: a lock drops it
#[derive(Default)]
pub struct Waits(Option<Page>);
impl OfSitting for Waits {
    const APP: &'static str = "mail";
}

pub struct Page {
    window: String,
    place: String,
    html: String,
}

impl Waits {
    /// The page, once, to the window it was made for
    fn give(&mut self, window: &str, path: &str) -> Option<String> {
        self.0.take_if(|p| p.window == window && p.place == path.trim_start_matches('/')).map(|p| p.html)
    }

    pub const fn none() -> Waits {
        Waits(None)
    }
}

static COUNT: AtomicU64 = AtomicU64::new(0);

/// `f` with what waits: the sitting's, or the walk's, which has none
fn waits<R>(s: Option<&Sitting>, f: impl FnOnce(&mut Waits) -> R) -> Option<R> {
    match s {
        Some(s) => s.memory(f),
        None if crate::walk::on() => Some(f(&mut crate::walk::PRINTS.lock().unwrap_or_else(|e| e.into_inner()))),
        None => None,
    }
}

/// Whether a window is one for printing: the app's own rules for its window
/// (closing locks) are not for it
pub fn is_one(label: &str) -> bool {
    label.starts_with(LABEL)
}

/// All of them gone, and what waited with them
pub fn close(app: &tauri::AppHandle) {
    waits(app.state::<Device>().this_sitting().as_ref(), |w| w.0 = None);
    for (label, w) in app.webview_windows() {
        if is_one(&label) {
            gone(&w);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn gone(w: &tauri::WebviewWindow) {
    let _ = w.destroy();
}

/// The system's dialogs for printing that are open; on the window's thread
#[cfg(target_os = "linux")]
fn dialogs() -> Vec<gtk::Dialog> {
    use gtk::prelude::*;
    let all = gtk::Window::list_toplevels().into_iter();
    all.filter(|t| t.type_().name() == "GtkPrintUnixDialog" && t.is_visible()).filter_map(|t| t.downcast().ok()).collect()
}

/// Whether one is open (the walk's question)
#[cfg(target_os = "linux")]
pub fn asking() -> bool {
    let (tell, told) = std::sync::mpsc::channel();
    gtk::glib::MainContext::default().invoke(move || {
        let _ = tell.send(!dialogs().is_empty());
    });
    told.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(false)
}

/// The system's dialog holds up the window's thread while it is open, and
/// needs the page until it is answered: so it is called off first
#[cfg(target_os = "linux")]
fn gone(w: &tauri::WebviewWindow) {
    let window = w.clone();
    gtk::glib::MainContext::default().invoke(move || {
        use gtk::prelude::*;
        let open = dialogs();
        open.iter().for_each(|d| d.response(gtk::ResponseType::Cancel));
        // (else what ends the dialog ends the window: `on_paper`)
        if open.is_empty() {
            let _ = window.destroy();
        }
    });
}

/// What a window that asks for `path` is answered
pub fn scheme(app: &tauri::AppHandle, window: &str, path: &str) -> Response<Vec<u8>> {
    answer(waits(app.state::<Device>().this_sitting().as_ref(), |w| w.give(window, path)).flatten())
}

fn answer(page: Option<String>) -> Response<Vec<u8>> {
    let status = if page.is_some() { StatusCode::OK } else { StatusCode::NOT_FOUND };
    let mut r = Response::new(page.unwrap_or_default().into_bytes());
    *r.status_mut() = status;
    for (name, value) in [("content-type", "text/html; charset=utf-8"), ("content-security-policy", PRINT_POLICY), ("cache-control", "no-store"), ("referrer-policy", "no-referrer"), ("x-content-type-options", "nosniff")] {
        r.headers_mut().insert(name, tauri::http::HeaderValue::from_static(value));
    }
    r
}

/// `html` in a window of its own, and that printed. Goes with the sitting it
/// was read in (the walk alone has none)
pub fn start(app: &tauri::AppHandle, html: String, s: Option<&Sitting>) -> Result<(), String> {
    close(app);
    let label = format!("{LABEL}{}", COUNT.fetch_add(1, Ordering::SeqCst));
    let mut place = [0u8; 16];
    getrandom::getrandom(&mut place).map_err(|e| e.to_string())?;
    let place: String = place.iter().map(|b| format!("{b:02x}")).collect();
    let url: tauri::Url = format!("print://localhost/{place}").parse().map_err(|e| format!("{e}"))?;
    waits(s, |w| w.0 = Some(Page { window: label.clone(), place: place.clone(), html })).ok_or("the app is locked")?;
    let window = tauri::WebviewWindowBuilder::new(app, &label, tauri::WebviewUrl::CustomProtocol(url))
        .title("Print")
        .inner_size(820.0, 900.0)
        .visible(cfg!(not(target_os = "linux")))
        .skip_taskbar(cfg!(target_os = "linux"))
        .disable_javascript()
        // (`http://print.localhost` on Windows)
        .on_navigation(move |to| to.path().trim_start_matches('/') == place && (to.scheme() == "print" || to.host_str() == Some("print.localhost")))
        .on_new_window(|_, _| NewWindowResponse::Deny)
        .on_download(|_, _| false)
        .on_page_load(|w, p| {
            if matches!(p.event(), PageLoadEvent::Finished) {
                on_paper(&w);
            }
        })
        .build()
        .map_err(|e| {
            waits(s, |w| w.0 = None);
            format!("the print window did not open: {e}")
        })?;
    // locked: what was open is seen no more, here too
    let Some(s) = s else { return Ok(()) };
    let (app, began, its) = (app.clone(), s.stands(), window.clone());
    let looks = s.device().behind(Waits::APP, move |s| {
        while app.get_webview_window(&label).is_some() {
            if began.is_none() || s.stands() != began {
                gone(&its);
                return;
            }
            std::thread::sleep(LOOK);
        }
    });
    if !looks {
        gone(&window);
        return Err("the app is locked".into());
    }
    Ok(())
}

#[cfg(not(target_os = "linux"))]
fn on_paper(w: &tauri::WebviewWindow) {
    if let Err(e) = w.print() {
        eprintln!("print: the dialog did not open: {e}");
    }
}

// the system's dialog, and the window gone when the printer has it all
#[cfg(target_os = "linux")]
fn on_paper(w: &tauri::WebviewWindow) {
    use webkit2gtk::{PrintOperation, PrintOperationExt, PrintOperationResponse};
    let window = w.clone();
    let asked = w.with_webview(move |platform| {
        let op = PrintOperation::new(&platform.inner());
        // WebKit takes the margins from here, not from the page's own style
        let sheet = gtk::PageSetup::new();
        sheet.set_top_margin(MARGIN, gtk::Unit::Mm);
        sheet.set_bottom_margin(MARGIN, gtk::Unit::Mm);
        sheet.set_left_margin(MARGIN, gtk::Unit::Mm);
        sheet.set_right_margin(MARGIN, gtk::Unit::Mm);
        op.set_page_setup(&sheet);
        let (done, failed) = (window.clone(), window.clone());
        op.connect_finished(move |_| {
            let _ = done.destroy();
        });
        op.connect_failed(move |_, e| {
            eprintln!("print: {e}");
            let _ = failed.destroy();
        });
        // the walk has nobody to answer a dialog: into a file
        if let Some(file) = crate::walk::prints_to() {
            let to = gtk::PrintSettings::new();
            to.set_printer("Print to File");
            to.set(gtk::PRINT_SETTINGS_OUTPUT_FILE_FORMAT.as_str(), Some("pdf"));
            to.set(gtk::PRINT_SETTINGS_OUTPUT_URI.as_str(), Some(&format!("file://{}", file.display())));
            op.set_print_settings(&to);
            op.print();
            return;
        }
        let over = window.app_handle().get_webview_window("main").and_then(|m| m.gtk_window().ok());
        if op.run_dialog(over.as_ref()) == PrintOperationResponse::Cancel {
            let _ = window.destroy();
        }
    });
    if let Err(e) = asked {
        eprintln!("print: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // its window gets the page once; no other window, no other place, not twice
    #[test]
    fn the_page_is_given_once_and_to_its_window_alone() {
        let mut w = Waits(Some(Page { window: "print-7".into(), place: "abc".into(), html: "<p>secret</p>".into() }));
        for (label, path) in [("main", "/abc"), ("print-6", "/abc"), ("print-7", "/"), ("print-7", "/abcd")] {
            let r = answer(w.give(label, path));
            assert!(r.status() == StatusCode::NOT_FOUND && r.body().is_empty(), "{label} {path}");
        }
        let r = answer(w.give("print-7", "/abc"));
        assert_eq!((r.status(), r.body().as_slice()), (StatusCode::OK, &b"<p>secret</p>"[..]));
        assert_eq!(r.headers()["content-security-policy"], PRINT_POLICY);
        assert_eq!(answer(w.give("print-7", "/abc")).status(), StatusCode::NOT_FOUND);
    }

    // a command is answered only to a window some capability names
    #[test]
    fn no_command_answers_the_window() {
        let all = std::fs::read_dir(concat!(env!("CARGO_MANIFEST_DIR"), "/capabilities")).unwrap();
        for file in all {
            let c: serde_json::Value = serde_json::from_slice(&std::fs::read(file.unwrap().path()).unwrap()).unwrap();
            assert_eq!(c["windows"], serde_json::json!(["main"]));
            assert!(c.get("webviews").is_none());
        }
        assert!(!is_one("main") && is_one("print-0"));
    }
}

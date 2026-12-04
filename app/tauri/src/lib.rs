//! The Commonty app (docs/design/app.md): a window that runs only the app's
//! own pages and asks the app for a few narrow things
mod account;
mod background;
mod boxes;
mod commands;
mod device;
mod devkey;
mod mail;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
#[cfg(test)]
mod e2e_mail;
mod net;
mod oslock;
mod signin;
mod frametest;
mod smoke;
#[cfg(desktop)]
mod updater;
mod walk;

use commonty_app_core::lock::Why;
use device::Device;
use std::sync::Arc;
use std::time::Duration;
use tauri::{Manager, WindowEvent};

/// The index of a link clicked in the mail frame. The frame's document holds
/// only placeholders, `#m<nonce>-<index>` (core message.rs), never a target
fn link_index(url: &tauri::Url) -> Option<usize> {
    if url.scheme() != "about" || url.path() != "srcdoc" {
        return None;
    }
    let (nonce, index) = url.fragment()?.strip_prefix('m')?.split_once('-')?;
    let ok = nonce.len() == 16 && nonce.bytes().all(|b| b.is_ascii_hexdigit()) && index.bytes().all(|b| b.is_ascii_digit());
    ok.then(|| index.parse().ok()).flatten()
}

/// A link clicked in the mail frame goes nowhere; the page is told which, by
/// its place alone, and asks the person before the app opens the real link
/// (the mail command's openLink). Every other navigation goes on as before.
/// WebKit on Linux and Mac asks about the frame's own navigations; WebView2
/// does not, so on Windows a click there stays a dead link
fn mail_link_click<R: tauri::Runtime>(webview: &tauri::Webview<R>, url: &tauri::Url) -> bool {
    let Some(index) = link_index(url) else {
        return true;
    };
    let _ = webview.eval(format!("window.dispatchEvent(new CustomEvent('mail-link', {{ detail: {index} }}))"));
    false
}

type Handler = Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync>;

/// The window's commands; with `--walk`, the same names answered from the
/// walk's made-up account (walk.rs)
fn handler() -> Handler {
    if walk::on() {
        return Box::new(walk::handle);
    }
    Box::new(tauri::generate_handler![
        commands::status,
        commands::list_things,
        commands::open_thing,
        commands::unlock,
        commands::lock,
        commands::activity,
        commands::sign_in,
        commands::manage,
        commands::mail,
        commands::set_setting,
        commands::my_boxes,
        commands::rename_box,
        commands::remove_box,
        commands::storage_usage,
        commands::admin,
    ])
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_the_mail_frames_placeholders_are_links() {
        let at = |u: &str| super::link_index(&u.parse().unwrap());
        assert_eq!(at("about:srcdoc#m0123456789abcdef-3"), Some(3));
        assert_eq!(at("about:srcdoc#m0123456789abcdef-x"), None);
        assert_eq!(at("about:srcdoc#m0123-3"), None);
        assert_eq!(at("about:blank#m0123456789abcdef-3"), None);
        assert_eq!(at("https://example.com/#m0123456789abcdef-3"), None);
        assert_eq!(at("tauri://localhost/index.html"), None);
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let context = tauri::generate_context!();
    if std::env::args().any(|a| a == "--audit") {
        let problems = smoke::audit(context.config());
        for p in &problems {
            eprintln!("audit: {p}");
        }
        std::process::exit(if problems.is_empty() { 0 } else { 1 });
    }
    smoke::start();
    frametest::start();
    walk::start();
    // the dialogs and the browser are asked for from Rust only: no
    // capability grants the window their commands
    let builder = background::plugins(tauri::Builder::default())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri::plugin::Builder::<tauri::Wry, ()>::new("mail-links").on_navigation(mail_link_click).build());
    #[cfg(desktop)]
    let builder = builder.plugin(updater::plugin());
    builder
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let device = Device::open(&dir);
            let settings = device.settings();
            background::apply(app.handle(), &settings);
            app.manage(device);

            #[cfg(desktop)]
            {
                background::tray(app)?;
                let started_hidden = std::env::args().any(|a| a == background::BACKGROUND_ARG);
                if started_hidden && settings.background {
                    if let Some(w) = app.get_webview_window("main") {
                        w.hide()?;
                    }
                }
            }

            let handle = app.handle().clone();
            oslock::watch(Arc::new(move || {
                handle.state::<Device>().lock(Why::SystemLocked)
            }));
            frametest::run(app.handle().clone());
            walk::run(app.handle().clone());
            #[cfg(desktop)]
            updater::start(app.handle().clone());
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                let device = handle.state::<Device>();
                device.tick();
                // a sync every few minutes, and at once on a new network
                device.sync_if_due(net::network_now());
            });
            Ok(())
        })
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                let device = window.state::<Device>();
                device.lock(Why::WindowClosed);
                // with background on, closing hides to the tray, locked
                if cfg!(desktop) && device.settings().background {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
            // a phone app off the screen is closed, as far as the lock goes
            #[cfg(mobile)]
            WindowEvent::Focused(false) => window.state::<Device>().lock(Why::WindowClosed),
            _ => {}
        })
        .invoke_handler(handler())
        .run(context)
        .expect("the app could not start");
}

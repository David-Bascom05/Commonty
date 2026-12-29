//! Running in the background and starting with the computer, each a
//! setting (docs/design/app.md, Using it). Desktop only: phones run apps
//! their own way
#[allow(unused_imports)]
use crate::services::prelude::*;
#[cfg(desktop)]
use commonty_app_device::device::Device;
#[cfg(desktop)]
use commonty_app_core::lock::Why;
use commonty_app_core::settings::Settings;
use tauri::{AppHandle, Runtime};
#[cfg(desktop)]
use tauri::Manager;

/// What the app is started with by the computer: no window until asked
#[cfg(desktop)]
pub const BACKGROUND_ARG: &str = "--background";

#[cfg(desktop)]
pub fn plugins<R: Runtime>(b: tauri::Builder<R>) -> tauri::Builder<R> {
    b.plugin(tauri_plugin_autostart::init(
        tauri_plugin_autostart::MacosLauncher::LaunchAgent,
        Some(vec![BACKGROUND_ARG]),
    ))
}

#[cfg(mobile)]
pub fn plugins<R: Runtime>(b: tauri::Builder<R>) -> tauri::Builder<R> {
    b
}

/// Make the system's start-at-login match the setting
pub fn apply<R: Runtime>(app: &AppHandle<R>, settings: &Settings) {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;
        let auto = app.autolaunch();
        let now = auto.is_enabled().unwrap_or(false);
        let done = match (settings.autostart, now) {
            (true, false) => auto.enable(),
            (false, true) => auto.disable(),
            _ => Ok(()),
        };
        if let Err(e) = done {
            eprintln!("start with the computer: {e}");
        }
    }
    #[cfg(mobile)]
    let _ = (app, settings);
}

/// What waits to be sent goes first, within BEFORE_CLOSE
#[cfg(desktop)]
pub fn quit(app: &AppHandle) {
    let d = app.state::<Device>();
    d.send_before_close(commonty_app_device::send::BEFORE_CLOSE);
    d.locking.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    app.exit(0)
}

/// The tray icon: open, lock, quit
#[cfg(desktop)]
pub fn tray(app: &tauri::App) -> tauri::Result<()> {
    use tauri::menu::{Menu, MenuItem};
    use tauri::tray::TrayIconBuilder;
    let open = MenuItem::with_id(app, "open", "Open Commonty", true, None::<&str>)?;
    let lock = MenuItem::with_id(app, "lock", "Lock", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &lock, &quit])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("Commonty")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show(app),
            // off the main thread: a program's request under way may hold
            // the state, and the window never waits on it
            "lock" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    if !crate::leaving::asks(&app, "lock") {
                        app.state::<Device>().lock(Why::Asked)
                    }
                });
            }
            "quit" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    if !crate::leaving::asks(&app, "quit") {
                        crate::background::quit(&app)
                    }
                });
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    // the macOS menu bar takes black on clear and tints it itself
    #[cfg(target_os = "macos")]
    {
        tray = tray.icon_templated(tauri::include_image!("icons/tray-template.png"));
    }
    tray.build(app)?;
    Ok(())
}

/// A link handed to the running app: kept by the device until the window
/// takes it, and the window told
#[cfg(desktop)]
pub fn opened(app: &AppHandle, link: &str) {
    let Some(o) = commonty_app_core::commands::opened(link) else { return };
    // a second start may come before the first has opened its device
    let mut waits = 20;
    while app.try_state::<Device>().is_none() && waits > 0 {
        std::thread::sleep(std::time::Duration::from_millis(50));
        waits -= 1;
    }
    let Some(device) = app.try_state::<Device>() else { return };
    *device.opened.lock().unwrap_or_else(|e| e.into_inner()) = Some(o);
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.eval("window.dispatchEvent(new Event('commonty-link'));");
    }
}

/// `show`, for a second start of the app (device's instance.rs): true once the
/// main thread has done it, so a window thread that hangs does not answer.
#[cfg(desktop)]
pub fn came_up(app: &AppHandle) -> bool {
    let (done, was_done) = std::sync::mpsc::channel();
    let handle = app.clone();
    app.run_on_main_thread(move || {
        show(&handle);
        let _ = done.send(());
    })
    .is_ok()
        && was_done.recv_timeout(std::time::Duration::from_millis(1500)).is_ok()
}

/// What a second start says when the first one holds the app's folder and does
/// not answer; then this process ends. "Close it" is offered only for a process
/// that is certainly this app, and starts the app again.
#[cfg(desktop)]
pub fn unanswered(app: &AppHandle, running: Option<commonty_app_device::instance::Running>) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.hide();
    }
    let buttons = if running.is_some() { MessageDialogButtons::OkCancelCustom("Close it".into(), "Cancel".into()) } else { MessageDialogButtons::Ok };
    let handle = app.clone();
    app.dialog()
        .message("Commonty is already running but does not answer. Close it and start it again.")
        .title("Commonty")
        .buttons(buttons)
        .show(move |close| {
            if close && running.is_some_and(|r| r.end()) {
                handle.restart();
            }
            handle.exit(0);
        });
}

#[cfg(desktop)]
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

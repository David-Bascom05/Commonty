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

/// The tray icon: open, lock, quit
#[cfg(desktop)]
pub fn tray<R: Runtime>(app: &tauri::App<R>) -> tauri::Result<()> {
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
                std::thread::spawn(move || app.state::<Device>().lock(Why::Asked));
            }
            // what waits to be sent goes first, within BEFORE_CLOSE
            "quit" => {
                let app = app.clone();
                std::thread::spawn(move || {
                    let d = app.state::<Device>();
                    d.send_before_close(commonty_app_device::send::BEFORE_CLOSE);
                    d.locking.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                    app.exit(0)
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

#[cfg(desktop)]
pub fn show<R: Runtime>(app: &AppHandle<R>) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

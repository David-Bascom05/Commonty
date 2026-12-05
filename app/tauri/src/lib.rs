//! The Commonty app (docs/design/app.md): a window that runs only the app's
//! own pages and asks the app for a few narrow things
mod account;
mod background;
mod boxes;
mod commands;
mod device;
mod devkey;
mod git;
mod gitworld;
mod mail;
// the admin's command runs on Linux and Mac only
#[cfg(all(test, unix))]
mod e2e;
#[cfg(all(test, unix))]
mod e2e_mail;
#[cfg(all(test, unix))]
mod e2e_git;
mod net;
mod online;
mod oslock;
mod signin;
mod frametest;
mod headless;
mod smoke;
mod titlebar;
#[cfg(any(desktop, target_os = "android"))]
mod updater;
#[cfg(target_os = "android")]
mod android;
mod walk;

use commonty_app_core::lock::Why;
use device::Device;
use std::sync::Arc;
use std::time::Duration;
use tauri::{Manager, WindowEvent};

type Handler = Box<dyn Fn(tauri::ipc::Invoke) -> bool + Send + Sync>;

/// The window's commands; with `--walk` or `--frame-test`, the same names
/// answered from the walk's made-up account (walk.rs, frametest.rs)
fn handler() -> Handler {
    if frametest::on() {
        return Box::new(frametest::handle);
    }
    if walk::on() {
        return Box::new(walk::handle);
    }
    let real: Handler = Box::new(tauri::generate_handler![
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
        commands::try_now,
        commands::change_pin,
        commands::add_box,
        commands::git,
        commands::scan_code,
    ]);
    // the phone's walk begins once the app's context is there (setup)
    #[cfg(target_os = "android")]
    return Box::new(move |invoke| if walk::on() { walk::handle(invoke) } else { real(invoke) });
    #[cfg(not(target_os = "android"))]
    real
}

/// Phones: mail the boxes hold is taken in after each sync, and a
/// notification says how many arrived while the app is not in front. The
/// app stays unlocked off the screen for the idle window (the same setting
/// as on computers), with the phone's "Commonty is unlocked" notification
/// while it is, so these syncs run
#[cfg(target_os = "android")]
fn new_mail(_: &tauri::AppHandle, device: &Device) {
    android::new_mail(|| device.take_in_mail());
}

#[cfg(not(target_os = "android"))]
fn new_mail(_: &tauri::AppHandle, _: &Device) {}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // --walk and --frame-test: an Xvfb and folders of their own, or no start
    headless::isolate();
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
        .plugin(tauri_plugin_opener::init());
    #[cfg(desktop)]
    let builder = builder.plugin(updater::plugin());
    builder
        .setup(|app| {
            titlebar::buttons();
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
            #[cfg(target_os = "android")]
            {
                walk::start_android();
                android::keystore_test();
                android::background_test();
            }
            walk::run(app.handle().clone());
            #[cfg(any(desktop, target_os = "android"))]
            updater::start(app.handle().clone());
            // the phone keeps the app running while it is unlocked, and no longer
            #[cfg(target_os = "android")]
            {
                let handle = app.handle().clone();
                std::thread::spawn(move || loop {
                    if !android::testing() {
                        android::unlocked(handle.state::<Device>().is_unlocked());
                    }
                    std::thread::sleep(Duration::from_secs(1));
                });
            }
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                let device = handle.state::<Device>();
                device.tick();
                // a sync every few minutes, and at once on a new network
                if device.sync_if_due(net::network_now()) {
                    new_mail(&handle, &device);
                }
                // the page told when a service stops or starts answering
                if device.online.due(device::now()) {
                    if let Some(offline) = device.check_online() {
                        online::tell(&handle, offline);
                    }
                }
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let device = window.state::<Device>();
                device.lock(Why::WindowClosed);
                // with background on, closing hides to the tray, locked
                if cfg!(desktop) && device.settings().background {
                    api.prevent_close();
                    let _ = window.hide();
                }
            }
        })
        .invoke_handler(handler())
        .run(context)
        .expect("the app could not start");
}

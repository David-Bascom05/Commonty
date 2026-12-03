//! The Commonty app (docs/design/app.md): a window that runs only the app's
//! own pages and asks the app for a few narrow things
mod background;
mod commands;
mod device;
mod signin;
mod smoke;

use commonty_app_core::lock::Why;
use device::Device;
use std::time::Duration;
use tauri::{Manager, WindowEvent};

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
    tauri::Builder::default()
        .setup(|app| {
            let dir = app.path().app_data_dir()?;
            let device = Device::open(&dir);
            background::apply(app.handle(), &device.settings());
            app.manage(device);
            let handle = app.handle().clone();
            std::thread::spawn(move || loop {
                std::thread::sleep(Duration::from_secs(15));
                handle.state::<Device>().tick();
            });
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { .. } = event {
                window.state::<Device>().lock(Why::WindowClosed);
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::status,
            commands::list_things,
            commands::open_thing,
            commands::unlock,
            commands::lock,
            commands::activity,
            commands::sign_in,
            commands::set_setting,
        ])
        .run(context)
        .expect("the app could not start");
}

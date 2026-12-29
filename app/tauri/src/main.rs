// no console window beside the app on Windows
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // started by Dictation as the engine's own process: the models, and nothing of the app
    if commonty_app_dictation::is_worker() {
        std::process::exit(commonty_app_dictation::worker_main());
    }
    // started by the desktop's own shortcut: it tells the running app, and nothing more
    #[cfg(target_os = "linux")]
    if commonty_app_dictation::is_press() {
        std::process::exit(commonty_app_dictation::press_main());
    }
    // the same program is the engine of AI's own models, in a process of its own (app/ai)
    if std::env::args_os().nth(1).is_some_and(|a| a == commonty_app_ai::ENGINE_FLAG) {
        std::process::exit(commonty_app_ai::engine_process());
    }
    commonty_app::run()
}

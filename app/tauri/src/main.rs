// no console window beside the app on Windows
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // started by Dictation as the engine's own process: the models, and nothing of the app
    if commonty_app_dictation::is_worker() {
        std::process::exit(commonty_app_dictation::worker_main());
    }
    commonty_app::run()
}

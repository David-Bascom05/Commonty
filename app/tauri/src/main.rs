// no console window beside the app on Windows
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // the same program is the engine of AI's own models, in a process of its own (app/ai)
    if std::env::args_os().nth(1).is_some_and(|a| a == commonty_app_ai::ENGINE_FLAG) {
        std::process::exit(commonty_app_ai::engine_process());
    }
    commonty_app::run()
}

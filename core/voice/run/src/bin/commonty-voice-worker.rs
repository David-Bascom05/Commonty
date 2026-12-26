//! The engine's process, started on its own (the app starts itself with a flag instead): for the tests
//! that run the real models under supervision.
fn main() {
    std::process::exit(commonty_voice_run::serve_worker());
}

//! The microphone service on the emulator (tests/android/walk.sh): a
//! debuggable build only, with `translate-run` in the app's folder. The real
//! service and microphone with the engine's scripted words (`translate-test`,
//! mic.rs), no account: the script grants the permission, presses the
//! notification's Stop and reads what this prints
use crate::{live, mic, Translate};
use commonty_app_device::android;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

fn wait(what: &str, done: impl Fn() -> bool) -> bool {
    for _ in 0..600 {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    eprintln!("translate test: never {what}");
    false
}

fn talk(t: &Arc<Translate>) -> bool {
    match t.start() {
        Ok(()) => wait("words", || t.text().is_some()),
        Err(e) => {
            eprintln!("translate test: {e}");
            false
        }
    }
}

pub fn run(dir: PathBuf) {
    let Some(flag) = android::files_dir().map(|d| d.join("translate-run")) else { return };
    if !flag.exists() || std::fs::remove_file(&flag).is_err() || !android::debuggable() {
        return;
    }
    std::thread::spawn(move || {
        let t = live(|| {
            let aside = |work: Box<dyn FnOnce() + Send>| {
                std::thread::spawn(work);
                true
            };
            mic::with(dir, Box::new(aside), Box::new(|| 0), Box::new(|| ()))
        });
        if !wait("on the screen", android::in_front) || !talk(t) {
            return;
        }
        eprintln!("translate test: heard");
        if !wait("stopped from the notification", || !t.running()) || !talk(t) {
            return;
        }
        eprintln!("translate test: heard again");
        // the phone's lock, as the device tells every service
        if wait("locked", android::phone_locked) {
            t.forget();
            eprintln!("translate test: locked, running {} words {}", t.running(), t.text().is_some());
        }
    });
}

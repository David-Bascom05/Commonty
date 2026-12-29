//! Dictation as the app runs it, in the GNOME session that tests/dictation/gnome.sh starts: a device of its own, its shortcut set up
//! as the button in Settings does, and what Settings shows written out for the script, which is the person. Anywhere else it does
//! nothing.
#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
#[path = "../src/keymap.rs"]
mod keymap;

#[cfg(target_os = "linux")]
fn main() {
    // the program is its own engine and the shortcut's command, as the app is
    if commonty_app_dictation::is_worker() {
        std::process::exit(commonty_app_dictation::worker_main());
    }
    if commonty_app_dictation::is_press() {
        std::process::exit(commonty_app_dictation::press_main());
    }
    let Some(models) = std::env::var_os("GNOME_SESSION_MODELS") else {
        println!("no GNOME session (tests/dictation/gnome.sh): nothing was tried");
        return;
    };
    // the window's part: its toolkit, on its thread
    gtk::init().unwrap();
    std::thread::spawn(move || {
        session(std::path::Path::new(&models));
        std::process::exit(0);
    });
    gtk::main();
}

#[cfg(target_os = "linux")]
fn session(models: &std::path::Path) {
    use commonty_app_dictation::DictationExt;
    use serde_json::{json, Value};
    commonty_app_dictation::layout_with(keymap::read);
    commonty_app_dictation::register();
    let tmp = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(models, tmp.path().join("dictation-models")).unwrap();
    let d = commonty_app_device::testing::alone(tmp.path());
    d.unlock(Some(commonty_app_device::testing::PIN)).unwrap();
    let ask = |a: Value| d.dictation(&a, |_, _, _| None);
    let mut last = String::new();
    // the person's part comes on standard input: an action for the window's command each line, or lock
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || for line in std::io::stdin().lines().map_while(Result::ok) {
        let _ = tx.send(line);
    });
    loop {
        let state = match ask(json!({ "do": "status" })) {
            Ok(s) => json!({ "status": s, "history": ask(json!({ "do": "history" })).unwrap_or_default(), "level": ask(json!({ "do": "level" })).map(|l| l["recording"].is_null()).unwrap_or(true) }),
            Err(e) => json!({ "error": e }),
        }.to_string();
        if state != last {
            println!("{state}");
            last = state;
        }
        match rx.recv_timeout(std::time::Duration::from_millis(100)) {
            Ok(l) if l == "lock" => {
                d.lock(commonty_app_core::lock::Why::Asked);
                println!("{}", json!({ "locked": true }));
            }
            Ok(l) if l == "unlock" => d.unlock(Some(commonty_app_device::testing::PIN)).map(drop).unwrap(),
            Ok(l) => println!("{}", json!({ "answer": ask(serde_json::from_str(&l).unwrap()).map_err(|e| json!({ "error": e })).unwrap_or_else(|e| e) })),
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(_) => return,
        }
    }
}

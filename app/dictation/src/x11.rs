//! The hotkey and typing on X11 (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): one thread holds the chord (`XGrabKey`), starts
//! the microphone on its press and, on its release, recognises, cleans up and
//! types the text into the window that has the keyboard, if the account's
//! rules allow dictating into that app. What cannot be typed (a character
//! with no key) is kept in history and typed nowhere: the clipboard layer is
//! not built yet. Wayland sessions have no X11 grab: the portal layer is its own.
use super::*;
use commonty_voice::pipeline::Mode;
use commonty_voice::typing;
use commonty_voice_typex::{hotkey::{Edge, Hotkey}, Typer};
use std::sync::atomic::AtomicBool;
use std::time::Duration;
use tauri::Manager;

static STARTED: AtomicBool = AtomicBool::new(false);

/// Starts the hotkey thread once; it waits for the device to be unlocked and for a display.
pub fn start_hotkey(app: tauri::AppHandle) {
    if std::env::var_os("DISPLAY").is_none() || STARTED.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(move || run(app));
}

fn run(app: tauri::AppHandle) {
    let mut held: Option<(String, Hotkey)> = None;
    let mut typer: Option<Typer> = None;
    loop {
        let device = app.state::<Device>();
        let Ok(id) = device.with_client(|c| Ok(c.device_key().public())).map(|k| hex::encode(k).chars().take(16).collect::<String>()) else {
            // locked: nothing is listened for
            held = None;
            std::thread::sleep(Duration::from_secs(2));
            continue;
        };
        let api = Api { files: &Own(&device), now: now(), device: &id, phone: false, mac: false };
        let (account, settings, _) = api.current();
        if held.as_ref().map(|h| h.0.as_str()) != Some(settings.hotkey.as_str()) {
            held = Hotkey::grab(None, &settings.hotkey).ok().map(|h| (settings.hotkey.clone(), h));
            if held.is_none() {
                std::thread::sleep(Duration::from_secs(10));
                continue;
            }
        }
        if typer.is_none() {
            typer = Typer::open(None).ok();
        }
        let Some((_, hk)) = held.as_mut() else { continue };
        match hk.next(Duration::from_millis(500)) {
            Some(Edge::Down) => {
                // the app that has the keyboard now: a password manager is never dictated into
                let target = typer.as_ref().and_then(|t| t.active_app());
                if account.mode_for(target.as_deref()).is_none() {
                    continue;
                }
                if let Err(e) = recorder().start(Kind::Dictation, settings.microphone.as_deref()) {
                    eprintln!("dictation: {e}");
                    continue;
                }
                *TARGET.lock().unwrap_or_else(|e| e.into_inner()) = target;
            }
            Some(Edge::Up) => {
                if recorder().recording().is_none() {
                    continue;
                }
                let target = TARGET.lock().unwrap_or_else(|e| e.into_inner()).take();
                // focus moved while it was recognised: shown in history, not typed
                let same = |t: &Typer| t.active_app() == target;
                match device.stop_recording(&api, &id, target.as_deref()) {
                    Ok(done) => {
                        let text = done["text"].as_str().unwrap_or("");
                        let mode = account.mode_for(target.as_deref()).unwrap_or(Mode::Raw);
                        if let Some(t) = typer.as_mut() {
                            if same(t) && !text.is_empty() {
                                if let Err(e) = t.type_plan(&typing::plan(text, mode)) {
                                    eprintln!("dictation: not typed: {e}");
                                }
                            }
                        }
                    }
                    Err(e) => eprintln!("dictation: {e}"),
                }
            }
            None => {}
        }
    }
}

/// The app the chord was pressed in, kept until it is released.
static TARGET: Mutex<Option<String>> = Mutex::new(None);

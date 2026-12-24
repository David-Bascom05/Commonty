//! The hotkey and typing on X11 (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting holds the chord
//! (`XGrabKey`), starts the microphone on its press and, on its release,
//! recognises, cleans up and types the text into the window that has the
//! keyboard, if the account's rules allow dictating into that app. The thread
//! ends with the sitting, and the grab with it. What cannot be typed (a
//! character with no key) is kept in history and typed nowhere: the clipboard
//! layer is not built yet. Wayland sessions have no X11 grab: the portal layer
//! is its own.
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::pipeline::Mode;
use commonty_voice::typing;
use commonty_voice_typex::hotkey::{Edge, Hotkey};
use commonty_voice_typex::Typer;
use std::time::Duration;

/// Begins the hotkey for this sitting, once, if there is an X display.
pub fn start_hotkey(device: &Device) {
    // a Wayland session has the portal layer (wayland.rs); a grab on Xwayland would only see X windows
    if std::env::var_os("DISPLAY").is_none() || std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return;
    }
    let Ok(s) = sitting(device) else { return };
    if s.memory(|l: &mut Live| std::mem::replace(&mut l.hotkey, true)) != Some(false) {
        return;
    }
    device.behind(APP, run);
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut held: Option<(String, Hotkey)> = None;
    let mut typer: Option<Typer> = None;
    // the app the chord was pressed in, until it is released
    let mut target: Option<String> = None;
    while sitting.now() {
        let own = Own::new(device);
        let api = Api { files: &own, now: now(), device: &id, phone: false, mac: false };
        let (account, settings, _) = api.current();
        if held.as_ref().map(|h| h.0.as_str()) != Some(settings.hotkey.as_str()) {
            held = Hotkey::grab(None, &settings.hotkey).ok().map(|h| (settings.hotkey.clone(), h));
            if held.is_none() {
                std::thread::sleep(Duration::from_secs(5));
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
                let now_in = typer.as_ref().and_then(|t| t.active_app());
                if account.mode_for(now_in.as_deref()).is_none() {
                    continue;
                }
                let Ok(rec) = recorder(device) else { continue };
                if let Err(e) = rec.start(Kind::Dictation, settings.microphone.as_deref()) {
                    eprintln!("dictation: {e}");
                    continue;
                }
                target = now_in;
            }
            Some(Edge::Up) => {
                let Ok(rec) = recorder(device) else { continue };
                if rec.recording().is_none() {
                    continue;
                }
                let app = target.take();
                match stop_recording(device, &api, &id, app.as_deref(), false) {
                    Ok(done) => {
                        let text = done["text"].as_str().unwrap_or("");
                        let mode = account.mode_for(app.as_deref()).unwrap_or(Mode::Raw);
                        // focus moved while it was recognised: shown in history, not typed
                        if let Some(t) = typer.as_mut() {
                            if t.active_app() == app && !text.is_empty() {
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
    // the sitting ended: a recording in the air is thrown away with its audio
    if let Ok(rec) = recorder_if_any(device) {
        rec.cancel();
    }
}

fn recorder_if_any(device: &Device) -> Result<Arc<Recorder>, String> {
    sitting(device)?.memory(|l: &mut Live| l.recorder.clone()).flatten().ok_or_else(|| "none".to_string())
}

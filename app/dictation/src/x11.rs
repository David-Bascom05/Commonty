//! The hotkey and typing on X11 (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting holds the chord
//! (`XGrabKey`), starts the microphone on its press and, on its release,
//! recognises, cleans up and types the text into the window that has the
//! keyboard, if the account's rules allow dictating into that app. The thread
//! ends with the sitting, and the grab with it. A character the layout has
//! no key for is typed by a key lent for a moment (typex). What goes wrong is
//! told in the window (`status`), not only logged. Wayland sessions have no X11
//! grab for native windows: the portal layer is its own (the next pull request).
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::pipeline::Mode;
use commonty_voice::session::{Action, Delivery, Session, State};
use commonty_voice::typing;
use commonty_voice_typex::hotkey::{Edge, Hotkey};
use commonty_voice_typex::Typer;
use std::time::Duration;

/// Begins the hotkey for this sitting, once, if there is an X display.
pub fn start_hotkey(device: &Device) {
    let Ok(s) = sitting(device) else { return };
    if std::env::var_os("DISPLAY").is_none() {
        hotkey_state(device, "This session has no X11 display, so the shortcut is not available");
        return;
    }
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
    let mut session: Session<Option<String>> = Session::new(1);
    let began = std::time::Instant::now();
    while sitting.now() {
        let own = Own::new(device);
        let api = Api { files: &own, now: now(), device: &id, phone: false, mac: false };
        let (account, settings, _) = api.current();
        if held.as_ref().map(|h| h.0.as_str()) != Some(settings.hotkey.as_str()) {
            held = Hotkey::grab(None, &settings.hotkey).ok().map(|h| (settings.hotkey.clone(), h));
            if held.is_none() {
                hotkey_state(device, &format!("{} could not be taken: another program holds it, or it is not a shortcut. Choose another in Settings.", settings.hotkey));
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        }
        if typer.is_none() {
            typer = Typer::open(None).ok();
        }
        hotkey_state(device, if typer.is_some() { "on" } else { "The shortcut is held, but this session does not let Dictation type (no XTEST)" });
        let Some((_, hk)) = held.as_mut() else { continue };
        let edge = hk.next(Duration::from_millis(500));
        let at = began.elapsed();
        // hold to talk, or tap to start and tap again to stop (session.rs): the rule is its own, tested alone
        let action = match edge {
            Some(Edge::Down) => {
                // the app that has the keyboard now: a password manager is never dictated into
                let now_in = typer.as_ref().and_then(|t| t.active_app());
                if session.state() == &State::Idle && account.mode_for(now_in.as_deref()).is_none() {
                    continue;
                }
                session.press(at, now_in)
            }
            Some(Edge::Up) => session.release(at),
            None => None,
        };
        match action {
            Some(Action::Start) => {
                let Ok(rec) = recorder(device) else {
                    session.cancel();
                    continue;
                };
                if let Err(e) = rec.start(Kind::Dictation, settings.microphone.as_deref()) {
                    notice(device, format!("The microphone could not be opened: {e}"));
                    session.cancel();
                    continue;
                }
                // the app the chord was pressed in is what the text is for
                target = typer.as_ref().and_then(|t| t.active_app());
            }
            Some(Action::Finish) => {
                let Ok(rec) = recorder(device) else { continue };
                let app = target.take();
                if rec.recording().is_none() {
                    session.cancel();
                    continue;
                }
                match stop_recording(device, &api, &id, app.as_deref()) {
                    Ok(done) => {
                        let text = done["text"].as_str().unwrap_or("");
                        let mode = account.mode_for(app.as_deref()).unwrap_or(Mode::Raw);
                        let here = typer.as_ref().and_then(|t| t.active_app());
                        // focus moved while it was recognised: shown in history, not typed
                        match (session.done(&here), typer.as_mut()) {
                            (Delivery::Type, Some(t)) if !text.is_empty() => {
                                if let Err(e) = t.type_plan(&typing::plan(text, mode)) {
                                    notice(device, format!("What you said is in your history, but could not be typed: {e}"));
                                }
                            }
                            (Delivery::Show, _) if !text.is_empty() => notice(device, "You moved to another app: what you said is in your Dictation history.".to_string()),
                            _ => {}
                        }
                    }
                    Err(e) => {
                        session.cancel();
                        notice(device, plain(&e));
                    }
                }
            }
            Some(Action::Cancel) | Some(Action::Partial) | None => {}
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

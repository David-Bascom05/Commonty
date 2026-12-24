//! The hotkey and typing on Wayland (docs/design/dictation.md, The global
//! hotkey, Typing into other apps): the GlobalShortcuts portal reports the
//! chord's press and release (the desktop asks the person once), and the
//! RemoteDesktop portal types, a keyboard session the person allowed once. A
//! thread of the sitting waits on the portal; a lock closes the connection
//! (the closers are in the device's memory) and the thread ends. A Wayland
//! desktop does not say which app has the keyboard, so what is said is typed
//! as heard: never cleaned up by a model, never with a line break, and the
//! account's "never dictate into this app" cannot be applied here.
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::pipeline::Mode;
use commonty_voice::typing::{self, Action};
use commonty_voice_portal::{bind, keyboard, Edge, Keyboard};

/// "Ctrl+Alt+Space" as the portal writes a trigger: "CTRL+ALT+space".
pub fn trigger(chord: &str) -> String {
    let parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let Some((key, mods)) = parts.split_last() else { return String::new() };
    let mut out: Vec<String> = mods.iter().map(|m| m.to_ascii_uppercase()).collect();
    out.push(key.to_ascii_lowercase());
    out.join("+")
}

/// Begins the portal hotkey for this sitting, once, in a Wayland session.
pub fn start_hotkey(device: &Device) {
    if std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland") {
        return;
    }
    let Ok(s) = sitting(device) else { return };
    if s.memory(|l: &mut Live| std::mem::replace(&mut l.hotkey, true)) != Some(false) {
        return;
    }
    device.behind(APP, run);
}

fn type_text(kb: &Keyboard, text: &str) -> Result<(), String> {
    for a in typing::plan(text, Mode::Code) {
        match a {
            Action::Text(t) => kb.text(&t).map_err(|e| e.to_string())?,
            Action::Return => kb.key(0xff0d).map_err(|e| e.to_string())?,
        }
    }
    Ok(())
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let chord = {
        let own = Own::new(device);
        Api { files: &own, now: now(), device: &id, phone: false, mac: false }.current().1.hotkey
    };
    let Ok((mut shortcut, closer)) = bind(None, "dictate", "Dictate: hold to talk", &trigger(&chord)) else { return };
    // the lock drops the closer with the sitting's memory, which ends the wait below
    if sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer))).is_none() {
        return;
    }
    let mut typing_session: Option<Keyboard> = None;
    while let Some(edge) = shortcut.next() {
        if !sitting.now() {
            break;
        }
        let own = Own::new(device);
        let api = Api { files: &own, now: now(), device: &id, phone: false, mac: false };
        let settings = api.current().1;
        let Ok(rec) = recorder(device) else { continue };
        match edge {
            Edge::Down => {
                if let Err(e) = rec.start(Kind::Dictation, settings.microphone.as_deref()) {
                    eprintln!("dictation: {e}");
                }
            }
            Edge::Up => {
                if rec.recording().is_none() {
                    continue;
                }
                match stop_recording(device, &api, &id, None, true) {
                    Ok(done) => {
                        let text = done["text"].as_str().unwrap_or("");
                        if text.is_empty() {
                            continue;
                        }
                        if typing_session.is_none() {
                            match keyboard(None) {
                                Ok((kb, kcloser)) => {
                                    let _ = sitting.memory(|l: &mut Live| l.closers.push(Box::new(kcloser)));
                                    typing_session = Some(kb);
                                }
                                Err(e) => eprintln!("dictation: no keyboard session: {e}"),
                            }
                        }
                        if let Some(kb) = &typing_session {
                            if let Err(e) = type_text(kb, text) {
                                eprintln!("dictation: not typed: {e}");
                                typing_session = None;
                            }
                        }
                    }
                    Err(e) => eprintln!("dictation: {e}"),
                }
            }
        }
    }
    if let Ok(rec) = sitting.memory(|l: &mut Live| l.recorder.clone()).flatten().ok_or(()) {
        rec.cancel();
    }
}

#[cfg(test)]
mod tests {
    use super::trigger;

    #[test]
    fn a_chord_is_written_as_the_portal_writes_a_trigger() {
        assert_eq!(trigger("Ctrl+Alt+Space"), "CTRL+ALT+space");
        assert_eq!(trigger("Super+F9"), "SUPER+f9");
        assert_eq!(trigger("Fn"), "fn");
        assert_eq!(trigger(""), "");
    }
}

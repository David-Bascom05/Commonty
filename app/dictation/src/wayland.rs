//! The hotkey and typing on Wayland (docs/design/dictation.md, The global
//! hotkey, Typing into other apps): the GlobalShortcuts portal reports the
//! chord's press and release (the desktop asks the person once), and the
//! RemoteDesktop portal types, a keyboard session the person allowed once. A
//! thread of the sitting waits on the portal; a lock closes the connection
//! (the closers are in the device's memory) and the thread ends. A Wayland
//! desktop does not say which app has the keyboard, so what is said is typed
//! as heard: never cleaned up by a model, never with a line break, and the
//! account's "never dictate into this app" cannot be applied here.
use super::host::{Hosted, Platform};
use super::*;
use commonty_voice::dictator::{Dictator, Edge as DEdge, TypeError};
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

fn type_with(kb: &Keyboard, text: &str) -> Result<(), String> {
    for a in typing::plan(text, Mode::Code) {
        match a {
            Action::Text(t) => kb.text(&t).map_err(|e| e.to_string())?,
            Action::Return => kb.key(0xff0d).map_err(|e| e.to_string())?,
        }
    }
    Ok(())
}

/// The portal as the dictator's platform: no app name (a Wayland desktop does not say), the keyboard
/// session asked for when the first text is typed and kept until it fails.
struct Portal<'a> {
    sitting: &'a Sitting,
    keyboard: Option<Keyboard>,
}

impl Platform for Portal<'_> {
    fn active_app(&mut self) -> Option<String> {
        None
    }

    fn as_heard(&self) -> bool {
        true
    }

    fn type_text(&mut self, text: &str, _mode: Mode) -> Result<(), TypeError> {
        if self.keyboard.is_none() {
            let (kb, closer) = keyboard(None).map_err(|e| TypeError::Refused(format!("The desktop gave no keyboard session: {e}")))?;
            let _ = self.sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer)));
            self.keyboard = Some(kb);
        }
        let kb = self.keyboard.as_ref().expect("just set");
        type_with(kb, text).map_err(|e| {
            self.keyboard = None;
            TypeError::Refused(format!("What you said is in your history, but could not be typed: {e}"))
        })
    }

    fn paste_text(&mut self, _text: &str) -> Result<(), String> {
        Err("that text cannot be typed here".into())
    }
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let chord = {
        let own = Own::new(device);
        Api { files: &own, now: now(), device: &id, phone: false, mac: false }.current().1.hotkey
    };
    let (mut shortcut, closer) = match bind(None, "dictate", "Dictate: hold to talk", &trigger(&chord)) {
        Ok(b) => b,
        Err(e) => {
            hotkey_state(device, &format!("The desktop would not give Dictation its shortcut: {e}"));
            return;
        }
    };
    hotkey_state(device, "on");
    // the lock drops the closer with the sitting's memory, which ends the wait below
    if sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer))).is_none() {
        return;
    }
    let mut platform = Portal { sitting, keyboard: None };
    let mut dictator = Dictator::default();
    while let Some(edge) = shortcut.wait() {
        if !sitting.now() {
            break;
        }
        let edge = match edge {
            Edge::Down => DEdge::Down,
            Edge::Up => DEdge::Up,
        };
        dictator.edge(&mut Hosted { device, id: &id, platform: &mut platform }, edge);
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

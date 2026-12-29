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
use commonty_voice_portal::{bind, keyboard, register, Edge, Error as PortalError, Keyboard};

/// Whether this desktop says which keys are held down. No portal's keyboard session does so far (its `ConnectToEIS` may: not tried), and
/// a letter typed while the shortcut's Ctrl is still down is a shortcut, in a terminal even a Return. So nothing is typed, the
/// desktop is not asked to allow it, and what is said is in the history.
const SAYS_KEYS_HELD: bool = false;
const NOT_TYPED: &str = "Your desktop does not tell Dictation when the shortcut's keys are let go, so what you say is kept in your history and shown on the Record page, not typed.";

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
    shortcut(device, run);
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

/// The portal as the dictator's platform: no app name (a Wayland desktop does not say), and the keyboard
/// session already open (or the reason it is not).
struct Portal {
    keyboard: Result<Keyboard, String>,
}

impl Platform for Portal {
    fn active_app(&mut self) -> Option<String> {
        None
    }

    fn as_heard(&self) -> bool {
        true
    }

    // typing says why not (`SAYS_KEYS_HELD`)
    fn keys_held(&mut self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str, _mode: Mode) -> Result<(), TypeError> {
        let kb = self.keyboard.as_ref().map_err(|why| TypeError::Refused(why.clone()))?;
        type_with(kb, text).map_err(|e| {
            self.keyboard = Err(format!("The desktop ended Dictation's keyboard session: {e}. Restart Commonty to be asked again."));
            TypeError::Refused(format!("What you said is in your history, but could not be typed: {e}"))
        })
    }

    fn paste_text(&mut self, _text: &str) -> Result<(), String> {
        Err("that text cannot be typed here".into())
    }
}

/// The name the desktop knows the app by (its desktop file).
pub const APP_ID: &str = "org.commonty.app";

/// What the person is told when the desktop will not give the shortcut, and what to do next.
pub fn shortcut_refused(e: &PortalError, chord: &str) -> String {
    match e {
        PortalError::NoPortal => format!("Your desktop does not let apps set a shortcut (GNOME needs version 48 or newer, and its portal must be running), so {chord} is not available. Dictate with the Record button in Dictation."),
        PortalError::Declined => "You said no to Dictation's shortcut. Change the shortcut in Dictation settings to be asked again; until then use the Record button.".to_string(),
        PortalError::NotBound => "Your desktop did not keep Dictation's shortcut: it was taken out of the list. Change the shortcut in Dictation settings to be asked again.".to_string(),
        PortalError::Failed(why) => format!("Your desktop would not set Dictation's shortcut: {why}. Use the Record button."),
    }
}

/// What the person is told when the desktop will not let Dictation type: the shortcut still records.
pub fn typing_refused(e: &PortalError) -> String {
    match e {
        PortalError::NoPortal => "Your desktop has no portal that lets Dictation type, so what you say is kept in your history and shown on the Record page, not typed.".to_string(),
        PortalError::Declined => "You said no to Dictation typing for you, so what you say is kept in your history and shown on the Record page, not typed. Restart Commonty to be asked again.".to_string(),
        other => format!("Your desktop would not let Dictation type ({other}), so what you say is kept in your history, not typed."),
    }
}

pub(crate) fn token_path(id: &str) -> String {
    format!("{}portal-{id}", commonty_voice::settings::FOLDER)
}

/// Waits until the person changes the shortcut in Settings (to be asked again) or the sitting ends.
fn until_changed(sitting: &Sitting, id: &str, chord: &str) -> bool {
    while working(sitting) {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let own = Own::new(sitting.device());
        let now_chord = Api { files: &own, now: now(), sure: None, device: id, mac: false }.current().map(|c| c.1.hotkey);
        if now_chord.is_ok_and(|c| c != chord) {
            return true;
        }
    }
    false
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    while working(sitting) {
        let chord = {
            let own = Own::new(device);
            Api { files: &own, now: now(), sure: None, device: &id, mac: false }.current().map(|c| c.1.hotkey)
        };
        let Ok(chord) = chord else {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        };
        // who the app is, then the questions: the shortcut's, then the keyboard's, one after the other and before
        // the first dictation, so that nothing is asked while the person is speaking
        register(None, APP_ID);
        hotkey_state(device, &format!("Your desktop is asking whether Dictation may use {chord}. Answer its question to go on."));
        let (mut shortcut, closer) = match bind(None, "dictate", "Dictate: hold to talk", &trigger(&chord)) {
            Ok(b) => b,
            Err(e) => {
                hotkey_state(device, &shortcut_refused(&e, &chord));
                if until_changed(sitting, &id, &chord) {
                    continue;
                }
                return;
            }
        };
        let _ = sitting.memory(|l: &mut Live| l.trigger = shortcut.trigger.clone());
        // the lock drops the closer with the sitting's memory, which ends the wait below
        if sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer))).is_none() {
            return;
        }
        let own = Own::new(device);
        let restore = own.get(&token_path(&id)).ok().flatten().and_then(|b| String::from_utf8(b).ok());
        let asked = SAYS_KEYS_HELD.then(|| {
            hotkey_state(device, "Your desktop is asking whether Dictation may type for you. Answer its question to go on.");
            keyboard(None, restore.as_deref())
        });
        let keyboard = match asked {
            None => Err(NOT_TYPED.to_string()),
            Some(Ok((kb, kcloser, next))) => {
                let _ = sitting.memory(|l: &mut Live| l.closers.push(Box::new(kcloser)));
                if let Some(t) = next.filter(|t| Some(t) != restore.as_ref()) {
                    let _ = own.put(&token_path(&id), t.as_bytes());
                }
                Ok(kb)
            }
            Some(Err(e)) => Err(typing_refused(&e)),
        };
        // the shortcut works either way; if the keyboard was refused, say so now and again with each dictation
        hotkey_state(device, match &keyboard {
            Ok(_) => "on",
            Err(why) => why.as_str(),
        });
        let mut platform = Portal { keyboard };
        let mut dictator = Dictator::default();
        while let Some(edge) = shortcut.wait() {
            if !working(sitting) {
                break;
            }
            let edge = match edge {
                Edge::Down => DEdge::Down,
                Edge::Up => DEdge::Up,
            };
            dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform }, edge);
        }
        if let Ok(rec) = sitting.memory(|l: &mut Live| l.recorder.clone()).flatten().ok_or(()) {
            // the desktop took the shortcut back: a meeting, or what the window records, goes on
            match dictator.run() {
                _ if !working(sitting) => rec.cancel(),
                Some(run) => rec.cancel_run(run),
                None => {}
            }
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::{shortcut_refused, trigger, typing_refused};
    use commonty_voice_portal::Error;

    #[test]
    fn a_chord_is_written_as_the_portal_writes_a_trigger() {
        assert_eq!(trigger("Ctrl+Alt+Space"), "CTRL+ALT+space");
        assert_eq!(trigger("Super+F9"), "SUPER+f9");
        assert_eq!(trigger("Fn"), "fn");
        assert_eq!(trigger(""), "");
    }

    #[test]
    fn every_way_the_desktop_can_refuse_says_what_happened_and_what_to_do() {
        let chord = "Ctrl+Alt+Space";
        for e in [Error::NoPortal, Error::Declined, Error::NotBound, Error::Failed("the bus is gone".into())] {
            let m = shortcut_refused(&e, chord);
            // what happened, and a way on: the Record button, or Settings to be asked again
            assert!(m.contains("Record button") || m.contains("Dictation settings"), "{m}");
            assert!(!m.contains("Error") && !m.contains("zbus") && !m.contains("D-Bus"), "{m}");
        }
        assert!(shortcut_refused(&Error::NoPortal, chord).contains("GNOME needs version 48"));
        assert!(shortcut_refused(&Error::Declined, chord).contains("said no"));
        for e in [Error::NoPortal, Error::Declined, Error::Failed("x".into())] {
            let m = typing_refused(&e);
            assert!(m.contains("history") && m.contains("not typed"), "{m}");
        }
        assert!(typing_refused(&Error::Declined).contains("Restart Commonty to be asked again"));
    }
}

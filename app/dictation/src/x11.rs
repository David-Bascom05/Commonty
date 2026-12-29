//! The hotkey and typing on X11 (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting holds the chord
//! (`XGrabKey`) and hands its press and release to the dictator. The thread
//! ends with the sitting, and the grab with it. Wayland sessions have no X11
//! grab: the portal layer (wayland.rs) is theirs.
use super::host::{Hosted, Platform, Typist};
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::dictator::{Dictator, Edge, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::typing;
use commonty_voice_typex::hotkey::{Edge as XEdge, Hotkey};
use commonty_voice_typex::since::Since;
use commonty_voice_typex::{Error as XError, Typer};
use std::time::Duration;

/// Begins the hotkey for this sitting, once, if there is an X display.
pub fn start_hotkey(device: &Device) {
    // a Wayland session has the portal layer (wayland.rs); a grab on Xwayland would only see X windows
    if std::env::var_os("DISPLAY").is_none() {
        hotkey_state(device, "This session has no X11 display and no portal, so the shortcut is not available");
        return;
    }
    if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return;
    }
    shortcut(device, run);
}

struct X<'a> {
    sitting: &'a Sitting,
    typer: Option<Typer>,
    id: String,
    /// the text typed last, and what happened since
    last: Option<(String, Since)>,
}

impl Platform for X<'_> {
    fn active_app(&mut self) -> Option<String> {
        self.typer.as_ref().and_then(|t| t.active_app())
    }

    fn keys_held(&mut self) -> bool {
        // no display: typing says why
        self.typer.as_ref().is_some_and(|t| t.keys_held())
    }

    fn typed(&mut self, text: &str) {
        let own = Own::new(self.sitting.device());
        // the shortcut is the one key that may be pressed meanwhile
        let chord = || Api { files: &own, now: now(), sure: None, device: &self.id, mac: false }.current().ok().map(|c| c.1.hotkey);
        self.last = (!text.is_empty()).then(chord).flatten().and_then(|c| Since::now(None, &c)).map(|s| (text.to_string(), s));
    }

    fn before(&mut self) -> Option<String> {
        self.last.take_if(|l| !l.1.untouched());
        self.last.as_ref().map(|l| l.0.clone())
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        let t = self.typer.as_mut().ok_or_else(|| TypeError::Refused("there is no X display to type into".into()))?;
        t.type_plan(&typing::plan(text, mode), &|| working(self.sitting)).map_err(|e| match e {
            XError::NoKey(_) => TypeError::Unsuitable,
            XError::KeysHeld | XError::Stopped => TypeError::Refused(format!("{e}: what you said is in your history")),
            other => TypeError::Refused(other.to_string()),
        })
    }

    fn paste_text(&mut self, _text: &str) -> Result<(), String> {
        // any character is typed by a lent key (typex), so this is only reached on a layout with no key to lend
        Err("that text cannot be typed here: this keyboard has no key to lend".into())
    }
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut held: Option<(String, Hotkey)> = None;
    let mut platform = X { sitting, typer: None, id: id.clone(), last: None };
    let typist = Typist::new(sitting, &id, {
        let id = id.clone();
        move |sitting, work| work.type_all(sitting, &mut X { sitting, typer: Typer::open(None).ok(), id, last: None })
    });
    let mut dictator = Dictator::default();
    while working(sitting) {
        let chord = Own::new(device);
        let Ok((_, settings, _)) = Api { files: &chord, now: now(), sure: None, device: &id, mac: false }.current() else {
            // not readable now: the shortcut that is held stays
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        if held.as_ref().map(|h| h.0.as_str()) != Some(settings.hotkey.as_str()) {
            held = Hotkey::grab(None, &settings.hotkey).ok().map(|h| (settings.hotkey.clone(), h));
            if held.is_none() {
                hotkey_state(device, &format!("{} could not be taken: another program holds it, or it is not a shortcut. Choose another in Settings.", settings.hotkey));
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        }
        if platform.typer.is_none() {
            platform.typer = Typer::open(None).ok();
        }
        hotkey_state(device, if platform.typer.is_some() { "on" } else { "The shortcut is held, but this session does not let Dictation type (no XTEST)" });
        let Some((_, hk)) = held.as_mut() else { continue };
        let edge = match hk.next(Duration::from_millis(500)) {
            Some(XEdge::Down) => Edge::Down,
            Some(XEdge::Up) => Edge::Up,
            None => continue,
        };
        dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None }, edge);
    }
    // locked or turned off: a recording in the air is thrown away with its audio
    if let Some(rec) = sitting_recorder(device) {
        rec.cancel();
    }
}

fn sitting_recorder(device: &Device) -> Option<Arc<Recorder>> {
    device.this_sitting().and_then(|s| s.memory(|l: &mut Live| l.recorder.clone())).flatten()
}

//! The hotkey and typing on macOS (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting listens for the chord (an
//! event tap that only listens: Input Monitoring, asked once with the system's own
//! prompt) and hands its press and release to the dictator. Text is typed as
//! posted key events carrying its Unicode (Accessibility), refused while a password
//! field has the keyboard; where an app drops them the clipboard and Command+V are used.
use super::host::{Hosted, Platform};
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::dictator::{Dictator, Edge, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::typing;
use commonty_voice_typemac::{active_app, paste_text, run as tap_run, type_plan, Edge as MEdge, Error as MError};
use std::time::{Duration, Instant};

/// Begins the hotkey for this sitting, once.
pub fn start_hotkey(device: &Device) {
    let Ok(s) = sitting(device) else { return };
    if s.memory(|l: &mut Live| std::mem::replace(&mut l.hotkey, true)) != Some(false) {
        return;
    }
    device.behind(APP, run);
}

struct Mac;

impl Platform for Mac {
    fn active_app(&mut self) -> Option<String> {
        active_app()
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        type_plan(&typing::plan(text, mode)).map_err(|e| match e {
            MError::SecureInput | MError::NeedsAccessibility => TypeError::Refused(e.to_string()),
            _ => TypeError::Unsuitable,
        })
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        paste_text(text, Duration::from_millis(500)).map_err(|e| e.to_string())
    }
}

fn chord_of(device: &Device, id: &str) -> String {
    let own = Own::new(device);
    Api { files: &own, now: now(), device: id, phone: false, mac: true }.current().1.hotkey
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut platform = Mac;
    let mut dictator = Dictator::default();
    while sitting.now() {
        let chord = chord_of(device, &id);
        let looked = std::cell::Cell::new(Instant::now());
        // first asked when the shortcut is held: only then is it said to work
        let held = std::cell::Cell::new(false);
        let still = || {
            if !held.replace(true) {
                hotkey_state(device, "on");
            }
            if !sitting.now() {
                return false;
            }
            if looked.get().elapsed() > Duration::from_secs(3) {
                looked.set(Instant::now());
                return chord_of(device, &id) == chord;
            }
            true
        };
        let result = tap_run(&chord, &still, |e| {
            let edge = match e {
                MEdge::Down => Edge::Down,
                MEdge::Up => Edge::Up,
            };
            dictator.edge(&mut Hosted { device, id: &id, platform: &mut platform }, edge);
        });
        if let Err(e) = result {
            hotkey_state(device, &format!("{chord} is not available: {e}."));
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    if let Some(rec) = device.this_sitting().and_then(|s| s.memory(|l: &mut Live| l.recorder.clone())).flatten() {
        rec.cancel();
    }
}

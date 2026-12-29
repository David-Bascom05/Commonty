//! The hotkey and typing on macOS (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting listens for the chord (an
//! event tap that only listens: Input Monitoring, asked once with the system's own
//! prompt) and hands its press and release to the dictator. Text is typed as
//! posted key events carrying its Unicode (Accessibility), refused while a password
//! field has the keyboard; where an app drops them the clipboard and Command+V are used.
use super::host::{Asked, Hosted, Platform, Typist};
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::dictator::{Dictator, Edge, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::typing;
use commonty_voice_typemac::{active_app, keys_held, paste_text, run as tap_run, secure_input, type_plan, Edge as MEdge, Error as MError};
use std::time::{Duration, Instant};

struct Mac<'a>(&'a Sitting);

impl Platform for Mac<'_> {
    fn active_app(&mut self) -> Option<String> {
        active_app()
    }

    fn keys_held(&mut self) -> bool {
        keys_held()
    }

    fn refuses(&mut self) -> Option<String> {
        secure_input().then(|| format!("Nothing was recorded: {}", MError::SecureInput))
    }

    fn guard(&self) -> Option<fn() -> bool> {
        Some(secure_input)
    }

    // (asked once the words are there: it answers at once)
    fn secret(&mut self) -> Option<Asked> {
        Some(Box::new(|| Some(secure_input())))
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        type_plan(&typing::plan(text, mode), &|| working(self.0)).map_err(|e| match e {
            MError::SecureInput | MError::NeedsAccessibility => TypeError::Refused(e.to_string()),
            MError::Stopped => TypeError::Refused(format!("{e}: what you said is in your history")),
            _ => TypeError::Unsuitable,
        })
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        paste_text(text, Duration::from_millis(500)).map_err(|e| e.to_string())
    }
}

/// None: it cannot be read now
fn chord_of(device: &Device, id: &str) -> Option<String> {
    let own = Own::new(device);
    Api { files: &own, now: now(), sure: None, device: id, mac: true }.current().ok().map(|c| c.1.hotkey)
}

pub(crate) fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut platform = Mac(sitting);
    let typist = Typist::new(sitting, &id, |sitting, work| work.type_all(sitting, &mut Mac(sitting)));
    let mut dictator = Dictator::default();
    while working(sitting) {
        let Some(chord) = chord_of(device, &id) else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let looked = std::cell::Cell::new(Instant::now());
        // first asked when the shortcut is held: only then is it said to work
        let held = std::cell::Cell::new(false);
        let still = || {
            if !held.replace(true) {
                hotkey_state(device, "on");
            }
            if !working(sitting) {
                return false;
            }
            if looked.get().elapsed() > Duration::from_secs(3) {
                looked.set(Instant::now());
                return chord_of(device, &id).is_none_or(|c| c == chord);
            }
            true
        };
        let result = tap_run(&chord, &still, |e| {
            let edge = match e {
                MEdge::Down => Edge::Down,
                MEdge::Up => Edge::Up,
            };
            dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false }, edge);
        });
        if let Err(e) = result {
            hotkey_state(device, &format!("{chord} is not available: {e}."));
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

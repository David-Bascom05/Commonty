//! The hotkey's host (docs/design/dictation.md): what `commonty_voice::dictator` asks
//! of the app, over the device's recorder and saves, with the system's own part (the
//! app in front, typing, pasting) given by a `Platform`.
use super::*;
use commonty_voice::dictator::{Host, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::settings::Account;

/// What a system supplies.
pub(crate) trait Platform {
    /// The app that has the keyboard; None where the system does not say
    fn active_app(&mut self) -> Option<String>;
    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError>;
    fn paste_text(&mut self, text: &str) -> Result<(), String>;
    /// A system that cannot say which app has the keyboard: what is said is typed as heard,
    /// never cleaned up by a model
    fn as_heard(&self) -> bool {
        false
    }
}

pub(crate) struct Hosted<'a, P: Platform> {
    pub device: &'a Device,
    pub id: &'a str,
    pub platform: &'a mut P,
}

impl<P: Platform> Hosted<'_, P> {
    fn with_api<R>(&self, f: impl FnOnce(&Api) -> R) -> R {
        let own = Own::new(self.device);
        let api = Api { files: &own, now: now(), device: self.id, mac: cfg!(target_os = "macos") };
        f(&api)
    }
}

impl<P: Platform> Host for Hosted<'_, P> {
    fn account(&self) -> Account {
        self.with_api(|a| a.current().0)
    }

    fn microphone(&self) -> Option<String> {
        self.with_api(|a| a.current().1.microphone)
    }

    fn active_app(&mut self) -> Option<String> {
        self.platform.active_app()
    }

    fn start(&mut self, microphone: Option<&str>) -> Result<u64, String> {
        if can_hear(self.device).is_err() {
            // the window asks that question, before anything is recorded for another device
            if let Some(name) = helper::unasked(self.device) {
                return Err(format!("This device has no speech model. Open Dictation and press Record: it asks once whether your other devices, now {name}, may hear you instead."));
            }
        }
        heard_somewhere(self.device)?;
        self.with_api(|a| begin_recording(self.device, a, Kind::Dictation, microphone))
    }

    fn recording(&self, run: u64) -> bool {
        recorder(self.device).is_ok_and(|r| r.goes_on(run))
    }

    fn finish(&mut self, run: u64, app: Option<&str>) -> Result<String, String> {
        let as_heard = self.platform.as_heard();
        let done = self.with_api(|a| finish_recording(self.device, a, self.id, app, as_heard, Take::Run(run)))?;
        // locked or turned off while the engine was at it: what was said is in history, and nothing is typed any more
        if self.device.this_sitting().is_none() || !on(self.device) {
            return Err("locked".into());
        }
        Ok(done["text"].as_str().unwrap_or("").to_string())
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        self.platform.type_text(text, mode)
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        self.platform.paste_text(text)
    }

    fn note(&mut self, what: &str) {
        // told in the window (the Record page, Settings beside the shortcut), not only logged
        notice(self.device, what.to_string());
    }
}

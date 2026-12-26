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

    fn start(&mut self, microphone: Option<&str>) -> Result<(), String> {
        // the window asks that question, before anything is recorded for another device
        if let Some(name) = helper::unasked(self.device) {
            return Err(format!("This device has no speech model. Open Dictation and press Record: it asks once whether {name} may hear you instead."));
        }
        let rec = recorder(self.device)?;
        let (_, settings, vocab) = self.with_api(|a| a.current());
        rec.hint(settings.languages, vocab.context(400));
        rec.start(Kind::Dictation, microphone)
    }

    fn recording(&self) -> bool {
        recorder(self.device).is_ok_and(|r| r.recording().is_some())
    }

    fn finish(&mut self, app: Option<&str>) -> Result<String, String> {
        let as_heard = self.platform.as_heard();
        let done = self.with_api(|a| stop_recording(self.device, a, self.id, app, as_heard))?;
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
        notice(self.device, plain(what));
    }
}

/// What the person is told when a recording cannot be recognised for lack of a model, the common first-use case
fn plain(error: &str) -> String {
    if error.contains("not downloaded") {
        "Dictation's speech model is not on this device yet. Open Dictation and download it.".into()
    } else if error.contains(commonty_voice_run::worker::NOT_ANSWERING) {
        "The speech engine stopped answering and was started again twice. Your recording is kept in memory: press Try again on the Record page.".into()
    } else {
        error.to_string()
    }
}

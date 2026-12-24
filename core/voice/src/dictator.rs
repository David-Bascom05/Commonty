//! What happens at the hotkey, the same on every system (docs/design/dictation.md,
//! The global hotkey, Typing into other apps): the chord's press starts a
//! recording (unless the account says never for the app that has the keyboard),
//! its release recognises and types the text there (unless the keyboard moved
//! to another app meanwhile), and what cannot be typed key by key goes by the
//! clipboard. The systems only supply the `Host`: the app in front, the
//! recorder, and how to type and paste.
use crate::pipeline::Mode;
use crate::settings::Account;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Down,
    Up,
}

/// Why typing did not work, as far as what to do next.
#[derive(Debug, PartialEq, Eq)]
pub enum TypeError {
    /// a character the layer has no key for, or an app that drops the events: try the clipboard
    Unsuitable,
    /// the system refuses (an elevated window, a password field): nothing else is tried
    Refused(String),
}

pub trait Host {
    fn account(&self) -> Account;
    fn microphone(&self) -> Option<String>;
    /// The app that has the keyboard; None where the system does not say
    fn active_app(&mut self) -> Option<String>;
    fn start(&mut self, microphone: Option<&str>) -> Result<(), String>;
    fn recording(&self) -> bool;
    /// Stops, recognises and keeps in history; the text to type
    fn finish(&mut self, app: Option<&str>) -> Result<String, String>;
    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError>;
    fn paste_text(&mut self, text: &str) -> Result<(), String>;
    /// Something the person should hear of (shown in the window, logged); never the text
    fn note(&mut self, what: &str);
}

#[derive(Default)]
pub struct Dictator {
    /// the app the chord was pressed in, until it is released
    target: Option<String>,
}

impl Dictator {
    pub fn edge<H: Host>(&mut self, h: &mut H, e: Edge) {
        match e {
            Edge::Down => {
                let app = h.active_app();
                // a password manager, or whatever the account said never for
                if h.account().mode_for(app.as_deref()).is_none() {
                    h.note("Dictation is off in this app");
                    return;
                }
                let mic = h.microphone();
                if let Err(e) = h.start(mic.as_deref()) {
                    h.note(&e);
                    return;
                }
                self.target = app;
            }
            Edge::Up => {
                if !h.recording() {
                    return;
                }
                let app = self.target.take();
                let mode = h.account().mode_for(app.as_deref()).unwrap_or(Mode::Raw);
                let text = match h.finish(app.as_deref()) {
                    Ok(t) => t,
                    Err(e) => {
                        h.note(&e);
                        return;
                    }
                };
                if text.is_empty() {
                    return;
                }
                // focus moved while it was recognised: it is in history, and typed nowhere
                if h.active_app() != app {
                    h.note("The keyboard moved to another app: what you said is in your history");
                    return;
                }
                match h.type_text(&text, mode) {
                    Ok(()) => {}
                    Err(TypeError::Refused(why)) => h.note(&why),
                    Err(TypeError::Unsuitable) => {
                        // the clipboard, for the text only a paste can carry; never into a terminal
                        if mode == Mode::Code {
                            h.note("That text cannot be typed into a terminal key by key");
                        } else if let Err(e) = h.paste_text(&text) {
                            h.note(&e);
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Fake {
        app: Vec<Option<String>>,
        recording: bool,
        started: Vec<Option<String>>,
        finished: Vec<Option<String>>,
        said: String,
        typed: Vec<(String, Mode)>,
        pasted: Vec<String>,
        notes: Vec<String>,
        type_result: Option<TypeError>,
        refuse_start: bool,
    }

    impl Host for Fake {
        fn account(&self) -> Account {
            Account::default()
        }
        fn microphone(&self) -> Option<String> {
            Some("usb".into())
        }
        fn active_app(&mut self) -> Option<String> {
            if self.app.len() > 1 { self.app.remove(0) } else { self.app.first().cloned().flatten() }
        }
        fn start(&mut self, m: Option<&str>) -> Result<(), String> {
            if self.refuse_start {
                return Err("no microphone".into());
            }
            self.started.push(m.map(String::from));
            self.recording = true;
            Ok(())
        }
        fn recording(&self) -> bool {
            self.recording
        }
        fn finish(&mut self, app: Option<&str>) -> Result<String, String> {
            self.recording = false;
            self.finished.push(app.map(String::from));
            Ok(self.said.clone())
        }
        fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
            self.typed.push((text.into(), mode));
            match self.type_result.take() {
                Some(e) => Err(e),
                None => Ok(()),
            }
        }
        fn paste_text(&mut self, text: &str) -> Result<(), String> {
            self.pasted.push(text.into());
            Ok(())
        }
        fn note(&mut self, what: &str) {
            self.notes.push(what.into());
        }
    }

    fn app(n: &str) -> Option<String> {
        Some(n.into())
    }

    fn press_release(f: &mut Fake) {
        let mut d = Dictator::default();
        d.edge(f, Edge::Down);
        d.edge(f, Edge::Up);
    }

    #[test]
    fn a_dictation_is_recorded_and_typed_where_it_began() {
        let mut f = Fake { app: vec![app("Firefox")], said: "hello there".into(), ..Default::default() };
        press_release(&mut f);
        assert_eq!(f.started, [Some("usb".to_string())]);
        assert_eq!(f.finished, [app("Firefox")]);
        assert_eq!(f.typed, [("hello there".to_string(), Mode::Clean)]);
        assert!(f.pasted.is_empty() && f.notes.is_empty());
    }

    #[test]
    fn a_password_manager_hears_nothing_and_a_terminal_gets_the_code_mode() {
        let mut f = Fake { app: vec![app("KeePassXC")], said: "secret".into(), ..Default::default() };
        press_release(&mut f);
        assert!(f.started.is_empty() && f.typed.is_empty(), "the microphone was never opened");
        assert_eq!(f.notes, ["Dictation is off in this app"]);
        let mut t = Fake { app: vec![app("Konsole")], said: "ls".into(), ..Default::default() };
        press_release(&mut t);
        assert_eq!(t.typed, [("ls".to_string(), Mode::Code)]);
    }

    #[test]
    fn if_the_keyboard_moved_the_text_is_kept_and_typed_nowhere() {
        // pressed in Firefox, released with Mail in front
        let mut f = Fake { app: vec![app("Firefox"), app("Mail")], said: "hello".into(), ..Default::default() };
        press_release(&mut f);
        assert!(f.typed.is_empty() && f.pasted.is_empty());
        assert!(f.notes[0].contains("another app"));
    }

    #[test]
    fn what_cannot_be_typed_goes_by_the_clipboard_except_where_refused_or_in_a_terminal() {
        let mut f = Fake { app: vec![app("Firefox")], said: "你好".into(), type_result: Some(TypeError::Unsuitable), ..Default::default() };
        press_release(&mut f);
        assert_eq!(f.pasted, ["你好"]);
        let mut r = Fake { app: vec![app("Firefox")], said: "x".into(), type_result: Some(TypeError::Refused("elevated".into())), ..Default::default() };
        press_release(&mut r);
        assert!(r.pasted.is_empty());
        assert_eq!(r.notes, ["elevated"]);
        let mut t = Fake { app: vec![app("Konsole")], said: "你好".into(), type_result: Some(TypeError::Unsuitable), ..Default::default() };
        press_release(&mut t);
        assert!(t.pasted.is_empty(), "a terminal is never pasted into");
    }

    #[test]
    fn a_release_with_nothing_recording_and_a_microphone_that_will_not_open_do_nothing() {
        let mut f = Fake { app: vec![app("Firefox")], said: "x".into(), ..Default::default() };
        Dictator::default().edge(&mut f, Edge::Up);
        assert!(f.finished.is_empty());
        let mut g = Fake { app: vec![app("Firefox")], refuse_start: true, ..Default::default() };
        press_release(&mut g);
        assert_eq!(g.notes, ["no microphone"]);
        assert!(g.finished.is_empty());
        let mut e = Fake { app: vec![app("Firefox")], said: String::new(), ..Default::default() };
        press_release(&mut e);
        assert!(e.typed.is_empty(), "nothing said, nothing typed");
    }
}

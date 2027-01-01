//! What happens at the hotkey, the same on every system (docs/design/dictation.md,
//! The global hotkey, Typing into other apps): the chord's press starts a
//! recording (unless the account says never for the app that has the keyboard),
//! its release recognises and types the text there (unless the keyboard moved
//! to another app meanwhile), and what cannot be typed key by key goes by the
//! clipboard. The systems only supply the `Host`: the app in front, the
//! recorder, and how to type and paste.
use crate::pipeline::Mode;
use crate::settings::Account;

/// What stands right before the cursor
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Before {
    /// the whole text that was typed last, and whether the tone left out the full stop at its end
    Ours(String, bool),
    /// something else, by its last character
    Other(char),
}

const NOT_THERE: &str = "Nothing was taken back: what was typed last is not known to stand right before the cursor";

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
    /// An error where it cannot be read now
    fn account(&self) -> Result<Account, String>;
    fn microphone(&self) -> Option<String>;
    /// The app that has the keyboard; None where the system does not say
    fn active_app(&mut self) -> Option<String>;
    /// Begins a dictation, and says which recording it is
    fn start(&mut self, microphone: Option<&str>) -> Result<u64, String>;
    /// Whether that recording goes on
    fn recording(&self, run: u64) -> bool;
    /// Stops that recording, recognises and keeps in history; the text to type
    fn finish(&mut self, run: u64, app: Option<&str>) -> Result<String, String>;
    /// The chord let go of this recording. Working it out takes seconds, and what the person says next is said meanwhile: a host with a
    /// thread for it closes the microphone, gives this to the thread, which calls `Said::deliver`, and returns at once
    fn hand_over(&mut self, said: Said)
    where
        Self: Sized,
    {
        said.deliver(self)
    }
    /// Whether the person dictates again by now: the keys that are held may be the shortcut's
    fn talking(&self) -> bool {
        false
    }
    /// What was typed is now before the cursor; "": that is not known, a text was typed in part. `stop`: the tone left out the full stop
    /// at its end
    fn typed(&mut self, _text: &str, _stop: bool) {}
    /// What is known to stand right before the cursor
    fn before(&mut self) -> Option<Before> {
        None
    }
    /// Takes the text typed last away again, `n` characters, after `before` has said that it stands there
    fn take_back(&mut self, _n: usize) -> Result<(), TypeError> {
        Err(TypeError::Unsuitable)
    }
    /// Whether nothing was said but "scratch that", once `finish` is done
    fn scratches(&self) -> bool {
        false
    }
    /// Whether the tone left out the full stop at the text's end, once `finish` is done
    fn stop_left_out(&self) -> bool {
        false
    }
    /// Whether Ctrl, Alt, Shift or Super is held down now, also where the system cannot say
    fn keys_held(&mut self) -> bool;
    /// Types it, or refuses where the sitting the recording began in is over by now, or Dictation is off; so does `paste_text`
    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError>;
    fn paste_text(&mut self, text: &str) -> Result<(), String>;
    /// Something the person should hear of (shown in the window, logged); never the text
    fn note(&mut self, what: &str);
}

const UNREAD: &str = "Dictation's settings can't be read now. Nothing was heard or typed";
/// How long a text waits for the shortcut's keys to be let go before it is not typed at all.
pub const LET_GO: std::time::Duration = std::time::Duration::from_secs(2);
/// What the person is told then
pub const KEYS_HELD: &str = "Ctrl, Alt, Shift or Super was held down, so nothing was typed: what you said is in your history";

/// A recording the chord has let go of
pub struct Said {
    pub run: u64,
    /// the app the chord was pressed in
    pub app: Option<String>,
}

pub struct Dictator {
    /// the recording the chord began: the only one it ends. A meeting, or a dictation begun in the window, is not the chord's
    run: Option<u64>,
    /// the app the chord was pressed in, until it is released
    target: Option<String>,
    /// when the chord went down, if it is down
    pressed: Option<std::time::Duration>,
    /// a tap started the recording: the next press ends it
    toggled: bool,
    /// the press that ends a tapped recording is down: its release ends it. Not the press itself: the chord's keys are held then,
    /// and every letter typed would be a shortcut
    ending: bool,
    began: std::time::Instant,
}

impl Default for Dictator {
    fn default() -> Dictator {
        Dictator { run: None, target: None, pressed: None, toggled: false, ending: false, began: std::time::Instant::now() }
    }
}

impl Dictator {
    /// As after a press in `app` that began `run`.
    pub fn holding(run: u64, app: Option<String>) -> Dictator {
        Dictator { run: Some(run), target: app, pressed: Some(std::time::Duration::ZERO), ..Default::default() }
    }

    /// The recording the chord began, if one is not ended by it yet.
    pub fn run(&self) -> Option<u64> {
        self.run
    }

    // the same, if it still goes on
    fn going<H: Host>(&self, h: &H) -> Option<u64> {
        self.run.filter(|r| h.recording(*r))
    }

    /// An edge now. Hold to talk, or tap (a press shorter than `session::TAP`) to start and press again to stop.
    pub fn edge<H: Host>(&mut self, h: &mut H, e: Edge) {
        let at = self.began.elapsed();
        self.edge_at(h, e, at);
    }

    /// An edge at `at` (time since the first one's clock started): the rule, apart from the clock, for tests.
    pub fn edge_at<H: Host>(&mut self, h: &mut H, e: Edge, at: std::time::Duration) {
        match e {
            Edge::Down if self.going(h).is_some() => {
                // the second press of a tap: its release stops
                // (said twice while it is down, it still is that press)
                self.ending |= std::mem::take(&mut self.toggled);
            }
            Edge::Down => {
                // what a tap began may have been ended by something else
                (self.toggled, self.ending) = (false, false);
                self.run = None;
                self.pressed = Some(at);
                let app = h.active_app();
                // a password manager, or whatever the account said never for
                match h.account() {
                    Ok(a) if a.mode_for(app.as_deref()).is_some() => {}
                    Ok(_) => return h.note("Dictation is off in this app"),
                    Err(_) => return h.note(UNREAD),
                }
                let mic = h.microphone();
                match h.start(mic.as_deref()) {
                    Ok(run) => self.run = Some(run),
                    Err(e) => {
                        h.note(&e);
                        return;
                    }
                }
                self.target = app;
            }
            Edge::Up => {
                let ending = std::mem::take(&mut self.ending);
                if self.going(h).is_none() {
                    return;
                }
                let held = at.saturating_sub(self.pressed.take().unwrap_or(at));
                if !ending && held < crate::session::TAP {
                    self.toggled = true;
                    return;
                }
                self.finish(h);
            }
        }
    }

    fn finish<H: Host>(&mut self, h: &mut H) {
        let app = self.target.take();
        if let Some(run) = self.run.take() {
            h.hand_over(Said { run, app });
        }
    }
}

impl Said {
    /// Works it out and types it where the chord was pressed.
    pub fn deliver<H: Host>(self, h: &mut H) {
        let Said { run, app } = self;
        let text = match h.finish(run, app.as_deref()) {
            Ok(t) => t,
            Err(e) => {
                h.note(&e);
                return;
            }
        };
        let scratches = text.is_empty() && h.scratches();
        if text.is_empty() && !scratches {
            return;
        }
        // a letter typed while Ctrl is held is a shortcut, and in a terminal two of them are Return. Before the app in front is
        // looked at: it may change while this waits
        let mut until = std::time::Instant::now() + LET_GO;
        while h.keys_held() {
            if h.talking() {
                until = std::time::Instant::now() + LET_GO;
            }
            if std::time::Instant::now() >= until {
                return h.note(KEYS_HELD);
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        // where it may be typed, and how, as it is after the wait
        let Ok(account) = h.account() else { return h.note(UNREAD) };
        let Some(mode) = account.mode_for(app.as_deref()) else { return h.note("Dictation is off in this app") };
        // focus moved while it was recognised: it is in history, and typed nowhere. So too where the app was not known at the press and is
        // now: it may be another, one the account said never for
        if h.active_app() != app {
            h.note("The keyboard moved to another app: what you said is in your history");
            return;
        }
        if scratches {
            return match h.before() {
                Some(Before::Ours(t, _)) if crate::typing::one_key_each(&t) => {
                    let gone = h.take_back(t.chars().count());
                    // also where it stopped half way: what is left is not that text any more
                    h.typed("", false);
                    match gone {
                        Ok(()) => {}
                        Err(TypeError::Refused(why)) => h.note(&why),
                        Err(TypeError::Unsuitable) => h.note(NOT_THERE),
                    }
                }
                _ => h.note(NOT_THERE),
            };
        }
        // typed or pasted, a line break goes in only where it cannot run or send what stands there
        let text = if account.takes_lines(app.as_deref()) { text } else { crate::typing::on_one_line(&text) };
        if text.is_empty() {
            return;
        }
        let text = match h.before() {
            // the stop the tone left out at the end belongs between two sentences
            Some(Before::Ours(b, true)) if crate::typing::spaced(&b, &text) => format!(". {text}"),
            Some(Before::Ours(b, false)) if crate::typing::spaced(&b, &text) => format!(" {text}"),
            // behind a word or the end of a sentence, not in a bracket or after a quote that may open
            Some(Before::Other(c)) if (c.is_alphanumeric() || ".,;:!?…)]”%€$".contains(c)) && crate::typing::spaced(c.encode_utf8(&mut [0; 4]), &text) => format!(" {text}"),
            _ => text,
        };
        h.typed("", false);
        match h.type_text(&text, mode) {
            Ok(()) => h.typed(&text, h.stop_left_out()),
            Err(TypeError::Refused(why)) => h.note(&why),
            Err(TypeError::Unsuitable) => {
                // the clipboard, for the text only a paste can carry; never into a terminal, or what may be one
                if mode == Mode::Code || app.is_none() {
                    h.note("That text cannot be typed here key by key");
                } else if let Err(e) = h.paste_text(&text) {
                    h.note(&e);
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
        /// something else is recorded: a meeting
        meeting: bool,
        runs: u64,
        /// how often the keys are still held when it is asked
        held: u32,
        unread: bool,
        /// the person says never for every app, once the keys are let go
        then_never: bool,
        /// the text typed last, and whether it is known to stand before the cursor still
        last: String,
        stands: bool,
        /// the tone left out a stop: of what is said now, and of the text typed last
        stop: bool,
        last_stop: bool,
        /// something else stands there
        other: Option<char>,
        taken_back: Vec<usize>,
    }

    impl Host for Fake {
        fn account(&self) -> Result<Account, String> {
            if self.unread {
                return Err("busy".into());
            }
            let mut a = Account::default();
            if self.then_never && !self.finished.is_empty() && self.held == 0 {
                a.modes = vec![crate::settings::AppMode { app: "Firefox".into(), mode: Mode::Clean, never: true }];
            }
            Ok(a)
        }
        fn keys_held(&mut self) -> bool {
            self.held = self.held.saturating_sub(1);
            self.held > 0
        }
        fn microphone(&self) -> Option<String> {
            Some("usb".into())
        }
        fn active_app(&mut self) -> Option<String> {
            if self.app.len() > 1 { self.app.remove(0) } else { self.app.first().cloned().flatten() }
        }
        fn start(&mut self, m: Option<&str>) -> Result<u64, String> {
            if self.meeting {
                return Err("Already recording".into());
            }
            if self.refuse_start {
                return Err("no microphone".into());
            }
            self.started.push(m.map(String::from));
            self.recording = true;
            self.runs += 1;
            Ok(self.runs)
        }
        fn recording(&self, run: u64) -> bool {
            self.recording && run == self.runs
        }
        fn finish(&mut self, run: u64, app: Option<&str>) -> Result<String, String> {
            assert_eq!(run, self.runs);
            self.recording = false;
            self.finished.push(app.map(String::from));
            Ok(self.said.clone())
        }
        fn typed(&mut self, text: &str, stop: bool) {
            (self.last, self.last_stop) = (text.into(), stop);
        }
        fn before(&mut self) -> Option<Before> {
            self.stands.then(|| if let Some(c) = self.other { Before::Other(c) } else { Before::Ours(self.last.clone(), self.last_stop) })
        }
        fn stop_left_out(&self) -> bool {
            self.stop
        }
        fn scratches(&self) -> bool {
            self.said.is_empty()
        }
        fn take_back(&mut self, n: usize) -> Result<(), TypeError> {
            self.taken_back.push(n);
            self.type_result.take().map_or(Ok(()), Err)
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

    const S: std::time::Duration = std::time::Duration::from_secs(1);

    /// held for a second: hold to talk
    fn press_release(f: &mut Fake) {
        let mut d = Dictator::default();
        d.edge_at(f, Edge::Down, std::time::Duration::ZERO);
        d.edge_at(f, Edge::Up, S);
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
    fn a_space_stands_between_two_dictations_only_where_nothing_came_between() {
        let mut f = Fake { app: vec![app("Firefox")], said: "One.".into(), stands: true, ..Default::default() };
        press_release(&mut f);
        press_release(&mut f);
        f.stands = false;
        press_release(&mut f);
        // typed in part: what stands there is not known
        f.stands = true;
        f.type_result = Some(TypeError::Refused("locked".into()));
        press_release(&mut f);
        press_release(&mut f);
        let typed: Vec<_> = f.typed.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(typed, ["One.", " One.", "One.", " One.", "One."]);
    }

    #[test]
    fn scratch_that_takes_back_the_text_before_only_where_it_is_known_to_stand() {
        let mut f = Fake { app: vec![app("Firefox")], said: "It’s späť.".into(), stands: true, ..Default::default() };
        press_release(&mut f);
        f.said = String::new();
        press_release(&mut f);
        assert_eq!((&f.taken_back, f.typed.len(), f.notes.len()), (&vec![10], 1, 0));
        // it is gone: a second time there is nothing; nor behind another text; nor where a key may take more than one character
        for (last, other, stands) in [("", None, true), ("One.", Some('x'), true), ("One.", None, false), ("e\u{301}", None, true), ("👍🏽", None, true), ("one\ntwo", None, true)] {
            (f.last, f.other, f.stands) = (last.into(), other, stands);
            press_release(&mut f);
            assert_eq!((f.taken_back.len(), f.notes.pop().as_deref()), (1, Some(NOT_THERE)), "{last:?}");
        }
        // stopped half way: what is left is not that text, and is not taken for it
        (f.last, f.other, f.stands, f.type_result) = ("One.".into(), None, true, Some(TypeError::Refused("the keyboard moved".into())));
        press_release(&mut f);
        assert_eq!((f.last.as_str(), f.notes.pop().as_deref()), ("", Some("the keyboard moved")));
    }

    #[test]
    fn a_space_goes_behind_a_word_of_the_persons_own() {
        let typed = |c, said: &str| {
            let mut f = Fake { app: vec![app("Firefox")], said: said.into(), stands: true, other: Some(c), last_stop: true, ..Default::default() };
            press_release(&mut f);
            f.typed.remove(0).0
        };
        assert_eq!(['k', '.', ')', ' ', '(', '"', '好'].map(|c| typed(c, "One.")), [" One.", " One.", " One.", "One.", "One.", "One.", "One."]);
    }

    #[test]
    fn an_app_known_only_at_the_press_or_only_at_the_end_gets_nothing() {
        // the second may be one the account said never for: started in Firefox, which says nothing of itself, and the window changed
        for apps in [[None, app("KeePassXC")], [app("soffice"), None]] {
            let mut f = Fake { app: apps.to_vec(), said: "One.".into(), ..Default::default() };
            press_release(&mut f);
            assert!(f.typed.is_empty() && f.pasted.is_empty());
            assert!(f.notes.pop().unwrap().contains("in your history"));
        }
        // neither is known: as before
        let mut f = Fake { app: vec![None], said: "One.".into(), ..Default::default() };
        press_release(&mut f);
        assert_eq!(f.typed.len(), 1);
    }

    #[test]
    fn a_stop_the_tone_left_out_comes_back_between_two_dictations() {
        let mut f = Fake { app: vec![app("Firefox")], said: "see you at five".into(), stands: true, stop: true, ..Default::default() };
        press_release(&mut f);
        press_release(&mut f);
        (f.said, f.stop) = ("really?".into(), false);
        press_release(&mut f);
        press_release(&mut f);
        f.stands = false;
        press_release(&mut f);
        // half a sentence, which had none
        f.stands = true;
        f.said = "see you at".into();
        press_release(&mut f);
        f.said = "the station".into();
        press_release(&mut f);
        let typed: Vec<_> = f.typed.iter().map(|t| t.0.as_str()).collect();
        assert_eq!(typed, ["see you at five", ". see you at five", ". really?", " really?", "really?", " see you at", " the station"]);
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
    fn a_line_break_goes_only_where_it_can_neither_run_nor_send_what_stands_there() {
        for at in ["Gnome-terminal", "org.gnome.Ptyxis", "WindowsTerminal", "idea64", "jetbrains-idea", "Code", "Slack", "Firefox", "an app nobody knows", "?", "thunderbird"] {
            let at = (at != "?").then(|| at.to_string());
            let lines = at.as_deref() == Some("thunderbird");
            let text = if lines { "sudo reboot\nnow" } else { "sudo reboot now" };
            let mut f = Fake { app: vec![at.clone()], said: "sudo reboot\nnow".into(), ..Default::default() };
            press_release(&mut f);
            assert_eq!(f.typed[0].0, text, "{at:?}");
            assert_eq!(crate::typing::plan(&f.typed[0].0, f.typed[0].1).contains(&crate::typing::Action::Return), lines, "{at:?}");
            // pasted: the same, and into a terminal or an unknown window nothing
            let mut p = Fake { app: vec![at.clone()], said: "sudo reboot\nnow".into(), type_result: Some(TypeError::Unsuitable), ..Default::default() };
            press_release(&mut p);
            let never = at.as_deref().is_none_or(crate::settings::is_terminal);
            assert_eq!(p.pasted, if never { vec![] } else { vec![text.to_string()] }, "{at:?}");
        }
    }

    #[test]
    fn nothing_is_typed_while_a_modifier_is_held() {
        // let go a moment later
        let mut f = Fake { app: vec![app("Konsole")], said: "mj".into(), held: 20, ..Default::default() };
        press_release(&mut f);
        assert_eq!((f.held, f.typed.len()), (0, 1), "typed once they were let go, not before");
        // never let go
        let mut g = Fake { app: vec![app("Konsole")], said: "mj".into(), held: u32::MAX, ..Default::default() };
        press_release(&mut g);
        assert!(g.typed.is_empty() && g.pasted.is_empty());
        assert_eq!(g.notes, [KEYS_HELD]);
        // the app in front is looked at after the wait
        let mut m = Fake { app: vec![app("Firefox"), app("Mail")], said: "hello".into(), held: 20, ..Default::default() };
        press_release(&mut m);
        assert!(m.typed.is_empty() && m.held == 0);
        // and so are the settings
        let mut n = Fake { app: vec![app("Firefox")], said: "hello".into(), held: 20, then_never: true, ..Default::default() };
        press_release(&mut n);
        assert!(n.typed.is_empty() && n.pasted.is_empty());
        assert_eq!(n.notes, ["Dictation is off in this app"]);
    }

    #[test]
    fn with_settings_that_cannot_be_read_nothing_is_heard() {
        let mut f = Fake { app: vec![app("KeePassXC")], said: "secret".into(), unread: true, ..Default::default() };
        press_release(&mut f);
        assert!(f.started.is_empty() && f.typed.is_empty());
        assert_eq!(f.notes, [UNREAD]);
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

    #[test]
    fn while_a_meeting_is_recorded_the_chord_ends_and_types_nothing() {
        let ms = std::time::Duration::from_millis;
        // a Wayland desktop does not say which app has the keyboard
        let mut f = Fake { app: vec![None], said: "all of the meeting".into(), recording: true, meeting: true, ..Default::default() };
        let mut d = Dictator::default();
        for at in [0, 5000, 9000] {
            // held, tapped, and tapped again
            d.edge_at(&mut f, Edge::Down, ms(at));
            d.edge_at(&mut f, Edge::Up, ms(at) + if at == 0 { S } else { ms(100) });
        }
        assert!(f.finished.is_empty() && f.typed.is_empty() && f.started.is_empty());
        // and afterwards it dictates again
        (f.recording, f.meeting) = (false, false);
        d.edge_at(&mut f, Edge::Down, ms(40_000));
        d.edge_at(&mut f, Edge::Up, ms(40_000) + S);
        assert_eq!(f.typed.len(), 1);
    }

    #[test]
    fn a_tap_starts_and_the_next_press_stops_and_a_hold_stops_on_release() {
        let ms = std::time::Duration::from_millis;
        let mut f = Fake { app: vec![app("Firefox")], said: "tapped".into(), ..Default::default() };
        let mut d = Dictator::default();
        d.edge_at(&mut f, Edge::Down, ms(0));
        d.edge_at(&mut f, Edge::Up, ms(120));
        assert!(f.recording && f.finished.is_empty(), "a quick press leaves it listening");
        d.edge_at(&mut f, Edge::Down, ms(5000));
        assert!(f.typed.is_empty(), "nothing is typed while the chord is held");
        d.edge_at(&mut f, Edge::Up, ms(5100));
        assert!(!f.recording, "the next press, let go, stops it");
        assert_eq!(f.typed, [("tapped".to_string(), Mode::Clean)]);
        // and the next hold is a hold again
        d.edge_at(&mut f, Edge::Down, ms(9000));
        d.edge_at(&mut f, Edge::Up, ms(9000) + S);
        assert_eq!(f.typed.len(), 2);
        // exactly at the limit is a hold, just under is a tap
        let mut g = Fake { app: vec![app("Firefox")], said: "x".into(), ..Default::default() };
        let mut e = Dictator::default();
        e.edge_at(&mut g, Edge::Down, ms(0));
        e.edge_at(&mut g, Edge::Up, crate::session::TAP);
        assert!(!g.recording, "a hold of the tap's length stops on release");
    }

    // a meeting recorded in the window: the shortcut's `start` answers "Already recording"
    #[test]
    fn a_press_said_twice_while_it_is_down_still_ends_what_a_tap_began() {
        let mut f = Fake { app: vec![app("Firefox")], said: "hello".into(), ..Default::default() };
        let mut d = Dictator::default();
        for (e, at) in [(Edge::Down, 0), (Edge::Up, 0), (Edge::Down, 5), (Edge::Down, 5), (Edge::Up, 5)] {
            d.edge_at(&mut f, e, S * at);
        }
        assert_eq!((f.recording, f.typed.len()), (false, 1));
    }

    #[test]
    fn the_shortcut_leaves_a_meeting_alone() {
        let mut f = Fake { app: vec![app("Firefox")], recording: true, refuse_start: true, said: "the whole meeting".into(), ..Default::default() };
        press_release(&mut f);
        assert!(f.recording, "the meeting was ended by the shortcut");
    }

    #[test]
    fn a_password_managers_press_leaves_a_meeting_alone() {
        let mut f = Fake { app: vec![app("KeePassXC")], recording: true, said: "the whole meeting".into(), ..Default::default() };
        press_release(&mut f);
        assert!(f.recording, "the meeting was ended by the shortcut");
    }

    // Wayland names no app
    #[test]
    fn a_meeting_is_typed_nowhere() {
        let mut f = Fake { app: vec![None], recording: true, refuse_start: true, said: "the whole meeting".into(), ..Default::default() };
        press_release(&mut f);
        assert!(f.typed.is_empty(), "typed: {:?}", f.typed);
    }

    #[test]
    fn a_tapped_dictation_ended_in_the_window_leaves_the_meeting_begun_after_it_alone() {
        let ms = std::time::Duration::from_millis;
        let mut f = Fake { app: vec![app("Firefox")], said: "the whole meeting".into(), ..Default::default() };
        let mut d = Dictator::default();
        d.edge_at(&mut f, Edge::Down, ms(0));
        d.edge_at(&mut f, Edge::Up, ms(100));
        assert_eq!(f.started.len(), 1);
        // cancelled in the window, which then begins a meeting: another recording
        (f.meeting, f.runs) = (true, f.runs + 1);
        for at in [5000, 9000] {
            d.edge_at(&mut f, Edge::Down, ms(at));
            d.edge_at(&mut f, Edge::Up, ms(at) + S);
        }
        assert!(f.recording && f.finished.is_empty() && f.typed.is_empty(), "the meeting was ended by the shortcut");
    }
}

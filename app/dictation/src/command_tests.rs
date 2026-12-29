//! Writing over the words selected in another app, and back: a made-up app with one field, over a real device's sitting.
use super::*;
use commonty_app_device::testing::{alone, PIN};

struct App {
    name: Option<&'static str>,
    /// the field: what stands before the selection, what is selected, what comes after
    field: (String, String, String),
    window: u64,
    front: u64,
    gone: bool,
    held: bool,
    /// what is typed is only good for a paste
    pastes: bool,
}

impl App {
    fn new() -> App {
        App { name: Some("Firefox"), field: ("Dear Ann, ".into(), "it are late".into(), ". Bye".into()), window: 7, front: 1, gone: false, held: false, pastes: false }
    }
    fn all(&self) -> String {
        format!("{}{}{}", self.field.0, self.field.1, self.field.2)
    }
}

impl Platform for App {
    fn active_app(&mut self) -> Option<String> {
        self.name.map(String::from)
    }
    fn keys_held(&mut self) -> bool {
        self.held
    }
    fn type_text(&mut self, text: &str, _: Mode) -> Result<(), TypeError> {
        if self.pastes {
            return Err(TypeError::Unsuitable);
        }
        self.paste_text(text).map_err(TypeError::Refused)
    }
    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        assert_eq!(self.front, self.window, "typed into another window");
        self.field.1.clear();
        self.field.0 += text;
        Ok(())
    }
}

impl There for App {
    fn window(&mut self) -> Option<u64> {
        Some(self.front)
    }
    fn selected(&mut self) -> Result<String, Unread> {
        select::text(self.field.1.clone())
    }
    fn go_to(&mut self, window: u64) -> bool {
        if !self.gone {
            self.front = window;
        }
        !self.gone
    }
    fn select_back(&mut self, n: usize) -> Result<(), TypeError> {
        let before: Vec<char> = self.field.0.chars().collect();
        let at = before.len().saturating_sub(n);
        self.field.1 = before[at..].iter().chain(self.field.1.chars().collect::<Vec<_>>().iter()).collect();
        self.field.0 = before[..at].iter().collect();
        Ok(())
    }
    fn let_go(&mut self) {
        self.field.0 += &std::mem::take(&mut self.field.1);
    }
}

fn taken_from(sitting: &Sitting, app: &App) -> u64 {
    let (name, text, window) = (app.name.map(String::from), app.field.1.clone(), app.window);
    show(sitting, |id| Taken { id, app: name, window, text, say: "fix the grammar".into(), send: true, ..Taken::default() });
    taken(sitting)["id"].as_u64().unwrap()
}

fn with(body: impl FnOnce(&Device, &Sitting, &Account)) {
    register();
    let tmp = tempfile::tempdir().unwrap();
    let d = alone(tmp.path());
    d.unlock(Some(PIN)).unwrap();
    body(&d, &sitting(&d).unwrap(), &Account::default());
}

#[test]
fn the_answer_takes_the_words_place_and_undo_brings_them_back() {
    with(|_, s, a| {
        for pastes in [false, true] {
            let mut app = App { pastes, ..App::new() };
            let id = taken_from(s, &app);
            write(s, &mut app, a, id, "It is late, 会.").unwrap();
            assert_eq!(app.all(), "Dear Ann, It is late, 会.. Bye");
            assert_eq!(taken(s)["written"], true);
            write_back(s, &mut app, a, id).unwrap();
            assert_eq!(app.all(), "Dear Ann, it are late. Bye");
            // once
            assert!(write_back(s, &mut app, a, id).is_err());
            assert_eq!(app.all(), "Dear Ann, it are late. Bye");
        }
    });
}

#[test]
fn nothing_is_written_over_other_words_or_in_another_app() {
    with(|_, s, a| {
        type Change = fn(&mut App);
        let changes: [(&str, Change); 5] = [
            ("other words are selected", |x| x.field.1 = "it is late".into()),
            ("nothing is selected", |x| x.let_go()),
            ("the window is gone", |x| x.gone = true),
            ("another app has the keyboard", |x| x.name = Some("Thunderbird")),
            ("Ctrl is held", |x| x.held = true),
        ];
        for (what, change) in changes {
            let mut app = App::new();
            let id = taken_from(s, &app);
            change(&mut app);
            let before = app.all();
            assert!(write(s, &mut app, a, id, "It is late").is_err(), "{what}");
            assert_eq!(app.all(), before, "{what}");
            assert_eq!(taken(s)["written"], false, "{what}");
        }
    });
}

#[test]
fn undo_leaves_what_the_person_wrote_since() {
    with(|_, s, a| {
        let mut app = App::new();
        let id = taken_from(s, &app);
        write(s, &mut app, a, id, "It is late").unwrap();
        app.field.0 += " now";
        assert!(write_back(s, &mut app, a, id).is_err());
        assert_eq!(app.all(), "Dear Ann, It is late now. Bye");
        assert_eq!(app.field.1, "", "nothing is left selected, which the next key would write over");
    });
}

#[test]
fn an_app_said_never_for_since_is_not_written_in() {
    with(|_, s, _| {
        let mut app = App::new();
        let id = taken_from(s, &app);
        let never: Account = serde_json::from_value({
            let mut a = serde_json::to_value(Account::default()).unwrap();
            a["modes"].as_array_mut().unwrap().push(json!({ "app": "Firefox", "mode": "raw", "never": true }));
            a
        })
        .unwrap();
        assert!(write(s, &mut app, &never, id, "It is late").is_err());
        assert_eq!(app.front, 1, "it was not even gone to");
    });
}

#[test]
fn a_line_break_goes_only_where_it_is_safe() {
    with(|_, s, a| {
        // not known to take one: it could send the message
        let mut app = App { name: Some("Unheard of"), ..App::new() };
        let id = taken_from(s, &app);
        assert_eq!(write(s, &mut app, a, id, "- it\n- is late").unwrap(), json!({ "lines": false, "told": ONE_LINE }));
        assert!(!app.all().contains('\n'), "{}", app.all());
        write_back(s, &mut app, a, id).unwrap();
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
    });
}

#[test]
fn a_lock_and_a_later_text_end_it() {
    with(|d, s, a| {
        let mut app = App::new();
        let id = taken_from(s, &app);
        let next = taken_from(s, &app);
        assert!(write(s, &mut app, a, id, "It is late").is_err(), "the page of the one before");
        d.lock(commonty_app_core::lock::Why::Asked);
        assert!(write(s, &mut app, a, next, "It is late").is_err());
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
        d.unlock(Some(PIN)).unwrap();
        assert_eq!(taken(&sitting(d).unwrap()), Value::Null, "nothing of it is left");
    });
}

#[test]
fn a_terminal_is_not_read_and_an_unknown_app_is_shown_first() {
    let a = Account::default();
    let mut app = App::new();
    assert!(read_there(&mut app, &a, Some("kitty")).is_err());
    assert_eq!(read_there(&mut app, &a, None).unwrap(), (1, May::Show, "it are late".into()));
    assert_eq!(read_there(&mut app, &a, Some("Firefox")).unwrap().1, May::Send);
}

#[test]
fn one_chord_is_not_both_shortcuts() {
    let with = |own: &str| commonty_voice::settings::Device { hotkey: "Ctrl+Alt+Space".into(), command_hotkey: own.into(), ..Default::default() };
    assert_eq!(chord(&with(" Ctrl+Alt+Shift+Space ")), Ok(Some("Ctrl+Alt+Shift+Space".into())));
    assert_eq!(chord(&with("")), Ok(None));
    assert!(chord(&with("alt+control+space")).is_err());
    assert!(chord(&with("a")).is_err());
}

#[cfg(target_os = "linux")]
#[test]
fn the_key_pressed_there_writes_what_waits_and_only_over_those_words() {
    with(|d, s, _| {
        let me = device_id(d).unwrap();
        let mut app = App { name: None, ..App::new() };
        let id = taken_from(s, &app);
        assert!(pressed(s, &mut app, &me).is_none(), "nothing waits");
        arm(s, id, &json!({ "text": "It is late" })).unwrap();
        // other words: the press is a new command, and what waits goes on waiting
        let field = std::mem::replace(&mut app.field.1, "other words".into());
        assert!(pressed(s, &mut app, &me).is_none());
        app.field.1 = field;
        pressed(s, &mut app, &me).unwrap().unwrap();
        assert_eq!(app.all(), "Dear Ann, It is late. Bye");
        assert!(pressed(s, &mut app, &me).is_none(), "once");
        arm(s, id, &json!("back")).unwrap();
        pressed(s, &mut app, &me).unwrap().unwrap();
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
        // the answer was discarded on the page
        arm(s, id, &json!({ "text": "It is late" })).unwrap();
        arm(s, id, &Value::Null).unwrap();
        assert!(pressed(s, &mut app, &me).is_none());
    });
}

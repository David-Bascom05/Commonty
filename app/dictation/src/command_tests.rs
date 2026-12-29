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
    /// a mail or a page, where a letter is a shortcut
    only_read: bool,
    /// GNOME: the text may be selected in a window behind
    behind: bool,
}

impl App {
    fn new() -> App {
        App { name: Some("Firefox"), field: ("Dear Ann, ".into(), "it are late".into(), ". Bye".into()), window: 7, front: 1, gone: false, held: false, only_read: false, behind: false }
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
        panic!("letters were pressed: {text}");
    }
    fn paste_text(&mut self, _: &str) -> Result<(), String> {
        unreachable!()
    }
}

impl There for App {
    fn of_front(&self) -> bool {
        !self.behind
    }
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
    fn put(&mut self, text: &str) -> Result<(), String> {
        assert_eq!(self.front, self.window, "written into another window");
        if !self.only_read {
            self.field.1.clear();
            self.field.0 += text;
        }
        Ok(())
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
        let mut app = App::new();
        let id = taken_from(s, &app);
        assert_eq!(write(s, &mut app, a, id, "It is late, 会.").unwrap()["stays"], false);
        assert_eq!(app.all(), "Dear Ann, It is late, 会.. Bye");
        assert_eq!(taken(s)["written"], true);
        write_back(s, &mut app, a, id).unwrap();
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
        // once
        assert!(write_back(s, &mut app, a, id).is_err());
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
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
        assert_eq!(write(s, &mut app, a, id, "- it\n- is late").unwrap()["told"], ONE_LINE);
        assert!(!app.all().contains('\n'), "{}", app.all());
        write_back(s, &mut app, a, id).unwrap();
        assert_eq!(app.all(), "Dear Ann, it are late. Bye");
    });
}

#[test]
fn undo_sends_no_line_break_where_the_answer_was_written_on_one_line() {
    with(|_, s, a| {
        for (name, comes_back) in [(Some("Unheard of"), false), (None, false), (Some("libreoffice-writer"), true)] {
            let mut app = App { name, ..App::new() };
            app.field.1 = "it are\nlate".into();
            let id = taken_from(s, &app);
            write(s, &mut app, a, id, "It is late").unwrap();
            let back = write_back(s, &mut app, a, id);
            if comes_back {
                back.unwrap();
                assert_eq!(app.all(), "Dear Ann, it are\nlate. Bye");
            } else {
                assert_eq!(back.unwrap_err(), NO_LINES);
                assert_eq!((app.all().as_str(), app.field.1.as_str()), ("Dear Ann, It is late. Bye", ""), "{name:?}");
            }
        }
    });
}

#[test]
fn a_text_that_can_only_be_read_gets_no_letters_and_the_page_says_so() {
    with(|_, s, a| {
        let mut app = App { only_read: true, ..App::new() };
        let id = taken_from(s, &app);
        assert_eq!(write(s, &mut app, a, id, "It is late").unwrap()["told"], STAYS);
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
    // the app in front is known, but not that the text is its own
    app.behind = true;
    assert_eq!(read_there(&mut app, &a, Some("Firefox")).unwrap().1, May::Show);
    assert!(read_there(&mut app, &a, Some("kitty")).is_err());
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
        // old words with a line break: refused before the person goes there
        app.field.1 = "it\nare late".into();
        let two = taken_from(s, &app);
        arm(s, two, &json!({ "text": "It is late" })).unwrap();
        pressed(s, &mut app, &me).unwrap().unwrap();
        assert_eq!(arm(s, two, &json!("back")).unwrap_err(), NO_LINES);
        assert!(pressed(s, &mut app, &me).is_none());
        // a text that can only be read: the page offers to copy the answer
        app = App { name: None, only_read: true, ..App::new() };
        let id = taken_from(s, &app);
        arm(s, id, &json!({ "text": "It is late" })).unwrap();
        pressed(s, &mut app, &me).unwrap().unwrap();
        assert_eq!((&taken(s)["told"], &taken(s)["copy"]), (&json!(STAYS), &json!(true)));
        // the answer was discarded on the page
        arm(s, id, &json!({ "text": "It is late" })).unwrap();
        arm(s, id, &Value::Null).unwrap();
        assert!(pressed(s, &mut app, &me).is_none());
    });
}

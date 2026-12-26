//! Notifications, shared by the apps (docs/design/notifications.md). An app
//! says a [`Note`]; app/device asks whether the person wants it and whether
//! they are looking at that app already; the shell's [`Board`] shows it the
//! computer's own way and remembers which place a press opens. It uses
//! nothing of any app or of the device.
#![cfg_attr(not(any(windows, target_os = "macos")), forbid(unsafe_code))]

use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::sync::{mpsc, Arc, Mutex, MutexGuard};

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod system;
#[cfg(target_os = "macos")]
#[path = "mac.rs"]
mod system;
#[cfg(windows)]
#[path = "windows.rs"]
mod system;

/// What an app has to say
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// the app's name in the app list: "projects"
    pub app: &'static str,
    /// one of the app's own kinds, each with its switch: "assigned"
    pub kind: &'static str,
    /// what it is about, within the app: a later note of the same one takes
    /// the place of the first
    pub id: String,
    pub title: String,
    pub text: String,
    /// what the page's `go(app, place)` opens at a press; ids only
    pub place: Value,
}

/// More at once than this are said as how many there are
pub const MOST_AT_ONCE: usize = 3;
/// How many shown notes a press still finds its place for
const MOST_KEPT: usize = 200;
const MOST_TITLE: usize = 120;
const MOST_TEXT: usize = 240;

/// One notification as the system is handed it
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown {
    /// names it to the system and in a press; says nothing by itself
    pub key: String,
    pub app: &'static str,
    /// the app as a person reads it: "Projects"
    pub name: String,
    pub title: String,
    pub text: String,
}

impl Shown {
    /// The same with nothing of what it is about: what a lock screen may show
    pub fn quiet(&self) -> Shown {
        Shown { title: self.name.clone(), text: "Something new".into(), ..self.clone() }
    }
}

/// Where notifications are shown
pub trait System: Send {
    fn show(&mut self, note: &Shown);
    /// those no longer shown
    fn take(&mut self, keys: &[String]);
}

/// Told the key of a note that was pressed
pub type Pressed = Arc<dyn Fn(&str) + Send + Sync>;

/// The computer's own notifications; None where it has none
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
pub fn computer(pressed: Pressed) -> Option<Box<dyn System>> {
    system::open(pressed)
}

enum Job {
    Show(Shown),
    Take(Vec<String>),
}

#[derive(Default)]
struct Kept {
    // newest last: key, app, id, place
    notes: VecDeque<(String, &'static str, String, Value)>,
    made: u64,
    pressed: Option<Value>,
}

/// What is shown, and what a press of it opens. Never waits for the system:
/// its own thread does
pub struct Board {
    kept: Mutex<Kept>,
    run: u64,
    jobs: mpsc::Sender<Job>,
}

fn held(m: &Mutex<Kept>) -> MutexGuard<'_, Kept> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl Board {
    /// `open` finds the system's notifications, on the board's own thread, at
    /// the first note
    pub fn new(open: impl FnOnce() -> Option<Box<dyn System>> + Send + 'static) -> Board {
        use std::hash::{BuildHasher, Hasher};
        let (jobs, todo) = mpsc::channel::<Job>();
        let begun = std::thread::Builder::new().name("notifications".into()).spawn(move || {
            let mut open = Some(open);
            let mut system = None;
            while let Ok(job) = todo.recv() {
                if let Some(open) = open.take() {
                    system = open();
                }
                match (&mut system, job) {
                    (Some(s), Job::Show(n)) => s.show(&n),
                    (Some(s), Job::Take(keys)) => s.take(&keys),
                    (None, _) => {}
                }
            }
        });
        if let Err(e) = begun {
            eprintln!("notifications: none this run: {e}");
        }
        // a note an earlier run left on a phone names no place of this one
        let run = std::collections::hash_map::RandomState::new().build_hasher().finish();
        Board { kept: Mutex::default(), run, jobs }
    }

    /// Those shown; `words` where the lock screen says nothing of them
    pub fn say(&self, notes: Vec<Note>, words: bool) {
        for note in few(notes) {
            let shown = self.keep(note);
            let _ = self.jobs.send(Job::Show(if words { shown } else { shown.quiet() }));
        }
    }

    fn keep(&self, note: Note) -> Shown {
        let mut k = held(&self.kept);
        let old = k.notes.iter().position(|(_, app, id, _)| (*app, id) == (note.app, &note.id));
        let key = match old.and_then(|at| k.notes.remove(at)) {
            Some((key, ..)) => key,
            None => {
                k.made += 1;
                format!("{:016x}-{}", self.run, k.made)
            }
        };
        k.notes.push_back((key.clone(), note.app, note.id, note.place));
        if k.notes.len() > MOST_KEPT {
            k.notes.pop_front();
        }
        Shown { key, app: note.app, name: name_of(note.app), title: line(&note.title, MOST_TITLE), text: line(&note.text, MOST_TEXT) }
    }

    /// The note `key` was pressed. False: it is of another run, or long gone
    pub fn press(&self, key: &str) -> bool {
        let mut k = held(&self.kept);
        let Some((_, app, _, place)) = k.notes.iter().find(|n| n.0 == key).cloned() else { return false };
        k.pressed = Some(serde_json::json!({ "app": app, "place": place }));
        true
    }

    /// What was pressed last and not yet opened, once: `{app, place}`
    pub fn take_pressed(&self) -> Option<Value> {
        held(&self.kept).pressed.take()
    }

    /// All taken off the screen. What was pressed is still opened
    pub fn clear(&self) {
        let keys: Vec<String> = held(&self.kept).notes.drain(..).map(|n| n.0).collect();
        if !keys.is_empty() {
            let _ = self.jobs.send(Job::Take(keys));
        }
    }

    /// An app is looked at: its notes have said what they had to
    pub fn seen(&self, app: &str) {
        self.gone(|of, _| of == app);
    }

    /// What `ids` of an app were said for is no more: answered elsewhere, or
    /// taken back. Several said as one ("12 new") stay as they are
    pub fn unsay(&self, app: &str, ids: &[String]) {
        self.gone(|of, id| of == app && ids.iter().any(|i| i == id));
    }

    fn gone(&self, is: impl Fn(&str, &str) -> bool) {
        let mut k = held(&self.kept);
        let (gone, stay): (VecDeque<_>, VecDeque<_>) = std::mem::take(&mut k.notes).into_iter().partition(|n| is(n.1, &n.2));
        k.notes = stay;
        drop(k);
        if !gone.is_empty() {
            let _ = self.jobs.send(Job::Take(gone.into_iter().map(|n| n.0).collect()));
        }
    }
}

// after a long time away there are many: each app says a few, or how many
fn few(notes: Vec<Note>) -> Vec<Note> {
    let mut of: HashMap<&'static str, usize> = HashMap::new();
    for n in &notes {
        *of.entry(n.app).or_default() += 1;
    }
    let mut said = std::collections::HashSet::new();
    let mut out = Vec::new();
    for n in notes {
        let many = of[n.app];
        if many <= MOST_AT_ONCE {
            out.push(n);
        } else if said.insert(n.app) {
            out.push(Note { app: n.app, kind: "", id: "many".into(), title: name_of(n.app), text: format!("{many} new"), place: Value::Null });
        }
    }
    out
}

fn name_of(app: &str) -> String {
    let mut c = app.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

// one line, of no more than `most` characters
fn line(s: &str, most: usize) -> String {
    let one = s.split(|c: char| c.is_whitespace() || c.is_control()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ");
    match one.char_indices().nth(most) {
        Some((at, _)) => format!("{}…", one[..at].trim_end()),
        None => one,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::time::Duration;

    #[derive(Debug, PartialEq)]
    enum Did {
        Show(Shown),
        Take(Vec<String>),
    }

    struct Screen(mpsc::Sender<Did>);

    impl System for Screen {
        fn show(&mut self, note: &Shown) {
            self.0.send(Did::Show(note.clone())).unwrap();
        }
        fn take(&mut self, keys: &[String]) {
            self.0.send(Did::Take(keys.to_vec())).unwrap();
        }
    }

    fn board() -> (Board, mpsc::Receiver<Did>) {
        let (tx, rx) = mpsc::channel();
        (Board::new(move || Some(Box::new(Screen(tx)))), rx)
    }

    fn note(app: &'static str, id: &str) -> Note {
        Note { app, kind: "assigned", id: id.into(), title: format!("Ann assigned you {id}"), text: "Fix\n the   gate".into(), place: json!({ "kind": "issue", "id": id }) }
    }

    fn shown(rx: &mpsc::Receiver<Did>) -> Shown {
        match rx.recv_timeout(Duration::from_secs(10)).unwrap() {
            Did::Show(s) => s,
            d => panic!("{d:?}"),
        }
    }

    #[test]
    fn a_note_is_shown_and_a_press_opens_its_place_once() {
        let (b, rx) = board();
        b.say(vec![note("projects", "i1")], true);
        let s = shown(&rx);
        assert_eq!((s.name.as_str(), s.title.as_str(), s.text.as_str()), ("Projects", "Ann assigned you i1", "Fix the gate"));
        assert!(!s.key.contains("i1"), "the key says what it is about: {}", s.key);
        assert_eq!(b.take_pressed(), None);
        assert!(b.press(&s.key));
        assert_eq!(b.take_pressed(), Some(json!({ "app": "projects", "place": { "kind": "issue", "id": "i1" } })));
        assert_eq!(b.take_pressed(), None);
        assert!(!b.press("0-1"), "a key of another run");
    }

    #[test]
    fn a_later_note_of_the_same_thing_takes_its_place() {
        let (b, rx) = board();
        b.say(vec![note("projects", "i1"), note("git", "i1")], true);
        let (first, git) = (shown(&rx), shown(&rx));
        b.say(vec![note("projects", "i1")], true);
        assert_eq!(shown(&rx).key, first.key);
        assert_ne!(git.key, first.key);
    }

    #[test]
    fn nothing_of_what_it_is_about_where_a_lock_screen_would_say_it() {
        let (b, rx) = board();
        b.say(vec![note("projects", "i1")], false);
        let s = shown(&rx);
        assert_eq!((s.title.as_str(), s.text.as_str()), ("Projects", "Something new"));
        assert!(!format!("{s:?}").contains("Ann") && !format!("{s:?}").contains("gate"));
    }

    #[test]
    fn many_at_once_are_one() {
        let (b, rx) = board();
        let mut all: Vec<Note> = (0..12).map(|i| note("projects", &i.to_string())).collect();
        all.push(note("git", "p"));
        b.say(all, true);
        let (many, git) = (shown(&rx), shown(&rx));
        assert_eq!((many.title.as_str(), many.text.as_str()), ("Projects", "12 new"));
        assert_eq!(git.app, "git");
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn an_app_looked_at_takes_its_own_away_and_a_lock_takes_all() {
        let (b, rx) = board();
        b.say(vec![note("projects", "i1"), note("git", "p"), note("mail", "m")], true);
        let keys: Vec<String> = (0..3).map(|_| shown(&rx).key).collect();
        b.seen("projects");
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Did::Take(vec![keys[0].clone()]));
        assert!(b.press(&keys[1]));
        b.clear();
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Did::Take(keys[1..].to_vec()));
        assert_eq!(b.take_pressed().unwrap()["app"], "git", "pressed before the lock, opened after the unlock");
        b.clear();
        b.seen("projects");
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err(), "nothing left to take away");
    }

    #[test]
    fn what_is_no_more_is_taken_away_alone() {
        let (b, rx) = board();
        b.say(vec![note("people", "a"), note("people", "b"), note("git", "a")], true);
        let keys: Vec<String> = (0..3).map(|_| shown(&rx).key).collect();
        b.unsay("people", &["a".into(), "never said".into()]);
        assert_eq!(rx.recv_timeout(Duration::from_secs(10)).unwrap(), Did::Take(vec![keys[0].clone()]));
        assert!(!b.press(&keys[0]) && b.press(&keys[1]) && b.press(&keys[2]));
        b.unsay("people", &["a".into()]);
        assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());
    }

    #[test]
    fn a_long_line_is_cut_between_characters() {
        assert_eq!(line(&"é".repeat(300), 120), format!("{}…", "é".repeat(120)));
        assert_eq!(line(" a\u{0}b\r\n\tc ", 120), "a b c");
    }
}

use super::*;
use commonty_voice_portal::Pressed::{Command as Selected, Dictate};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A stand-in for the desktop's settings: what is written, by schema (with its path) and key, as gsettings writes it.
#[derive(Default)]
struct Fake(RefCell<BTreeMap<(String, String), String>>);

impl Fake {
    fn with(list: &str, others: &[(&str, &str, &str)]) -> Fake {
        let f = Fake::default();
        f.put(KEYS_OF, "custom-keybindings", list);
        for (path, name, binding) in others {
            f.put(&at(path), "name", &quoted(name));
            f.put(&at(path), "binding", &quoted(binding));
        }
        f
    }
    fn put(&self, schema: &str, key: &str, v: &str) {
        self.0.borrow_mut().insert((schema.into(), key.into()), v.into());
    }
    fn of(&self, schema: &str, key: &str) -> String {
        self.0.borrow().get(&(schema.into(), key.into())).cloned().unwrap_or("''".into())
    }
}

impl Settings for Fake {
    fn run(&self, args: &[&str]) -> Result<String, String> {
        match args {
            ["get", s, k] => Ok(self.of(s, k)),
            ["set", s, k, v] => {
                self.put(s, k, v);
                Ok(String::new())
            }
            ["reset-recursively", s] => {
                self.0.borrow_mut().retain(|(of, _), _| of != s);
                Ok(String::new())
            }
            ["list-recursively"] => Ok(self.0.borrow().iter().map(|((s, k), v)| format!("{s} {k} {v}\n")).collect()),
            _ => Err("not a call".into()),
        }
    }
}

const THEIRS: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/custom0/";

#[test]
fn the_shortcut_is_added_beside_the_persons_own_and_taken_out_again_alone() {
    let list = format!("['{THEIRS}']");
    let s = Fake::with(&list, &[(THEIRS, "Terminal's", "<Super>t")]);
    let before = s.0.borrow().clone();
    assert_eq!(key(&s, Dictate), None);
    set_up_for(&s, Dictate, "F9", "/opt/Commonty's app").unwrap();
    assert_eq!(key(&s, Dictate).as_deref(), Some("F9"));
    assert_eq!(s.of(KEYS_OF, "custom-keybindings"), format!("['{THEIRS}', '{OURS}']"));
    assert_eq!(text(&s, OURS, "command").unwrap(), "sh -c 'gdbus call --session -d org.commonty.app.Dictation -o /org/commonty/app/Dictation -m org.commonty.app.Dictation.Press >/dev/null 2>&1 || exec \"$0\" --dictate' '/opt/Commonty'\\''s app'");
    // another key: changed, not added twice
    set_up_for(&s, Dictate, "Pause", "/opt/c").unwrap();
    assert_eq!((key(&s, Dictate).as_deref(), list_len(&s)), (Some("Pause"), 2));
    remove(&s, Dictate).unwrap();
    assert_eq!(*s.0.borrow(), before);
}

#[test]
fn the_second_shortcut_has_a_key_of_its_own() {
    let s = Fake::with("@as []", &[]);
    set_up_for(&s, Dictate, "F9", "/c").unwrap();
    assert!(set_up_for(&s, Selected, "F9", "/c").unwrap_err().contains("Commonty Dictation"));
    set_up_for(&s, Selected, "F8", "/c").unwrap();
    assert_eq!((key(&s, Dictate).as_deref(), key(&s, Selected).as_deref(), list_len(&s)), (Some("F9"), Some("F8"), 2));
    assert!(text(&s, OURS_TOO, "command").unwrap().contains("Dictation.Command "));
    remove(&s, Selected).unwrap();
    assert_eq!((key(&s, Dictate).as_deref(), key(&s, Selected)), (Some("F9"), None));
}

fn list_len(s: &Fake) -> usize {
    list(s).unwrap().len()
}

#[test]
fn a_list_that_is_not_understood_or_a_key_that_is_taken_changes_nothing() {
    for said in ["['/a/', ", "[1, 2]", "nonsense"] {
        let s = Fake::with(said, &[]);
        assert!(set_up_for(&s, Dictate, "F9", "/c").is_err() && remove(&s, Dictate).is_err(), "{said}");
        assert_eq!(s.0.borrow().len(), 1);
    }
    let s = Fake::with(&format!("['{THEIRS}']"), &[(THEIRS, "Screenshot", "F9")]);
    let before = s.0.borrow().clone();
    assert!(set_up_for(&s, Dictate, "F9", "/c").unwrap_err().contains("Screenshot"));
    // a key with Ctrl, or anything else that is not offered
    assert!(set_up_for(&s, Dictate, "<Control>F8", "/c").is_err());
    assert_eq!(*s.0.borrow(), before);
    set_up_for(&s, Dictate, "F8", "/c").unwrap();
}

#[test]
fn an_empty_list_is_one_and_a_key_the_person_gave_ctrl_is_not_typed_after() {
    let s = Fake::with("@as []", &[]);
    set_up_for(&s, Dictate, "F9", "/c").unwrap();
    remove(&s, Dictate).unwrap();
    assert_eq!(s.of(KEYS_OF, "custom-keybindings"), "@as []");
    assert!(alone("F9") && !alone("<Control>F9") && !alone("<Shift>Pause"));
}

#[test]
fn the_map_is_asked_for_the_input_source_in_use() {
    const SOURCES: &str = "org.gnome.desktop.input-sources";
    let s = Fake::default();
    s.put(SOURCES, "sources", "@a(ss) []");
    assert_eq!(group(&s), Ok(Some(0)));
    s.put(SOURCES, "sources", "[('xkb', 'us'), ('xkb', 'ru'), ('ibus', 'libpinyin')]");
    s.put(SOURCES, "mru-sources", "[('xkb', 'gone'), ('xkb', 'ru'), ('xkb', 'us')]");
    assert_eq!(group(&s), Ok(Some(1)));
    s.put(SOURCES, "mru-sources", "[('ibus', 'libpinyin')]");
    assert!(group(&s).is_err());
    s.put(SOURCES, "per-window", "true");
    assert_eq!(group(&s), Ok(None));
}

// English in the first group, Russian in the second
fn map(chars: &[char]) -> Option<Vec<Vec<Sym>>> {
    Some(chars.iter().map(|c| {
        let sym = |group, level| Sym { keysym: *c as i32, group, of: 2, keycode: 10 + (*c as u32 % 50), level };
        match c {
            // the space's key has one group, which every other takes
            ' ' => vec![Sym { of: 1, ..sym(0, 0) }],
            '.' => vec![sym(0, 0), sym(1, 0)],
            // a fourth shift, which GNOME cannot press
            '\u{20ac}' => vec![sym(0, 3)],
            c if c.is_ascii() => vec![sym(0, 0)],
            '\u{430}'..='\u{44f}' => vec![Sym { keysym: 0x6c1, ..sym(1, 0) }],
            _ => vec![],
        }
    }).collect())
}

#[test]
fn a_text_is_typed_whole_or_not_at_all() {
    let ok = |t: &str, g| keysyms(t, g, map);
    assert_eq!(ok("a b.", Some(0)).unwrap(), "a b.".chars().map(|c| c as i32).collect::<Vec<_>>());
    // a book's signs as this keyboard has them
    assert_eq!(ok("\u{201c}it\u{2019}s\u{201d}\u{2026}", Some(0)).unwrap(), "\"it's\"...".chars().map(|c| c as i32).collect::<Vec<_>>());
    assert_eq!(ok("caf\u{e9}", Some(0)), Err(Missing::Key('\u{e9}')));
    assert_eq!(ok("5\u{20ac}", Some(0)), Err(Missing::Key('\u{20ac}')));
    // Russian by the keysym the map has, and only while it is the one in use
    assert_eq!(ok("\u{430}", Some(1)), Ok(vec![0x6c1]));
    assert_eq!(ok("\u{430}", Some(0)), Err(Missing::Key('\u{430}')));
    // which is in use is not known: only what each has
    assert!(ok(". .", None).is_ok());
    assert_eq!(ok("a", None), Err(Missing::Key('a')));
    assert_eq!(keysyms("a", Some(0), |_| None), Err(Missing::Map));
}

#[test]
fn a_held_key_is_one_press_until_it_is_let_go() {
    let start = Instant::now();
    let at = |ms: u64| start + Duration::from_millis(ms);
    let mut h = Hold::new(Duration::from_millis(500));
    assert_eq!(h.came(at(0)), Came::Press);
    assert!(!h.let_go(at(450)), "tapped, or not repeating yet");
    // the first repeat might be a second press: the next one tells
    assert_eq!((h.came(at(510)), h.came(at(545))), (Came::Unsure, Came::Again));
    for t in (580..3000).step_by(35) {
        assert_eq!(h.came(at(t)), Came::Again);
        assert!(!h.let_go(at(t + 200)));
    }
    assert!(h.held() && h.let_go(at(3500)) && !h.held() && !h.let_go(at(4000)), "let go once");
    // pressed again to end what a tap began, and held while the text is written
    assert_eq!(h.came(at(6000)), Came::Press);
    assert_eq!((h.came(at(6510)), h.came(at(6545))), (Came::Unsure, Came::Again), "nothing new begins with it");
    assert_eq!(h.came(at(6735)), Came::Again);
    assert!(h.let_go(at(7300)));
    assert_eq!(h.came(at(7400)), Came::Press);
}

#[test]
fn the_repeat_of_the_persons_own_setting_is_known() {
    let f = Fake::default();
    assert_eq!(repeats_after(&f), Duration::from_millis(500));
    f.put("org.gnome.desktop.peripherals.keyboard", "delay", "uint32 250");
    assert_eq!(repeats_after(&f), Duration::from_millis(250));
}

#[test]
fn a_key_that_gnome_itself_uses_is_refused_with_what_it_does() {
    let f = Fake::with("@as []", &[]);
    f.put("org.gnome.desktop.wm.keybindings", "begin-move", "['<Alt>F7']");
    f.put("org.gnome.desktop.wm.keybindings", "toggle-fullscreen", "['<Super>f', 'F9']");
    f.put("org.gnome.desktop.interface", "font", "'F7'");
    f.put(KEYS_OF, "volume-step", "5");
    let said = set_up_for(&f, Dictate, "F9", "/opt/c").unwrap_err();
    assert!(said.contains("toggle fullscreen") && key(&f, Dictate).is_none(), "{said}");
    assert_eq!(taken(&f, "F7"), None, "with Alt it is another shortcut, and a font is none");
    set_up_for(&f, Dictate, "F7", "/opt/c").unwrap();
    // put there later, in GNOME's settings
    f.put(KEYS_OF, "calculator-static", "['f7']");
    assert_eq!(taken(&f, "F7").as_deref(), Some("\u{201c}calculator\u{201d}"));
}

#[test]
fn an_appimage_is_named_only_by_the_program_that_lies_in_it() {
    let tmp = tempfile::tempdir().unwrap();
    let at = |p: &str| tmp.path().canonicalize().unwrap().join(p);
    std::fs::create_dir_all(at(".mount_Common/usr/bin")).unwrap();
    std::fs::create_dir_all(at(".mount_Commonty2")).unwrap();
    std::os::unix::fs::symlink(at(".mount_Common"), at("link")).unwrap();
    let image = PathBuf::from("/home/me/Commonty.AppImage");
    let of = |this: PathBuf, folder: Option<PathBuf>| program_of(this, Some(image.clone()), folder);
    let inside = at(".mount_Common/usr/bin/commonty-app");
    assert_eq!(of(inside.clone(), Some(at(".mount_Common"))), image);
    assert_eq!(of(inside.clone(), Some(at("link"))), image, "the folder by another name");
    // started out of another AppImage, which left its two names
    let mine = PathBuf::from("/usr/bin/commonty-app");
    for folder in [Some(at(".mount_Common")), Some(at("gone")), Some("/".into()), Some("".into()), None] {
        assert_eq!(of(mine.clone(), folder), mine);
    }
    assert_eq!(of(at(".mount_Commonty2/app"), Some(at(".mount_Common"))), at(".mount_Commonty2/app"));
    assert_eq!(program_of(inside.clone(), None, Some(at(".mount_Common"))), inside);
}

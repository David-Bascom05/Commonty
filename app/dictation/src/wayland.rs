//! The hotkey and typing on Wayland (docs/design/dictation.md, The global
//! hotkey, Typing into other apps): the GlobalShortcuts portal reports the
//! chord's press and release (the desktop asks the person once), and the
//! RemoteDesktop portal types, a keyboard session the person allowed once. A
//! thread of the sitting waits on the portal; a lock closes the connection
//! (the closers are in the device's memory) and the thread ends. A Wayland
//! desktop does not say which app has the keyboard. On GNOME many apps say it
//! themselves (`front`). Where none does, what is said is typed as heard: never
//! with a line break, and the account's "never dictate into this app" cannot
//! be applied.
use super::command::{self, Commands, There};
use super::host::{Asked, Hosted, Platform, Typist};
use super::*;
use commonty_voice::dictator::{Before, Dictator, Edge as DEdge, TypeError};
use commonty_app_device::sitting::Sitting;
use commonty_voice::pipeline::Mode;
use commonty_voice::select::Unread;
use commonty_voice::typing::{self, Action};
use commonty_voice_portal::front::{self, Front, Kind, Place};
use commonty_voice_portal::{bind, clipboard, first_layout, keyboard, keysym, kwin, layout_in_use, presses, Closer, Edge, Error as PortalError, Keyboard, Pressed, Sign, CONTROL, LEFT as LEFT_KEY, RIGHT as RIGHT_KEY, SHIFT};
use crate::gnome::{self, Came, Gsettings, Hold};
use crate::known::{self, Known};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// Whether a character typed here is that character whatever the person still holds down. KDE's window manager sets the held keys
/// aside for each one, since 6.6, and makes a key for a character the layout lacks. Nowhere else: a letter typed while the shortcut's
/// Ctrl is still down is a shortcut, in a terminal even a Return, and no portal says which keys are held (GNOME 46 not by `ConnectToEIS`
/// either). There nothing is typed, the desktop is not asked to allow it, and what is said is in the history.
fn types_past_held_keys() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|d| d.split(':').any(|d| d.eq_ignore_ascii_case("kde"))) && kwin(None).is_some_and(|v| v >= (6, 6))
}

const NOT_TYPED: &str = "Your desktop does not tell Dictation when the shortcut's keys are let go, so what you say is kept in your history and shown on the Record page, not typed.";

/// "Ctrl+Alt+Space" as the portal writes a trigger: "CTRL+ALT+space".
pub fn trigger(chord: &str) -> String {
    let parts: Vec<&str> = chord.split('+').map(str::trim).collect();
    let Some((key, mods)) = parts.split_last() else { return String::new() };
    let mut out: Vec<String> = mods.iter().map(|m| m.to_ascii_uppercase()).collect();
    out.push(key.to_ascii_lowercase());
    out.join("+")
}

/// Begins the portal hotkey for this sitting, once, in a Wayland session.
pub fn start_hotkey(device: &Device) {
    if std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland") {
        return;
    }
    shortcut(device, run);
}

/// Why a text was not written to its end.
#[derive(Debug, PartialEq)]
enum Stopped {
    /// locked, or Dictation turned off
    Locked,
    Desktop(PortalError),
}

impl Stopped {
    /// Why the desktop's keyboard is gone. Not for one that did not answer: it may the next time.
    fn of_the_desktop(&self) -> Option<&PortalError> {
        match self {
            Stopped::Desktop(why) if *why != PortalError::Silent => Some(why),
            _ => None,
        }
    }

    /// For the page of the selected text, which is in no history
    fn written(self) -> String {
        match self {
            Stopped::Locked => "Commonty was locked, or Dictation turned off, so nothing was written".into(),
            Stopped::Desktop(e) => format!("Your desktop did not write it: {e}"),
        }
    }

    fn told(self) -> TypeError {
        TypeError::Refused(match self {
            Stopped::Locked => "Commonty was locked, or Dictation turned off, so no more was typed: what you said is in your history.".to_string(),
            Stopped::Desktop(PortalError::Silent) => "Your desktop did not answer, so no more was typed: what you said is in your history.".to_string(),
            Stopped::Desktop(e) => format!("Your desktop stopped the typing: {e}. What you said is in your history."),
        })
    }
}

/// Presses the keys one after the other. `still` is asked before each: a long text takes seconds, and a lock ends it where it is.
fn press_all(keys: &[i32], still: &dyn Fn() -> bool, press: &mut dyn FnMut(i32) -> Result<(), PortalError>) -> Result<(), Stopped> {
    for k in keys {
        if !still() {
            return Err(Stopped::Locked);
        }
        press(*k).map_err(of)?;
    }
    Ok(())
}

/// Takes `n` letters before the cursor away. `there` is asked before each: in another field they are the person's own.
fn rub_out(n: usize, there: &dyn Fn() -> bool, press: &mut dyn FnMut(i32) -> Result<(), TypeError>) -> Result<(), TypeError> {
    (0..n).try_for_each(|_| if there() { press(BACKSPACE) } else { Err(TypeError::Refused(command::MOVED_ON.into())) })
}

/// The portal as the dictator's platform: no app name (a Wayland desktop does not say), and the keyboard
/// session already open (or the reason it is not).
struct Portal<'a> {
    sitting: &'a Sitting,
    keyboard: Result<Keyboard, String>,
}

impl Platform for Portal<'_> {
    fn active_app(&mut self) -> Option<String> {
        None
    }

    fn as_heard(&self) -> bool {
        true
    }

    // typing says why not (`types_past_held_keys`)
    fn keys_held(&mut self) -> bool {
        false
    }

    fn type_text(&mut self, text: &str, _mode: Mode) -> Result<(), TypeError> {
        let kb = self.keyboard.as_ref().map_err(|why| TypeError::Refused(why.clone()))?;
        let keys: Vec<i32> = typing::plan(text, Mode::Code).into_iter().flat_map(|a| match a {
            Action::Text(t) => t.chars().map(|c| if c == '\n' { 0xff0d } else { keysym(c) }).collect(),
            Action::Return => vec![0xff0d],
        }).collect();
        let still = || working(self.sitting);
        let first = first_layout(None, &still).map_err(|e| match e {
            PortalError::Ended => Stopped::Locked.told(),
            e => TypeError::Refused(format!("Your keyboard's layout could not be read ({e}), so nothing was typed. What you said is in your history.")),
        })?;
        press_all(&keys, &still, &mut |k| kb.press(k, Some(&first), &still)).map_err(|e| {
            if let Some(why) = e.of_the_desktop() {
                self.keyboard = Err(format!("The desktop ended Dictation's keyboard session: {why}. Restart Commonty to be asked again."));
            }
            e.told()
        })
    }

    fn paste_text(&mut self, _text: &str) -> Result<(), String> {
        Err("that text cannot be typed here".into())
    }
}

/// The number of the key that has the letter v on the layout in use, or on another where that has no Latin letters: apps look for a
/// shortcut there too. X counts from 8. None: no layout has one, or it is not one to press alone
fn key_of_v(ways: &[gnome::Sym], group: i32) -> Option<i32> {
    let first = |g: Option<i32>| ways.iter().filter(|w| w.level == 0 && g.is_none_or(|g| w.group == g % w.of.max(1))).min_by_key(|w| (w.group, w.keycode));
    first(Some(group)).or_else(|| first(None)).and_then(|w| i32::try_from(w.keycode).ok()?.checked_sub(8))
}

/// KDE: the selected text and the clipboard are asked of its window manager, which says of neither whose window it is, and gives no
/// window the keyboard back: the person goes there and presses the shortcut. Keys go by their numbers (`Keyboard::hold_code`).
impl There for Portal<'_> {
    fn window(&mut self) -> Option<u64> {
        Some(0)
    }

    fn selected(&mut self) -> Result<String, Unread> {
        clipboard::selected(None)
    }

    fn go_to(&mut self, _: u64) -> bool {
        true
    }

    // KDE does not say whether a place takes text either: letters are never pressed there
    fn put(&mut self, text: &str) -> Result<(), String> {
        let kb = self.keyboard.as_ref().map_err(String::clone)?;
        let group = layout_in_use(None).ok_or("Your keyboard's layout could not be read, so nothing was written")?;
        let v = layout(&['v']).and_then(|w| key_of_v(w.first()?, group as i32)).ok_or(NO_V)?;
        clipboard::paste(None, text, &mut || kb.with_held(CONTROL, &[v], &|| working(self.sitting)).map_err(|e| of(e).written()))
    }

    fn select_back(&mut self, n: usize) -> Result<(), TypeError> {
        let kb = self.keyboard.as_ref().map_err(|why| TypeError::Refused(why.clone()))?;
        kb.with_held(SHIFT, &vec![LEFT_KEY; n], &|| working(self.sitting)).map_err(|e| TypeError::Refused(of(e).written()))
    }

    fn let_go(&mut self) {
        if let Ok(kb) = &self.keyboard {
            let _ = kb.hold_code(RIGHT_KEY, true).and_then(|()| kb.hold_code(RIGHT_KEY, false));
        }
    }
}

fn of(e: PortalError) -> Stopped {
    match e {
        PortalError::Ended => Stopped::Locked,
        e => Stopped::Desktop(e),
    }
}

/// Only reads
fn of_kde(sitting: &Sitting) -> Option<Box<dyn There + '_>> {
    Some(Box::new(Portal { sitting, keyboard: Err(String::new()) }))
}

/// What the desktop made of the shortcut for selected text, for Settings: "on", or what the person has to know of it
fn given_as(wanted: &str, given: Option<&str>) -> String {
    let same = |a: &str, b: &str| matches!((commonty_voice::keys::parse(a), commonty_voice::keys::parse(b)), (Ok(a), Ok(b)) if a == b);
    match given {
        None => format!("Your desktop did not give {wanted}"),
        Some(now) if now.is_empty() || same(now, wanted) => "on".into(),
        Some(now) => format!("Your desktop set it as {now}"),
    }
}

/// The name the desktop knows the app by (its desktop file).
pub const APP_ID: &str = "org.commonty.app";

/// What the person is told when the desktop will not give the shortcut, and what to do next.
pub fn shortcut_refused(e: &PortalError, chord: &str) -> String {
    match e {
        PortalError::NoPortal => format!("Your desktop does not let apps set a shortcut (GNOME needs version 48 or newer, and its portal must be running), so {chord} is not available. Dictate with the Record button in Dictation."),
        PortalError::Unknown => format!("Your desktop sets a shortcut only for an app it knows, and does not know Commonty yet, so {chord} is not available. Set the shortcut up in Dictation settings. Until then use the Record button."),
        PortalError::Declined => "You said no to Dictation's shortcut. Change the shortcut in Dictation settings to be asked again; until then use the Record button.".to_string(),
        PortalError::NotBound => "Your desktop did not keep Dictation's shortcut: it was taken out of the list. Change the shortcut in Dictation settings to be asked again.".to_string(),
        why @ (PortalError::Silent | PortalError::Ended | PortalError::Failed(_)) => format!("Your desktop would not set Dictation's shortcut: {why}. Use the Record button."),
    }
}

/// What the person is told when the desktop will not let Dictation type: the shortcut still records.
pub fn typing_refused(e: &PortalError) -> String {
    match e {
        PortalError::NoPortal => "Your desktop has no portal that lets Dictation type, so what you say is kept in your history and shown on the Record page, not typed.".to_string(),
        PortalError::Declined => "You said no to Dictation typing for you, so what you say is kept in your history and shown on the Record page, not typed. Restart Commonty to be asked again.".to_string(),
        other => format!("Your desktop would not let Dictation type ({other}), so what you say is kept in your history, not typed."),
    }
}

pub(crate) fn token_path(id: &str) -> String {
    format!("{}portal-{id}", commonty_voice::settings::FOLDER)
}

/// Asks the desktop. It looks at the folder of desktop files now and then: one just written (`ours`) is given a few seconds.
fn ask_again<T>(ours: &dyn Fn() -> bool, ask: &mut dyn FnMut() -> Result<T, PortalError>) -> Result<T, PortalError> {
    for _ in 0..10 {
        match ask() {
            Err(PortalError::Unknown) if ours() => std::thread::sleep(Duration::from_millis(300)),
            answer => return answer,
        }
    }
    ask()
}

/// Waits until the person changes the shortcut in Settings (to be asked again), or presses its button there after `turn`, or the
/// sitting ends.
fn until_changed(sitting: &Sitting, id: &str, chord: &str, turn: u64) -> bool {
    while working(sitting) {
        for _ in 0..10 {
            std::thread::sleep(Duration::from_millis(200));
            if sitting.memory(|l: &mut Live| l.asked).is_some_and(|a| a != turn) {
                return true;
            }
        }
        let own = Own::new(sitting.device());
        let now_chord = Api { files: &own, now: now(), sure: None, device: id, mac: false }.current().map(|c| c.1.hotkey);
        if now_chord.is_ok_and(|c| c != chord) {
            return true;
        }
    }
    false
}

/// The desktop's keyboard, until the closer is dropped. The person is asked once: the token it gives back is kept for the next time.
fn may_type(sitting: &Sitting, id: &str, asking: &str) -> Result<(Keyboard, Closer), String> {
    let device = sitting.device();
    let own = Own::new(device);
    let restore = own.get(&token_path(id)).ok().flatten().and_then(|b| String::from_utf8(b).ok());
    hotkey_state(device, asking);
    let (kb, closer, next) = keyboard(None, APP_ID, restore.as_deref()).map_err(|e| typing_refused(&e))?;
    if let Some(t) = next.filter(|t| Some(t) != restore.as_ref()) {
        let _ = own.put(&token_path(id), t.as_bytes());
    }
    Ok((kb, closer))
}

/// A dictation begun by a key that GNOME does not report the release of ends by itself after this long without a word.
pub const SILENCE: Duration = Duration::from_secs(3);

/// As GNOME 46's question is worded
const ASKING: &str = "GNOME is asking whether Commonty may type for you. Turn on \u{201c}Allow Remote Interaction\u{201d}, then choose Share.";

const HELD_KEY: &str = "In GNOME's settings the shortcut has Ctrl, Alt, Shift or Super in it, and GNOME does not say when they are let go. So what you say is kept in your history, not typed. Set the shortcut up again here to have it typed.";

/// The portal's keyboard after a press of one key alone, on a GNOME that drops what its keyboard map has no key for. It is open only
/// during a dictation: all that time GNOME shows its orange sign that the screen is shared.
struct Alone<'a> {
    sitting: &'a Sitting,
    id: String,
    /// whether it may be opened, or why not
    may: Result<(), String>,
    open: Option<(Keyboard, Closer)>,
    /// the app with the keyboard, where it was asked last, and what it says of itself
    app: Option<String>,
    front: Option<Front>,
    /// where the text typed last went, or is going
    at: Option<Place>,
    /// how long that may take
    most: Duration,
    /// after whose press it types
    of: Pressed,
}

/// The text selected in another app is read from the X server GNOME runs for X apps, which has every app's; GNOME says of no text
/// which window it is in, and gives no window the keyboard back: the person goes there and presses the key.
impl There for Alone<'_> {
    // it may be an older one, of a window behind
    fn of_front(&self) -> bool {
        false
    }

    fn window(&mut self) -> Option<u64> {
        Some(0)
    }

    fn selected(&mut self) -> Result<String, Unread> {
        commonty_voice_typex::Typer::open(None).map_err(|e| Unread::Failed(e.to_string()))?.selected()
    }

    fn go_to(&mut self, _: u64) -> bool {
        true
    }

    // GNOME does not say whether a place takes text: letters are never pressed there. Its X server hands the clipboard to every app
    fn put(&mut self, text: &str) -> Result<(), String> {
        let said = |e: TypeError| match e {
            TypeError::Refused(why) => why,
            TypeError::Unsuitable => "Nothing was written".into(),
        };
        self.opened().map_err(said)?;
        if !gnome::key(&Gsettings, self.of).is_some_and(|k| gnome::alone(&k)) {
            return Err(HELD_KEY.into());
        }
        let v = gnome::keysyms("v", gnome::group(&Gsettings)?, layout).map_err(|_| NO_V)?;
        let Some((kb, _)) = &self.open else { return Err("Nothing was written".into()) };
        let still = || working(self.sitting);
        commonty_voice_typex::clipboard::paste(None, text, &mut || {
            if !still() {
                return Err("locked".into());
            }
            kb.hold(CONTROL_L, true).map_err(|e| e.to_string())?;
            let done = v.iter().try_for_each(|k| kb.press(*k, None, &still));
            kb.hold(CONTROL_L, false).and(done).map_err(|e| e.to_string())
        })
    }

    fn select_back(&mut self, n: usize) -> Result<(), TypeError> {
        self.opened()?;
        let Some((kb, _)) = &self.open else { return Err(TypeError::Unsuitable) };
        let still = || working(self.sitting);
        kb.hold(SHIFT_L, true).map_err(|e| Stopped::Desktop(e).told())?;
        let done = press_all(&vec![LEFT; n], &still, &mut |k| kb.press(k, None, &still));
        kb.hold(SHIFT_L, false).map_err(|e| Stopped::Desktop(e).told())?;
        done.map_err(Stopped::told)
    }

    fn let_go(&mut self) {
        if let Some((kb, _)) = &self.open {
            let _ = kb.key(RIGHT);
        }
    }
}

/// How long the apps have to say which of them is in front: as a recording begins, which waits for it, and as its text is typed
const FRONT: Duration = Duration::from_millis(250);
const FRONT_TYPING: Duration = Duration::from_secs(1);
/// And that one which of its fields has the keyboard
const FIELD: Duration = Duration::from_millis(700);

const NO_V: &str = "Your keyboard's layout has no V, which pasting needs, so nothing was written";
const SHIFT_L: i32 = 0xffe1;
const CONTROL_L: i32 = 0xffe3;
const BACKSPACE: i32 = 0xff08;
const LEFT: i32 = 0xff51;
const RIGHT: i32 = 0xff53;

fn selection(sitting: &Sitting) -> Option<Box<dyn There + '_>> {
    Some(Box::new(Alone { sitting, id: device_id(sitting.device()).ok()?, may: Ok(()), open: None, app: None, front: None, at: None, most: FRONT, of: Pressed::Command }))
}

impl Alone<'_> {
    /// The kind of field that has the keyboard, and which it is, where the app says it
    fn field(&self) -> Option<(Kind, Place)> {
        self.front.as_ref()?.field(FIELD).map(|f| (f.kind, f.place()))
    }

    fn opened(&mut self) -> Result<(), TypeError> {
        self.may.clone().map_err(TypeError::Refused)?;
        if self.open.is_none() {
            self.open = Some(may_type(self.sitting, &self.id, "on").map_err(TypeError::Refused)?);
        }
        Ok(())
    }
}

impl Platform for Alone<'_> {
    // what says nothing of itself may be a terminal. An X program's window says its name to the X server GNOME runs for them
    fn active_app(&mut self) -> Option<String> {
        self.front = front::front(None, self.most);
        self.app = match &self.front {
            Some(f) => Some(f.app.clone()),
            None => commonty_voice_typex::Typer::open(None).ok().and_then(|t| t.active_app()),
        };
        self.app.clone()
    }

    fn as_heard(&self) -> bool {
        self.app.is_none()
    }

    fn secret(&mut self) -> Option<Asked> {
        let asked = front::secret(None);
        Some(Box::new(move || Some(asked())))
    }

    fn typed(&mut self, text: &str, stop: bool) {
        // the keyboard may have gone elsewhere while it was typed: then it is not known where it stands
        let at = self.at.take().filter(|at| !text.is_empty() && self.front.as_ref().is_some_and(|f| f.still(at)));
        let _ = self.sitting.memory(|l: &mut Live| l.typed_last = at.map(|at| (text.to_string(), stop, at)));
    }

    fn before(&mut self) -> Option<Before> {
        let field = self.front.as_ref()?.field(FIELD)?;
        let at = field.place();
        // the same words elsewhere are the person's own
        let last = self.sitting.memory(|l: &mut Live| l.typed_last.clone()).flatten().filter(|l| l.2 == at);
        let stands = field.before(last.as_ref().map_or(1, |l| l.0.chars().count()))?;
        match last {
            Some((text, stop, _)) if stands == text => {
                self.at = Some(at);
                Some(Before::Ours(text, stop))
            }
            _ => stands.chars().next_back().map(Before::Other),
        }
    }

    fn take_back(&mut self, n: usize) -> Result<(), TypeError> {
        self.opened()?;
        let (Some((kb, _)), Some(front), Some(at)) = (&self.open, &self.front, self.at.take()) else { return Err(TypeError::Unsuitable) };
        let still = || working(self.sitting);
        rub_out(n, &|| front.still(&at), &mut |k| press_all(&[k], &still, &mut |k| kb.press(k, None, &still)).map_err(Stopped::told))
    }

    // GNOME runs the shortcut's command only while none is held (`gnome`)
    fn keys_held(&mut self) -> bool {
        false
    }

    fn ready(&mut self, soon: bool) {
        match soon {
            false => self.open = None,
            true if self.may.is_ok() && self.open.is_none() => self.open = may_type(self.sitting, &self.id, "on").ok(),
            true => {}
        }
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        let refused = |why: &str| TypeError::Refused(format!("{why} What you said is in your history."));
        let (kind, at) = self.field().unzip();
        self.at = at;
        // a letter there presses something
        if kind == Some(Kind::Other) {
            return Err(refused("No text field has the keyboard, so nothing was typed."));
        }
        // a terminal may also be a part of another app; and what says nothing of itself may be one
        let mode = if self.app.is_none() || kind == Some(Kind::Terminal) { Mode::Code } else { mode };
        self.opened()?;
        let Some((kb, _)) = &self.open else { return Err(refused("The desktop's keyboard is not open, so nothing was typed.")) };
        // changed in GNOME's own settings meanwhile
        if !gnome::key(&Gsettings, self.of).is_some_and(|k| gnome::alone(&k)) {
            return Err(TypeError::Refused(HELD_KEY.into()));
        }
        let group = gnome::group(&Gsettings).map_err(|why| refused(&why))?;
        let mut keys = vec![];
        for a in typing::plan(text, mode) {
            match a {
                Action::Text(t) => keys.extend(gnome::keysyms(&t, group, layout).map_err(|m| match m {
                    gnome::Missing::Map => refused("Your keyboard's layout could not be read, so nothing was typed."),
                    // pasted: this field is known to take a text
                    gnome::Missing::Key(_) if kind == Some(Kind::Text) && mode != Mode::Code => TypeError::Unsuitable,
                    gnome::Missing::Key(c) => refused(&format!("Your keyboard's layout has no key for \u{201c}{c}\u{201d}, so nothing was typed.")),
                })?),
                Action::Return => keys.push(0xff0d),
            }
        }
        let still = || working(self.sitting);
        press_all(&keys, &still, &mut |k| kb.press(k, None, &still)).map_err(Stopped::told)
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        self.put(text).map_err(|why| format!("{why}. What you said is in your history."))
    }
}

/// The shortcut of the person's own (`gnome`): a press starts, the next or a silence ends, and a sign of the desktop's says so.
fn own_key(sitting: &Sitting, id: &str) {
    let device = sitting.device();
    let asked = || sitting.memory(|l: &mut Live| l.asked).unwrap_or_default();
    while working(sitting) {
        let turn = asked();
        let (key, second) = (gnome::key(&Gsettings, Pressed::Dictate), gnome::key(&Gsettings, Pressed::Command));
        let _ = sitting.memory(|l: &mut Live| (l.own_key, l.own_command) = (Some(key.clone()), second.clone()));
        let changed = || !working(sitting) || asked() != turn;
        let wait = || while !changed() {
            std::thread::sleep(Duration::from_millis(200));
        };
        let Some(key) = key else {
            hotkey_state(device, "");
            wait();
            continue;
        };
        gnome::refresh(&Gsettings);
        let (tx, rx) = channel();
        // it ends when the closer goes, at the end of this turn
        let answering = presses(None).map(|(mut pressed, closer)| {
            device.behind(APP, move |_| while pressed.wait().is_some_and(|which| tx.send((which, Instant::now())).is_ok()) {});
            closer
        });
        let Ok(_answering) = answering else {
            hotkey_state(device, "Another Commonty on this computer answers the shortcut.");
            wait();
            continue;
        };
        // asked now, not in the middle of the first dictation
        let keyboard = if gnome::alone(&key) { may_type(sitting, id, ASKING) } else { Err(HELD_KEY.to_string()) };
        let also = gnome::taken(&Gsettings, &key).map(|what| format!("{key} is GNOME's own shortcut for {what} too. Remove it here and choose another key."));
        hotkey_state(device, match (&keyboard, &also) {
            (Err(why), _) => why.as_str(),
            (_, Some(also)) => also.as_str(),
            _ => "on",
        });
        let mut sign = Sign::new(None, APP_ID).ok();
        let mut show = |title: &str, body: &str, stays: bool| if let Some(s) = &mut sign {
            if title.is_empty() { s.hide() } else { s.show(title, body, stays) }
        };
        // a no is not asked again
        let may = keyboard.map(drop);
        let mut platform = Alone { sitting, id: id.to_string(), may: may.clone(), open: None, app: None, front: None, at: None, most: FRONT, of: Pressed::Dictate };
        // where the answer to a command is written
        let mut there = Alone { sitting, id: id.to_string(), may: may.clone(), open: None, app: None, front: None, at: None, most: FRONT, of: Pressed::Command };
        let mut commands = Commands::default();
        // which key began the recording, or was pressed last
        let mut by = Pressed::Dictate;
        let name = id.to_string();
        let typist = Typist::new(sitting, id, move |sitting, work| work.type_all(sitting, &mut Alone { sitting, id: name, may, open: None, app: None, front: None, at: None, most: FRONT_TYPING, of: Pressed::Dictate }));
        let mut dictator = Dictator::default();
        let mut listening = false;
        let told = || sitting.memory(|l: &mut Live| l.notice.clone()).flatten();
        // the last thing that went wrong, once the sign has said it
        let mut said = told();
        let mut writing = false;
        let mut hold = Hold::new(gnome::repeats_after(&Gsettings));
        // the key that is held began the recording: it ends when it is let go
        let mut began = false;
        // pressed while the desktop asked its question
        while rx.try_recv().is_ok() {}
        while !changed() {
            let rec = sitting.memory(|l: &mut Live| l.recorder.clone()).flatten();
            let run = if by == Pressed::Command { commands.dictator.run() } else { dictator.run() }.filter(|r| rec.as_ref().is_some_and(|x| x.goes_on(*r)));
            let came = rx.recv_timeout(Duration::from_millis(100));
            let let_go = came.is_err() && hold.let_go(Instant::now());
            match came {
                // the other key while one is spoken to
                Ok((which, _)) if which != by && run.is_some() => continue,
                Ok((which, at)) => {
                    if by != which {
                        (by, hold) = (which, Hold::new(gnome::repeats_after(&Gsettings)));
                    }
                    match hold.came(at) {
                        Came::Press => {}
                        Came::Again => continue,
                        Came::Unsure => if let Ok((_, next)) = rx.recv_timeout(Hold::NEXT) {
                            hold.came(next);
                            continue;
                        },
                    }
                }
                Err(RecvTimeoutError::Timeout) if let_go && began && run.is_some() => {}
                // enough was said, or as much as is kept
                Err(RecvTimeoutError::Timeout) if !hold.held() && run.is_some_and(|r| rec.as_ref().is_some_and(|x| x.quiet(r).is_some_and(|q| q >= SILENCE))) => {}
                Err(RecvTimeoutError::Timeout) => {
                    // ended in the window
                    if listening && run.is_none() {
                        (listening, writing) = (false, true);
                        if by == Pressed::Dictate {
                            typist.over();
                        }
                    }
                    if writing && !typist.busy() {
                        writing = false;
                        match told().filter(|t| Some(t) != said.as_ref()) {
                            Some(t) => {
                                show("Dictation", &t.1, false);
                                said = Some(t);
                            }
                            None => show("", "", false),
                        }
                    }
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if run.is_some() {
                show("Writing", "", true);
            }
            if by == Pressed::Command {
                // an answer waits for this press, unless other words are selected by now
                if run.is_none() {
                    if let Some(done) = command::pressed(sitting, &mut there, id) {
                        there.open = None;
                        match done {
                            Ok(()) => show("", "", false),
                            Err(why) => show("Selected text", &why, false),
                        }
                        continue;
                    }
                }
                for edge in [DEdge::Down, DEdge::Up] {
                    commands.edge(sitting, id, &mut there, selection, edge);
                }
                (listening, writing) = (commands.dictator.run().is_some(), false);
                began = listening;
                match listening {
                    true => show("Listening", "Say what to do with the selected text: shorter, fix the grammar, as a list, as an email.", true),
                    false => show("Selected text", "Open Commonty to see it.", false),
                }
                continue;
            }
            let mut host = Hosted { sitting, id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false };
            dictator.edge(&mut host, DEdge::Down);
            dictator.edge(&mut host, DEdge::Up);
            listening = dictator.run().is_some();
            began = listening;
            // what goes on, or went wrong, is said once nothing is written any more
            writing = !listening;
            if listening {
                typist.begun();
                // the person may have changed it in GNOME meanwhile
                let key = gnome::key(&Gsettings, Pressed::Dictate).unwrap_or_else(|| key.clone()).replace(['<', '_'], " ").replace('>', "+");
                show("Listening", &format!("Press {} to stop, or stop talking.", key.trim()), true);
            }
        }
        if let (Some(run), Ok(Some(rec))) = (dictator.run().or(commands.dictator.run()), sitting.memory(|l: &mut Live| l.recorder.clone()).ok_or(())) {
            rec.cancel_run(run);
        }
    }
}

fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    while working(sitting) {
        let settings = {
            let own = Own::new(device);
            Api { files: &own, now: now(), sure: None, device: &id, mac: false }.current().map(|c| c.1)
        };
        let Ok(settings) = settings else {
            std::thread::sleep(std::time::Duration::from_secs(1));
            continue;
        };
        let chord = settings.hotkey.clone();
        // the second one, for the text selected in another app: only where it can be written over (`There for Portal`)
        let types = types_past_held_keys();
        let second = if types { command::chord(&settings) } else { Ok(None) };
        let also = second.as_ref().ok().cloned().flatten();
        let (first, more) = (trigger(&chord), also.as_deref().map(trigger));
        let mut wanted = vec![("dictate", "Dictate: hold to talk", first.as_str())];
        wanted.extend(more.as_deref().map(|t| ("command", "Selected text: hold and say what to do with it", t)));
        // the questions: the shortcuts', then the keyboard's, one after the other and before
        // the first dictation, so that nothing is asked while the person is speaking
        let turn = sitting.memory(|l: &mut Live| l.asked).unwrap_or_default();
        let ours = || known::path().is_some_and(|p| known::ours(&p) == Ok(true));
        hotkey_state(device, &format!("Your desktop is asking whether Dictation may use {chord}. Answer its question to go on."));
        let (mut shortcut, closer) = match ask_again(&ours, &mut || bind(None, APP_ID, &wanted)) {
            Ok(b) => b,
            // GNOME before 48: a shortcut of the person's own instead
            Err(PortalError::NoPortal | PortalError::Unknown) if gnome::here(&Gsettings) => return own_key(sitting, &id),
            Err(e) => {
                hotkey_state(device, &shortcut_refused(&e, &chord));
                let _ = sitting.memory(|l: &mut Live| l.known = (e == PortalError::Unknown || ours()).then(|| Known { set: ours(), works: e != PortalError::Unknown }));
                if until_changed(sitting, &id, &chord, turn) {
                    continue;
                }
                return;
            }
        };
        let _ = sitting.memory(|l: &mut Live| {
            l.trigger = shortcut.given.first().cloned().flatten().filter(|t| !t.is_empty());
            // what the page names: the key to press in the other app
            l.own_command = also.as_ref().and_then(|c| shortcut.given.get(1)?.as_ref().map(|now| if now.is_empty() { c.clone() } else { now.clone() }));
            l.known = ours().then_some(Known { set: true, works: true });
        });
        // the lock drops the closer with the sitting's memory, which ends the wait below
        if sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer))).is_none() {
            return;
        }
        if types {
            command_state(device, match (&second, &also) {
                (Err(why), _) => Some(why.clone()),
                (_, Some(c)) => Some(given_as(c, shortcut.given.get(1).and_then(|g| g.as_deref()))),
                // the person wants none
                _ => Some("on".into()),
            });
        }
        let keyboard = if types { may_type(sitting, &id, "Your desktop is asking whether Dictation may type for you. Answer its question to go on.").map(|(kb, closer)| {
            let _ = sitting.memory(|l: &mut Live| l.closers.push(Box::new(closer)));
            kb
        }) } else { Err(NOT_TYPED.to_string()) };
        // the shortcut works either way; if the keyboard was refused, say so now and again with each dictation
        hotkey_state(device, match &keyboard {
            Ok(_) => "on",
            Err(why) => why.as_str(),
        });
        // where the answer to a command is written
        let mut there = Portal { sitting, keyboard: keyboard.clone() };
        let mut commands = Commands::default();
        // whether something is said to it, as far as the last edge showed
        let mut spoken = false;
        let mut sign = if also.is_some() { Sign::new(None, APP_ID).ok() } else { None };
        let mut show = |body: &str| if let Some(s) = &mut sign {
            s.show("Selected text", body, false);
        };
        let typist = Typist::new(sitting, &id, move |sitting, work| work.type_all(sitting, &mut Portal { sitting, keyboard }));
        let mut platform = Portal { sitting, keyboard: Err(String::new()) };
        let mut dictator = Dictator::default();
        while let Some((which, edge)) = shortcut.wait() {
            if !working(sitting) {
                break;
            }
            let edge = match edge {
                Edge::Down => DEdge::Down,
                Edge::Up => DEdge::Up,
            };
            if which == 1 {
                // an answer waits for this press, unless other words are selected by now
                if edge == DEdge::Down && !spoken {
                    if let Some(done) = command::pressed(sitting, &mut there, &id) {
                        if let Err(why) = done {
                            show(&why);
                        }
                        continue;
                    }
                }
                commands.edge(sitting, &id, &mut there, of_kde, edge);
                let rec = sitting.memory(|l: &mut Live| l.recorder.clone()).flatten();
                let before = std::mem::replace(&mut spoken, commands.dictator.run().is_some_and(|r| rec.is_some_and(|x| x.goes_on(r))));
                // said, or nothing was selected: no app comes forward by itself here
                if before && !spoken {
                    show("Open Commonty to see it.");
                }
                continue;
            }
            dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false }, edge);
        }
        if let Ok(rec) = sitting.memory(|l: &mut Live| l.recorder.clone()).flatten().ok_or(()) {
            // the desktop took the shortcut back: a meeting, or what the window records, goes on
            match dictator.run().or(commands.dictator.run()) {
                _ if !working(sitting) => rec.cancel(),
                Some(run) => rec.cancel_run(run),
                None => {}
            }
        }
        return;
    }
}

#[cfg(test)]
mod tests {
    use super::{command, given_as, key_of_v, press_all, rub_out, shortcut_refused, trigger, typing_refused, Stopped, TypeError, BACKSPACE};
    use crate::gnome::Sym;
    use commonty_voice_portal::Error;

    #[test]
    fn a_chord_is_written_as_the_portal_writes_a_trigger() {
        assert_eq!(trigger("Ctrl+Alt+Space"), "CTRL+ALT+space");
        assert_eq!(trigger("Super+F9"), "SUPER+f9");
        assert_eq!(trigger("Fn"), "fn");
        assert_eq!(trigger(""), "");
    }

    #[test]
    fn pasting_presses_the_key_that_has_the_v() {
        let v = |group, of, keycode, level| Sym { keysym: 0x76, group, of, keycode, level };
        // QWERTY and then Dvorak, whose v is on another key; the third, Russian, has none
        let ways = [v(0, 3, 55, 0), v(1, 3, 60, 0)];
        assert_eq!([0, 1, 2].map(|g| key_of_v(&ways, g)), [Some(47), Some(52), Some(47)]);
        // not one that needs another key held, and not where there is none
        assert_eq!(key_of_v(&[v(0, 1, 55, 2)], 0), None);
        assert_eq!(key_of_v(&[], 0), None);
    }

    #[test]
    fn settings_say_what_the_desktop_made_of_the_second_shortcut() {
        let c = "Ctrl+Alt+Shift+Space";
        assert_eq!(given_as(c, Some("Ctrl+Alt+Shift+Space")), "on");
        assert_eq!(given_as(c, Some("Shift+Ctrl+Alt+Space")), "on");
        assert_eq!(given_as(c, Some("")), "on");
        assert!(given_as(c, Some("Ctrl+J")).contains("Ctrl+J"));
        assert!(given_as(c, None).contains("did not give"));
    }

    #[test]
    fn taking_back_stops_where_the_keyboard_goes_elsewhere() {
        let (left, mut pressed) = (std::cell::Cell::new(3), 0);
        let there = || left.replace(left.get() - 1) > 0;
        let done = rub_out(9, &there, &mut |k| {
            assert_eq!(k, BACKSPACE);
            pressed += 1;
            Ok(())
        });
        assert_eq!((pressed, done), (3, Err(TypeError::Refused(command::MOVED_ON.into()))));
        assert_eq!(rub_out(2, &|| true, &mut |_| Ok(())), Ok(()));
    }

    #[test]
    fn a_lock_or_the_desktop_ends_the_typing_at_that_key() {
        let keys: Vec<i32> = (0..20_000).collect();
        let typed = std::cell::RefCell::new(vec![]);
        let mut press = |k| {
            typed.borrow_mut().push(k);
            Ok(())
        };
        assert_eq!(press_all(&keys, &|| typed.borrow().len() < 7, &mut press), Err(Stopped::Locked));
        assert_eq!(typed.borrow().len(), 7, "locked in the middle: not one key more");
        let mut n = 0;
        let ended = press_all(&keys, &|| true, &mut |_| {
            n += 1;
            if n == 3 { Err(Error::Failed("the session was closed".into())) } else { Ok(()) }
        });
        assert_eq!((ended, n), (Err(Stopped::Desktop(Error::Failed("the session was closed".into()))), 3));
        // the wait for a key's answer was ended: the same as before a key
        assert_eq!(press_all(&keys, &|| true, &mut |_| Err(Error::Ended)), Err(Stopped::Locked));
        assert_eq!(press_all(&keys, &|| true, &mut |_| Ok(())), Ok(()));
    }

    #[test]
    fn every_way_the_desktop_can_refuse_says_what_happened_and_what_to_do() {
        let chord = "Ctrl+Alt+Space";
        for e in [Error::NoPortal, Error::Declined, Error::NotBound, Error::Failed("the bus is gone".into())] {
            let m = shortcut_refused(&e, chord);
            // what happened, and a way on: the Record button, or Settings to be asked again
            assert!(m.contains("Record button") || m.contains("Dictation settings"), "{m}");
            assert!(!m.contains("Error") && !m.contains("zbus") && !m.contains("D-Bus"), "{m}");
        }
        assert!(shortcut_refused(&Error::NoPortal, chord).contains("GNOME needs version 48"));
        assert!(shortcut_refused(&Error::Declined, chord).contains("said no"));
        for e in [Error::NoPortal, Error::Declined, Error::Failed("x".into())] {
            let m = typing_refused(&e);
            assert!(m.contains("history") && m.contains("not typed"), "{m}");
        }
        assert!(typing_refused(&Error::Declined).contains("Restart Commonty to be asked again"));
    }
}

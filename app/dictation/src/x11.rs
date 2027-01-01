//! The hotkey and typing on X11 (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting holds the chord
//! (`XGrabKey`) and hands its press and release to the dictator. The thread
//! ends with the sitting, and the grab with it. Wayland sessions have no X11
//! grab: the portal layer (wayland.rs) is theirs.
use super::command::{self, Commands, There};
use super::host::{Hosted, Platform, Typist};
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::dictator::{Before, Dictator, Edge, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::select::Unread;
use commonty_voice::typing;
use commonty_voice_typex::hotkey::{next_of, Edge as XEdge, Hotkey};
use commonty_voice_typex::since::Since;
use commonty_voice_typex::{Error as XError, Typer};
use std::time::Duration;

/// Begins the hotkey for this sitting, once, if there is an X display.
pub fn start_hotkey(device: &Device) {
    // a Wayland session has the portal layer (wayland.rs); a grab on Xwayland would only see X windows
    if std::env::var_os("DISPLAY").is_none() {
        hotkey_state(device, "This session has no X11 display and no portal, so the shortcut is not available");
        return;
    }
    if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return;
    }
    shortcut(device, run);
}

struct X<'a> {
    sitting: &'a Sitting,
    typer: Option<Typer>,
    id: String,
    /// the text typed last, and what happened since
    last: Option<(String, Since, bool)>,
}

impl There for X<'_> {
    fn window(&mut self) -> Option<u64> {
        self.typer.as_ref()?.window()
    }

    fn selected(&mut self) -> Result<String, Unread> {
        self.typer.as_ref().ok_or(Unread::Silent)?.selected()
    }

    fn go_to(&mut self, window: u64) -> bool {
        self.typer.as_mut().is_some_and(|t| t.go_to(window, Duration::from_millis(1500)))
    }

    // X does not say whether a place takes text: letters are never pressed there
    fn put(&mut self, text: &str) -> Result<(), String> {
        if !working(self.sitting) {
            return Err("locked".into());
        }
        self.typer.as_mut().ok_or("There is no X display to write into")?.paste(None, text)
    }

    fn select_back(&mut self, n: usize) -> Result<(), TypeError> {
        let t = self.typer.as_mut().ok_or(TypeError::Unsuitable)?;
        t.select_back(n, &|| working(self.sitting)).map_err(|e| TypeError::Refused(e.to_string()))
    }

    fn let_go(&mut self) {
        let _ = self.typer.as_mut().map(|t| t.to_the_end());
    }
}

/// The app with the keyboard, on a display of its own; None in a Wayland session, where no window can be come back to
pub(crate) fn there(sitting: &Sitting) -> Option<Box<dyn There + '_>> {
    if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
        return None;
    }
    Some(Box::new(X { sitting, typer: Some(Typer::open(None).ok()?), id: device_id(sitting.device()).ok()?, last: None }))
}

impl Platform for X<'_> {
    fn active_app(&mut self) -> Option<String> {
        self.typer.as_ref().and_then(|t| t.active_app())
    }

    fn keys_held(&mut self) -> bool {
        // no display: typing says why
        self.typer.as_ref().is_some_and(|t| t.keys_held())
    }

    fn typed(&mut self, text: &str, stop: bool) {
        let own = Own::new(self.sitting.device());
        // the shortcut is the one key that may be pressed meanwhile
        let chord = || Api { files: &own, now: now(), sure: None, device: &self.id, mac: false }.current().ok().map(|c| c.1.hotkey);
        self.last = (!text.is_empty()).then(chord).flatten().and_then(|c| Since::now(None, &c)).map(|s| (text.to_string(), s, stop));
    }

    fn rest(&mut self) {
        self.last.take_if(|l| !l.1.untouched());
    }

    fn before(&mut self) -> Option<Before> {
        self.rest();
        self.last.as_ref().map(|l| Before::Ours(l.0.clone(), l.2))
    }

    fn take_back(&mut self, n: usize) -> Result<(), TypeError> {
        let (Some(t), Some((_, since, _))) = (self.typer.as_mut(), self.last.as_mut()) else { return Err(TypeError::Unsuitable) };
        let (since, moved) = (std::cell::RefCell::new(since), std::cell::Cell::new(false));
        let there = || {
            moved.set(!since.borrow_mut().same_place());
            !moved.get()
        };
        t.rub_out(n, &|| working(self.sitting) && there()).map_err(|e| TypeError::Refused(if moved.get() { command::MOVED_ON.into() } else { format!("Not all was taken back: {e}") }))
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        let t = self.typer.as_mut().ok_or_else(|| TypeError::Refused("there is no X display to type into".into()))?;
        t.type_plan(&typing::plan(text, mode), &|| working(self.sitting)).map_err(|e| match e {
            XError::NoKey(_) => TypeError::Unsuitable,
            XError::KeysHeld | XError::Stopped => TypeError::Refused(format!("{e}: what you said is in your history")),
            other => TypeError::Refused(other.to_string()),
        })
    }

    fn paste_text(&mut self, _text: &str) -> Result<(), String> {
        // any character is typed by a lent key (typex), so this is only reached on a layout with no key to lend
        Err("that text cannot be typed here: this keyboard has no key to lend".into())
    }
}

pub(crate) fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut held: Option<(String, Hotkey)> = None;
    // the second one, for commands on selected text
    let (mut second, mut commands): (Option<(String, Hotkey)>, _) = (None, Commands::default());
    let mut platform = X { sitting, typer: None, id: id.clone(), last: None };
    let typist = Typist::new(sitting, &id, {
        let id = id.clone();
        move |sitting, work| work.type_all(sitting, &mut X { sitting, typer: Typer::open(None).ok(), id, last: None })
    });
    let mut dictator = Dictator::default();
    while working(sitting) {
        let chord = Own::new(device);
        let Ok((_, settings, _)) = Api { files: &chord, now: now(), sure: None, device: &id, mac: false }.current() else {
            // not readable now: the shortcut that is held stays
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        if held.as_ref().map(|h| h.0.as_str()) != Some(settings.hotkey.as_str()) {
            held = Hotkey::grab(None, &settings.hotkey).ok().map(|h| (settings.hotkey.clone(), h));
            if held.is_none() {
                hotkey_state(device, &format!("{} could not be taken: another program holds it, or it is not a shortcut. Choose another in Settings.", settings.hotkey));
                std::thread::sleep(Duration::from_secs(5));
                continue;
            }
        }
        if platform.typer.is_none() {
            platform.typer = Typer::open(None).ok();
        }
        hotkey_state(device, if platform.typer.is_some() { "on" } else { "The shortcut is held, but this session does not let Dictation type (no XTEST)" });
        let wanted = command::chord(&settings);
        if second.as_ref().map(|h| h.0.as_str()) != wanted.as_ref().ok().and_then(|w| w.as_deref()) {
            second = None;
            if let Ok(Some(c)) = &wanted {
                second = Hotkey::grab(None, c).ok().map(|h| (c.clone(), h));
            }
        }
        command_state(device, Some(match (wanted, &second) {
            (Err(why), _) => why,
            (Ok(Some(c)), None) => format!("{c} could not be taken"),
            _ => "on".into(),
        }));
        let Some((_, hk)) = held.as_mut() else { continue };
        let mut keys = vec![hk];
        keys.extend(second.as_mut().map(|s| &mut s.1));
        let Some((which, edge)) = next_of(&mut keys, Duration::from_millis(500)) else { continue };
        let edge = match edge {
            XEdge::Down => Edge::Down,
            XEdge::Up => Edge::Up,
        };
        if which == 1 {
            commands.edge(sitting, &id, &mut platform, there, edge);
            continue;
        }
        dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false, later: None, scratches: false, stop: false }, edge);
    }
}

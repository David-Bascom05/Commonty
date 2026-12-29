//! The hotkey and typing on Windows (docs/design/dictation.md, The global hotkey,
//! Typing into other apps): a thread of the sitting holds the chord with a
//! low-level keyboard hook (the hook takes the chord's own key and nothing else)
//! and hands its press and release to the dictator. Text is typed with Unicode
//! `SendInput`; where Windows takes none of it (a window that runs as administrator)
//! it says so, and where an app drops the events the clipboard and Ctrl+V are used.
use super::command::{self, Commands, There};
use super::host::{Asked, Hosted, Platform, Typist};
use super::*;
use commonty_app_device::sitting::Sitting;
use commonty_voice::dictator::{Dictator, Edge, TypeError};
use commonty_voice::pipeline::Mode;
use commonty_voice::select::Unread;
use commonty_voice::typing;
use commonty_voice_typewin::{active_app, go_to, keys_held, select_back, secret, selected, takes_text, to_the_end, window, paste_text, run as hook_run, type_plan, Edge as WEdge, Error as WError};
use std::time::{Duration, Instant};

struct Win<'a>(&'a Sitting);

impl There for Win<'_> {
    fn window(&mut self) -> Option<u64> {
        window()
    }

    fn selected(&mut self) -> Result<String, Unread> {
        selected()
    }

    fn go_to(&mut self, it: u64) -> bool {
        go_to(it, Duration::from_millis(1500))
    }

    fn put(&mut self, text: &str) -> Result<(), String> {
        if !takes_text() {
            return Err("The text there can only be read, or its app does not say, so nothing was written".into());
        }
        match self.type_text(text, Mode::Raw) {
            Ok(()) => Ok(()),
            Err(TypeError::Refused(why)) => Err(why),
            Err(TypeError::Unsuitable) => self.paste_text(text),
        }
    }

    fn select_back(&mut self, n: usize) -> Result<(), TypeError> {
        select_back(n, &|| working(self.0)).map_err(|e| TypeError::Refused(e.to_string()))
    }

    fn let_go(&mut self) {
        let _ = to_the_end();
    }
}

pub(crate) fn there(sitting: &Sitting) -> Option<Box<dyn There + '_>> {
    Some(Box::new(Win(sitting)))
}

impl Platform for Win<'_> {
    fn active_app(&mut self) -> Option<String> {
        active_app()
    }

    fn keys_held(&mut self) -> bool {
        keys_held()
    }

    fn secret(&mut self) -> Option<Asked> {
        Some(Box::new(secret()))
    }

    fn type_text(&mut self, text: &str, mode: Mode) -> Result<(), TypeError> {
        type_plan(&typing::plan(text, mode), &|| working(self.0)).map_err(|e| match e {
            // an elevated window takes no input from a program that is not: nothing else is tried
            WError::Blocked => TypeError::Refused(e.to_string()),
            WError::Stopped => TypeError::Refused(format!("{e}: what you said is in your history")),
            _ => TypeError::Unsuitable,
        })
    }

    fn paste_text(&mut self, text: &str) -> Result<(), String> {
        paste_text(text, Duration::from_millis(500)).map_err(|e| e.to_string())
    }
}

/// None: it cannot be read now
fn chords_of(device: &Device, id: &str) -> Option<(String, Result<Option<String>, String>)> {
    let own = Own::new(device);
    Api { files: &own, now: now(), sure: None, device: id, mac: false }.current().ok().map(|c| (c.1.hotkey.clone(), command::chord(&c.1)))
}

pub(crate) fn run(sitting: &Sitting) {
    let device = sitting.device();
    let Ok(id) = device_id(device) else { return };
    let mut platform = Win(sitting);
    let typist = Typist::new(sitting, &id, |sitting, work| work.type_all(sitting, &mut Win(sitting)));
    let (mut dictator, mut commands) = (Dictator::default(), Commands::default());
    while working(sitting) {
        let Some(chords) = chords_of(device, &id) else {
            std::thread::sleep(Duration::from_secs(1));
            continue;
        };
        let (chord, second) = &chords;
        command_state(device, Some(second.as_ref().err().cloned().unwrap_or_else(|| "on".into())));
        let mut all = vec![chord.as_str()];
        all.extend(second.as_ref().ok().and_then(|s| s.as_deref()));
        // held until the sitting ends or the person changes the shortcut (looked at every few seconds)
        let looked = std::cell::Cell::new(Instant::now());
        // first asked when the shortcut is held: only then is it said to work
        let held = std::cell::Cell::new(false);
        let still = || {
            if !held.replace(true) {
                hotkey_state(device, "on");
            }
            if !working(sitting) {
                return false;
            }
            if looked.get().elapsed() > Duration::from_secs(3) {
                looked.set(Instant::now());
                return chords_of(device, &id).is_none_or(|c| c == chords);
            }
            true
        };
        let result = hook_run(&all, &still, |which, e| {
            let edge = match e {
                WEdge::Down => Edge::Down,
                WEdge::Up => Edge::Up,
            };
            if which == 1 {
                return commands.edge(sitting, &id, &mut platform, there, edge);
            }
            dictator.edge(&mut Hosted { sitting, id: &id, platform: &mut platform, typist: Some(&typist), spoken: None, secret: false }, edge);
        });
        if let Err(e) = result {
            hotkey_state(device, &format!("{chord} is not available: {e}."));
            std::thread::sleep(Duration::from_secs(5));
        }
    }
    if let Some(rec) = device.this_sitting().and_then(|s| s.memory(|l: &mut Live| l.recorder.clone())).flatten() {
        rec.cancel();
    }
}

//! What came for the person, told outside the app (docs/design/projects.md,
//! Notifications; docs/design/notifications.md): what the inbox's own choices
//! send as a pop-up, and what is due today
use crate::together::{self, Known, Untold};
use crate::{now, with, Open, APP};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_projects::Workspace;
use commonty_projects::date::Date;
use commonty_projects::notify::Say;
use commonty_shared_notify::Note;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeSet;

// how often it is looked whether a reminder's time has come
const LOOK: std::time::Duration = std::time::Duration::from_secs(5);

/// The issues told of as due today, by this device only
const TOLD: &str = ".commonty/projects/told";

#[derive(Default, PartialEq, Serialize, Deserialize)]
struct Told {
    day: String,
    due: BTreeSet<String>,
}

fn note(s: Say) -> Note {
    Note { app: APP, kind: s.kind.word(), id: s.about, title: s.title, text: s.text, place: json!({ "place": s.place }) }
}

/// Says what is new since the last time, each once. Off the window's threads
pub fn news(sitting: &Sitting) {
    let device = sitting.device();
    // the day is the person's: not said before the window told it
    let day = device.local_now().map(Date::from_unix);
    let got = sitting.memory(|o: &mut Open| {
        let ws = o.ws.as_mut()?;
        let new = ws.to_say(now());
        let seen = day.map(|d| (d, ws.teams.iter().map(|e| e.team.version).sum::<u64>()));
        // the same teams on the same day: nothing else is due
        let due = seen.filter(|s| o.due_seen != Some(*s)).map(|(d, _)| ws.due_on(d, now()));
        o.due_seen = seen;
        Some((new, due))
    });
    let Some(Some((mut said, due))) = got else { return };
    if let (Some(day), Some(due)) = (day, due.filter(|d| !d.is_empty())) {
        said.extend(first_time(device, day, due));
    }
    if !said.is_empty() {
        device.say(said.into_iter().map(note).collect());
    }
    wait(device);
}

/// Waits for the reminders to come, while there are any, and says each at its
/// time. A look every few seconds, not one sleep: another may be chosen
/// meanwhile, the computer may have slept, and a lock ends it
pub(crate) fn wait(device: &Device) {
    let Some(s) = device.this_sitting() else { return };
    let next = |o: &mut Open| o.ws.as_ref().and_then(|w| w.next_reminder(now()));
    if s.memory(|o: &mut Open| next(o).is_none() || std::mem::replace(&mut o.waiting, true)).unwrap_or(true) {
        return;
    }
    let looked = now();
    let began = std::thread::Builder::new().name("projects reminders".into()).spawn(move || {
        let mut looked = looked;
        loop {
            std::thread::sleep(LOOK);
            let from = std::mem::replace(&mut looked, now());
            let Some(come) = s.memory(|o: &mut Open| o.ws.as_ref().and_then(|w| w.next_reminder(from)).is_some_and(|t| t <= now())) else { return };
            if come {
                news(&s);
                s.device().tell_page(APP);
            }
            if s.memory(|o: &mut Open| { o.waiting = next(o).is_some(); o.waiting }) != Some(true) {
                return;
            }
        }
    });
    if let Err(e) = began {
        eprintln!("projects: reminders are told at the next look: {e}");
        if let Some(s) = device.this_sitting() {
            let _ = s.memory(|o: &mut Open| o.waiting = false);
        }
    }
}

/// Says what was shared with the person since the last time, each once: a
/// press opens the team, or the project they are a guest on
pub fn shared(sitting: &Sitting, who: &str) -> Result<(), String> {
    let device = sitting.device();
    let new = Known::read(device).untold();
    if new.is_empty() {
        return Ok(());
    }
    // (what is not read yet is told of in a later round)
    let said: Vec<_> = with(device, who, |w| new.iter().filter_map(|u| Some((u, word(w, u)?))).collect())?;
    let told: Vec<&Untold> = said.iter().map(|s| s.0).collect();
    together::told(device, &told)?;
    device.say(said.into_iter().filter_map(|s| s.1).collect());
    Ok(())
}

// None: not read yet. Some(None): one's own, from another of one's devices
fn word(w: &Workspace, u: &Untold) -> Option<Option<Note>> {
    let team = &w.teams.iter().find(|e| e.team.id == u.team)?.team;
    let note = |by: Option<String>, name: &str, id: &str, place: Value| {
        let title = format!("{} shared {name} with you", by.as_deref().unwrap_or("Someone"));
        Note { app: APP, kind: "shared", id: id.into(), title, text: String::new(), place: json!({ "place": place }) }
    };
    if let Some(id) = &u.project {
        let name = team.projects().iter().find(|p| &p.id == id)?.name.clone();
        return Some(Some(note(u.by.clone(), &name, id, json!({ "kind": "project", "team": u.team, "project": id }))));
    }
    // who put it there wrote the first of it
    let by = &team.changes().iter().min_by_key(|c| c.stamp)?.author;
    let person = team.access().people().into_iter().find(|p| &p.account == by).map(|p| p.name);
    Some((by != &u.me).then(|| note(person, &team.settings().name, &u.team, json!({ "kind": "list", "team": u.team, "scope": "" }))))
}

fn first_time(device: &Device, day: Date, due: Vec<(String, Say)>) -> Vec<Say> {
    let saves = device.saves(APP);
    let read = saves.read_here(TOLD).inspect_err(|e| eprintln!("projects: what was told here: {e}")).ok().flatten();
    let mut told: Told = read.and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    if told.day != day.to_string() {
        told = Told { day: day.to_string(), due: BTreeSet::new() };
    }
    let new: Vec<Say> = due.into_iter().filter(|(id, _)| told.due.insert(id.clone())).map(|d| d.1).collect();
    if !new.is_empty() {
        let kept = serde_json::to_vec(&told).map_err(|e| e.to_string()).and_then(|b| saves.keep_here(TOLD, &b).map_err(|e| e.to_string()));
        if let Err(e) = kept {
            eprintln!("projects: it may be told again: {e}");
        }
    }
    new
}

//! What came for the person, told outside the app (docs/design/projects.md,
//! Notifications; docs/design/notifications.md): what the inbox's own choices
//! send as a pop-up, and what is due today
use crate::{now, Open, APP};
use commonty_app_device::device::Device;
use commonty_app_device::sitting::Sitting;
use commonty_projects::date::Date;
use commonty_projects::notify::Say;
use commonty_shared_notify::Note;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeSet;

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

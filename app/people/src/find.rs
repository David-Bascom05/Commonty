//! Friends in the one search (docs/design/search.md): friends by their
//! username and by the name they show, and whoever has exactly the username
//! that is typed. From what this device has read, and no box or service is
//! asked: a name this device does not know is looked up in Friends.
use crate::{faces, name_of, named, reading};
use commonty_app_device::device::now;
use commonty_app_device::find::{near, says, Ask, Finder, Found, Hit, How};
use commonty_people::list::State;
use serde_json::json;

pub(crate) struct Finds;

impl Finder for Finds {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        let (d, words) = (ask.device(), ask.words.trim_start_matches('@'));
        if ask.ended() || words.is_empty() || !ask.space.is_empty() || !ask.chips.is_empty() || d.bound().is_none_or(|b| b.guest) {
            return Ok(Found::default());
        }
        let (me, st, t) = (d.account_key()?, d.users()?.display_state().0, now());
        let all = reading(ask.sitting())?.all;
        // names and pictures that cannot be read hide no friend
        let faces = faces::faces(ask.sitting()).unwrap_or_else(|e| {
            eprintln!("people: {e}");
            Default::default()
        });
        let mut found = Vec::new();
        for (k, r) in all.people.iter().filter(|(_, r)| r.state_at(t) == State::Friend) {
            let Some(name) = crate::person(k).ok().and_then(|k| name_of(&st, &k)) else { continue };
            let shows = faces::of(&faces, k, r.floor).map(|f| f.name.clone()).unwrap_or_default();
            if says(words, &format!("{shows} {name}")) {
                found.push((k.clone(), name, shows, State::Friend));
            }
        }
        // a username is whole, and somebody's or nobody's
        if let Some(k) = named(&st, &words.to_lowercase()).filter(|k| *k != me) {
            let id = hex::encode(k);
            if !found.iter().any(|f| f.0 == id) {
                found.push((id, name_of(&st, &k).unwrap_or_default(), String::new(), all.of(&k).state_at(t)));
            }
        }
        found.sort_by_cached_key(|(id, name, shows, _)| (near(words, name).min(near(words, shows)), name.clone(), id.clone()));
        let hits = found.into_iter().map(|(id, name, shows, state)| {
            let is = match state {
                State::Friend => "Your friend",
                State::Asked => "Asked to be your friend",
                State::Wants => "Asks to be your friend",
                State::Blocked => "Blocked",
                _ => "Add as a friend",
            };
            let (title, under) = if shows.is_empty() { (name.clone(), is.to_string()) } else { (shows, format!("{name} · {is}")) };
            Hit { id, title, under, at: None, how: How::Named, line: None, picture: None, open: ("friends".into(), json!({ "find": name })) }
        }).collect::<Vec<_>>();
        Ok(Found { n: Some(hits.len()), hits, ..Found::default() })
    }
}

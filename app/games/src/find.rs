//! Games in the one search (docs/design/search.md): the servers a person has
//! or is on, by name, by game and by whose they are, as last heard, and after them
//! the games a member may start a server of. No box and no controller is asked.
use crate::games::{catalogue, live, Live, Source, There};
use commonty_app_device::find::{near, says, Ask, Finder, Found, Hit, How};
use serde_json::json;
use std::sync::Arc;

pub(crate) struct Finds;

impl Finder for Finds {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        if ask.ended() || ask.words.is_empty() || !ask.space.is_empty() || !ask.chips.is_empty() {
            return Ok(Found::default());
        }
        // who is not signed in has none, and a guest's window has no search
        if ask.device().bound().is_none_or(|b| b.joining || b.guest) {
            return Ok(Found::default());
        }
        let src: Arc<dyn Source> = Arc::new(Live::new(ask.device()));
        let hit = |id: String, title: String, under: String, open| Hit { id, title, under, at: None, how: How::Named, line: None, picture: None, open };
        let mut hits: Vec<Hit> = named(live().there(&src)?, &ask.words).into_iter().map(|t| {
            let whose = t.owner.map_or_else(|| "Your server".to_string(), |o| format!("{o}'s server"));
            let game = catalogue().game(&t.game).map(|g| format!("{} · ", g.name)).unwrap_or_default();
            hit(t.id.clone(), t.name, game + &whose, ("gameServer".into(), json!({ "id": t.id })))
        }).collect();
        let mut games: Vec<_> = catalogue().games.iter().filter(|g| says(&ask.words, &g.name)).collect();
        games.sort_by_key(|g| (near(&ask.words, &g.name), g.name.to_lowercase()));
        hits.extend(games.into_iter().map(|g| hit(format!("game:{}", g.id), g.name.clone(), "Start a server".into(), ("games".into(), json!({ "open": g.id })))));
        Ok(Found { n: Some(hits.len()), hits, ..Found::default() })
    }
}

/// Those of `all` that `words` find, the nearest first
pub(crate) fn named(mut all: Vec<There>, words: &str) -> Vec<There> {
    all.retain(|t| !t.name.is_empty() && says(words, &format!("{} {} {}", t.name, t.game.replace('-', " "), t.owner.as_deref().unwrap_or_default())));
    all.sort_by_cached_key(|t| (near(words, &t.name), t.owner.is_some(), t.name.to_lowercase(), t.id.clone()));
    all
}

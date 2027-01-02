//! Movies in the one search (docs/design/search.md): films and shows by their
//! names and years, and shows by an episode's name, from this device's copy
//! of the person's own library. Trash is not in it.
use crate::movies::{opened, shown_as, ME};
use commonty_app_device::find::{narrowing, near, says, Ask, Finder, Found, Hit, How};
use commonty_movies_core::library::Kind;
use serde_json::json;

pub(crate) struct Finds;

impl Finder for Finds {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        // a library that was never opened on this device is not made for a search
        if !ask.space.is_empty() || ask.words.is_empty() || !ask.device().dir.join("movies").join("cache").exists() || ask.chips.iter().any(|c| c.kind != "kind") {
            return Ok(Found::default());
        }
        let o = opened(ask.device(), ME)?;
        let m = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let (lib, now) = (m.library(), commonty_app_device::device::now() as i64);
        let mut all = Vec::new();
        for (n, t) in lib.titles().enumerate() {
            if n % 1024 == 0 && ask.ended() {
                return Ok(Found::default());
            }
            let kind = if t.kind == Kind::Show { "Shows" } else { "Films" };
            if ask.chips.iter().any(|c| c.value != kind) || lib.videos_of(&t.id).next().is_none() {
                continue;
            }
            let (name, year) = shown_as(&m, t, now);
            let called = format!("{name} {}", year.map(|y| y.to_string()).unwrap_or_default());
            // the file's own name says what a title does not
            if says(&ask.words, &called) || lib.videos_of(&t.id).any(|v| says(&ask.words, &format!("{called} {}", v.name))) {
                all.push((t, name, year, kind));
            }
        }
        all.sort_by_cached_key(|(t, name, year, _)| (near(&ask.words, name), name.to_lowercase(), *year, t.id.clone()));
        let chips = narrowing(all.len(), all.iter().map(|a| ("kind", a.3.to_string())), &["kind"], 2, &ask.chips);
        let n = all.len();
        let hits = all.into_iter().take(ask.most).map(|(t, name, year, kind)| Hit {
            id: t.id.clone(), title: if name.is_empty() { "Untitled".into() } else { name },
            under: [if kind == "Shows" { "Show".to_string() } else { "Film".to_string() }].into_iter().chain(year.map(|y| y.to_string())).collect::<Vec<_>>().join(" · "),
            at: None, how: How::Named, line: None, picture: None, open: ("movies".into(), json!({ "title": t.id })),
        }).collect();
        Ok(Found { n: Some(n), more: n > ask.most, hits, chips, ..Found::default() })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::movies::Store;
    use crate::prelude::*;
    use commonty_app_device::device::Device;
    use commonty_app_device::find::{find, held_to, Asked};
    use commonty_app_device::testing::{alone, PIN};
    use commonty_movies_store::Adding;

    fn add(d: &Device, name: &str) -> String {
        let parsed = commonty_movies_core::name::parse(name);
        let kind = if parsed.is_episode() { Kind::Show } else { Kind::Film };
        let a = Adding { name: name.into(), size: name.len() as u64, kind, title: parsed.title.clone(), year: parsed.year, parsed, container: "mp4".into(), tracks: vec![], duration_ms: 60_000, subtitles: vec![], unread: vec![] };
        let o = opened(d, ME).unwrap();
        let mut m = o.lib.write().unwrap();
        let t = m.title_for(&Store(d), a.kind, &a.title, a.year, 100).unwrap();
        let bytes = name.as_bytes().to_vec();
        m.add_file(&Store(d), &|| -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(bytes.clone()))) }, a, &t, 100).unwrap();
        t
    }

    /// The threat: a film in Trash is found
    #[test]
    fn movies_are_found_by_name_and_year_and_trash_by_nothing() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let ask = |w: &str| find(&d, Asked { app: "movies".into(), words: w.into(), by: "t".into(), turn: 1, ..Asked::default() }).unwrap();
        assert!(ask("otters").hits.is_empty() && !d.dir.join("movies").join("cache").exists(), "a search makes no library");
        let (film, show, gone) = (add(&d, "Night of Otters (2016).mp4"), add(&d, "Otters S01E02.mp4"), add(&d, "Otters Gone (1999).mp4"));
        d.movies(&json!({ "do": "trash", "id": gone })).unwrap();
        held_to(&d, "movies", "otters", &[&gone]);
        let f = ask("otters");
        assert_eq!(f.hits.iter().map(|h| (h.id.as_str(), h.under.as_str())).collect::<Vec<_>>(), [(show.as_str(), "Show"), (film.as_str(), "Film · 2016")]);
        assert_eq!(f.hits[1].open, ("movies".into(), json!({ "title": film })));
        assert_eq!(ask("2016 otters").hits.len(), 1);
    }
}

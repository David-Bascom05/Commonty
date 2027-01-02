//! Photos in the one search (docs/design/search.md): what its own search
//! finds (photos_search.rs), by day, place, album, camera and kind, then what
//! the text in a photo says (photos_words.rs), then what looks like the words (photos_by_look.rs), and the chips that narrow it. Hidden and Trash are never in it.
use crate::photos::{library_of, used_here};
use crate::photos_search::{self, MONTHS, Query};
use commonty_app_device::find::{Ask, Chip, Finder, Found, Hit, How, Line, narrowing};
use commonty_photos_core::index::civil;
use commonty_photos_core::library::Item;
use serde_json::json;
use std::collections::HashMap;

type Id = [u8; 32];

/// chips of one kind
pub(crate) const CHIPS: usize = 3;

/// The person's whole library, or, for a program, only these albums of it (by
/// their ids): the name of no other is said, and nothing counted
pub(crate) struct Photos {
    pub(crate) albums: Option<Vec<String>>,
    /// whether names of people find photos: not for a program not given them
    pub(crate) names: bool,
    /// whether a family library may be looked in
    pub(crate) family: bool,
}

pub(crate) static ALL: Photos = Photos { albums: None, names: true, family: true };

fn day(i: &Item) -> (i64, i64, i64) { civil((i.taken + i64::from(i.offset_minutes) * 60).div_euclid(86_400)) }

/// What a photo can be narrowed by, in the chips' order
fn chips_of<'a>(i: &'a Item, town: Option<&'a str>, albums: &'a [&'a str], people: &'a [String]) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = people.iter().map(|p| ("person", p.clone())).collect();
    out.extend(town.map(|t| ("place", t.to_string())));
    out.extend(albums.iter().map(|a| ("album", a.to_string())));
    out.push(("year", day(i).0.to_string()));
    // one kind is enough to say what is asked for most
    if i.media == 1 { out.push(("kind", "Videos".into())); }
    if i.screenshot { out.push(("kind", "Screenshots".into())); }
    if i.favourite { out.push(("kind", "Favourites".into())); }
    out
}

impl Finder for Photos {
    fn ready(&self, device: &commonty_app_device::device::Device) { if used_here(device) { commonty_app_looks::ready(device); } }

    fn find(&self, ask: &Ask) -> Result<Found, String> {
        if !used_here(ask.device()) { return Ok(Found::default()); }
        // a space's library is the person's to look in, never a program's
        if !ask.space.is_empty() { return if self.family { crate::photos_family_find::find(ask) } else { Ok(Found::default()) }; }
        let now = crate::photos::search_now(&library_of(ask.device())?.read(), None);
        // before the library is held: it reads it too
        let named = if self.names { crate::photos_people::names(ask.device()) } else { HashMap::new() };
        // the words are read beside the names, which answer first
        let (show, days) = photos_search::days_apart(&ask.words, now);
        std::thread::scope(|t| {
            let like = t.spawn(|| crate::photos_by_look::like(ask.sitting(), &show));
            self.found(ask, now, &named, days.as_ref(), || like.join().unwrap_or_default())
        })
    }
}

impl Photos {
    fn found(&self, ask: &Ask, now: crate::when::Now, named: &HashMap<String, Vec<String>>, days: Option<&Query>, like: impl FnOnce() -> Vec<(Id, f32)>) -> Result<Found, String> {
        let towns = crate::towns::towns(ask.device());
        // (before the library is held: it is read from storage)
        let texts = (!ask.words.is_empty()).then(|| crate::photos_words::open(ask.device()));
        let p = library_of(ask.device())?;
        let lib = p.read();
        let texts = texts.as_ref().map(|t| t.read());
        let (mut albums, query) = (lib.albums_shown(false), Query::of(&ask.words, now).names(self.names));
        if let Some(given) = &self.albums { albums.retain(|(id, _, _)| given.contains(id)); }
        let of = photos_search::albums_of(&albums);
        // what is known of a photo beside itself, and whether it is asked for at all
        let known = |i: &Item| {
            let albums = of.get(&i.id).map_or(&[][..], Vec::as_slice);
            if self.albums.is_some() && albums.is_empty() { return None; }
            let people = if named.is_empty() { &[][..] } else { named.get(&hex::encode(i.id)).map_or(&[][..], Vec::as_slice) };
            let town = i.place.as_ref().and_then(|p| crate::map::near(p.lat, p.lon));
            let is = if ask.chips.is_empty() { Vec::new() } else { chips_of(i, town, albums, people) };
            ask.chips.iter().all(|c| is.iter().any(|(k, v)| *k == c.kind && *v == c.value)).then_some((town, albums, people))
        };
        // by what is known of it or the larger town near it, or else by the text read in it
        let named_so = |i: &Item, town: Option<&str>, albums: &[&str], people: &[String], read: &dyn Fn(&str) -> bool| {
            let near = || i.place.as_ref().and_then(|p| towns.nearest(p.lat, p.lon));
            query.finds_or(i, town, albums, people, read) || near().is_some_and(|t| query.finds_or(i, Some(&t.name), albums, people, read))
        };
        let (mut found, mut said) = (Vec::new(), Vec::new());
        for (n, i) in lib.timeline().into_iter().filter(|i| !i.hidden).enumerate() {
            if n % 4096 == 0 && ask.ended() { return Ok(Found::default()); }
            let Some((town, albums, people)) = known(i) else { continue };
            let says = |w: &str| texts.as_ref().is_some_and(|t| crate::photos_words::says(t, i, w));
            let to = if ask.words.is_empty() || named_so(i, town, albums, people, &|_| false) { &mut found }
                else if named_so(i, town, albums, people, &says) { &mut said } else { continue };
            to.push((i, town, chips_of(i, town, albums, people)));
        }
        for by in [&mut found, &mut said] { by.sort_by(|a, b| b.0.taken.cmp(&a.0.taken).then(a.0.id.cmp(&b.0.id))); }
        // what only looks like the words comes under what is called so, the nearest first
        let names = found.len();
        found.extend(said);
        let read = found.len();
        if !ask.words.is_empty() && !ask.ended() {
            let by_name: std::collections::HashSet<Id> = found.iter().map(|f| f.0.id).collect();
            for (id, _) in like().into_iter().filter(|(id, _)| !by_name.contains(id)) {
                let Some(i) = lib.get(&id, false).filter(|i| !i.hidden && i.trashed.is_none()) else { continue };
                if let Some((town, albums, people)) = known(i).filter(|(t, a, p)| days.is_none_or(|d| d.finds(i, *t, a, p))) {
                    found.push((i, town, chips_of(i, town, albums, people)));
                }
            }
        }
        let chips: Vec<Chip> = narrowing(found.len(), found.iter().flat_map(|f| f.2.iter().cloned()), &["person", "place", "album", "year", "kind"], CHIPS, &ask.chips);
        let hits = found.iter().take(ask.most).enumerate().map(|(n, (i, town, _))| {
            let (y, m, d) = day(i);
            let id = hex::encode(i.id);
            let on = format!("{d} {} {y}", MONTHS[(m - 1) as usize]);
            Hit {
                title: i.caption.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| i.name.clone()),
                under: town.map_or_else(|| on.clone(), |t| format!("{t}, {on}")),
                at: Some(i.taken), how: if n < names { How::Named } else if n < read { How::Said } else { How::Looks },
                line: (names..read).contains(&n).then(|| crate::photos_words::line(texts.as_ref()?, i, &ask.words)).flatten().map(|line| Line { line, ..Line::default() }),
                picture: lib.has_tile(&i.id).then(|| id.clone()),
                open: ("photo".into(), json!({ "id": id, "view": "timeline", "month": commonty_photos_core::library::entry(i).month(), "media": i.media })),
                id,
            }
        }).collect();
        Ok(Found { n: Some(found.len()), more: found.len() > ask.most, hits, chips, ..Found::default() })
    }
}

/// What looks like the words, for Photos' own view of a search: of what it may show, and not in `found` by its name already
pub(crate) fn like<'a>(s: &commonty_app_device::sitting::Sitting, (typed, now): (&str, crate::when::Now), all: impl Fn(&Id) -> Option<&'a Item>, found: &[(crate::photos_days::Stands, Id)]) -> Vec<Id> {
    let (show, days) = photos_search::days_apart(typed, now);
    let named: std::collections::HashSet<&Id> = found.iter().map(|(_, i)| i).collect();
    crate::photos_by_look::like(s, &show).into_iter().map(|(i, _)| i).filter(|i| !named.contains(i))
        .filter(|i| all(i).is_some_and(|i| days.as_ref().is_none_or(|d| d.finds(i, None, &[], &[])))).collect()
}

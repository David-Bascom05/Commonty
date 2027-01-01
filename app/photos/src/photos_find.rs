//! Photos in the one search (docs/design/search.md): what its own search
//! finds (photos_search.rs), by day, place, album, camera and kind, and the
//! chips that narrow it. Hidden and Trash are never in it.
use crate::photos::{library_of, used_here};
use crate::photos_search::{self, MONTHS, Query};
use commonty_app_device::find::{Ask, Chip, Finder, Found, Hit, How, narrowing};
use commonty_photos_core::index::civil;
use commonty_photos_core::library::Item;
use serde_json::json;

/// chips of one kind
const CHIPS: usize = 3;

/// The person's whole library, or, for a program, only these albums of it (by
/// their ids): the name of no other is said, and nothing counted
pub(crate) struct Photos {
    pub(crate) albums: Option<Vec<String>>,
    /// whether names of people find photos: not for a program not given them
    pub(crate) names: bool,
}

pub(crate) static ALL: Photos = Photos { albums: None, names: true };

fn day(i: &Item) -> (i64, i64, i64) { civil((i.taken + i64::from(i.offset_minutes) * 60).div_euclid(86_400)) }

/// What a photo can be narrowed by, in the chips' order
fn chips_of<'a>(i: &'a Item, town: Option<&'a str>, albums: &'a [&'a str]) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = Vec::new();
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
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        // a shared space's library is the page's own, until it is read here too
        if !ask.space.is_empty() || !used_here(ask.device()) { return Ok(Found::default()); }
        let (held, towns) = (crate::photos_words::open(ask.device()), crate::towns::towns(ask.device()));
        // (worked out before the library is held)
        let people = if self.names { crate::photos_people::names(ask.device()) } else { Default::default() };
        let p = library_of(ask.device())?;
        let lib = p.read();
        let (mut albums, query) = (lib.albums_shown(false), Query::of(&ask.words, crate::photos::search_now(&lib, None)).names(self.names));
        if let Some(given) = &self.albums { albums.retain(|(id, _, _)| given.contains(id)); }
        let (of, words) = (photos_search::albums_of(&albums), held.read());
        let mut found = Vec::new();
        for (n, i) in lib.timeline().into_iter().filter(|i| !i.hidden).enumerate() {
            if n % 4096 == 0 && ask.ended() { return Ok(Found::default()); }
            let town = i.place.as_ref().and_then(|p| crate::map::near(p.lat, p.lon));
            let albums = of.get(&i.id).map_or(&[][..], Vec::as_slice);
            if self.albums.is_some() && albums.is_empty() { continue; }
            let who = people.get(&hex::encode(i.id)).map_or(&[][..], Vec::as_slice);
            let read = |w: &str| crate::photos_words::says(&words, i, w);
            let near = || i.place.as_ref().and_then(|p| towns.nearest(p.lat, p.lon));
            if !ask.words.is_empty() && !query.finds_or(i, town, albums, who, read) && !near().is_some_and(|t| query.finds_or(i, Some(&t.name), albums, who, read)) { continue; }
            let is = chips_of(i, town, albums);
            if ask.chips.iter().all(|c| is.iter().any(|(k, v)| *k == c.kind && *v == c.value)) { found.push((i, town, is)); }
        }
        found.sort_by(|a, b| b.0.taken.cmp(&a.0.taken).then(a.0.id.cmp(&b.0.id)));
        let chips: Vec<Chip> = narrowing(found.len(), found.iter().flat_map(|f| f.2.iter().cloned()), &["place", "album", "year", "kind"], CHIPS, &ask.chips);
        let hits = found.iter().take(ask.most).map(|(i, town, _)| {
            let (y, m, d) = day(i);
            let id = hex::encode(i.id);
            let on = format!("{d} {} {y}", MONTHS[(m - 1) as usize]);
            Hit {
                title: i.caption.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| i.name.clone()),
                under: town.map_or_else(|| on.clone(), |t| format!("{t}, {on}")),
                at: Some(i.taken), how: How::Named, line: None,
                picture: lib.has_tile(&i.id).then(|| id.clone()),
                open: ("photo".into(), json!({ "id": id, "view": "timeline", "month": commonty_photos_core::library::entry(i).month(), "media": i.media })),
                id,
            }
        }).collect();
        Ok(Found { n: Some(found.len()), more: found.len() > ask.most, hits, chips, ..Found::default() })
    }
}

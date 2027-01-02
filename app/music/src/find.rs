//! Music in the one search (docs/design/search.md): the person's own library,
//! from this device's copy of it. Artists, albums and playlists come before
//! songs of an equal name. The catalogues of others are Music's own search:
//! they are asked over the network.
use crate::music::{opened, text_of};
use commonty_app_device::find::{narrowing, near, says, Ask, Finder, Found, Hit, How};
use serde_json::{json, Value};

pub(crate) struct Finds;

struct Thing {
    kind: &'static str,
    id: String,
    title: String,
    under: String,
    view: Value,
}

impl Finder for Finds {
    fn find(&self, ask: &Ask) -> Result<Found, String> {
        // a library that was never opened on this device is not made for a search
        if !ask.space.is_empty() || ask.words.is_empty() || !ask.device().dir.join("music").join("cache").exists() || ask.chips.iter().any(|c| c.kind != "kind") {
            return Ok(Found::default());
        }
        let o = opened(ask.device())?;
        let lib = o.lib.read().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<Thing> = Vec::new();
        let mut take = |is: &str, t: Thing| if says(&ask.words, is) && ask.chips.iter().all(|c| c.value == t.kind) { all.push(t) };
        if ask.ended() {
            return Ok(Found::default());
        }
        let g = lib.grouped();
        for a in g.artists.values() {
            take(&a.name, Thing { kind: "Artists", id: format!("artist:{}", a.key), title: a.name.clone(), under: "Artist".into(), view: json!({ "kind": "artist", "id": a.key }) });
        }
        // the album a song is opened in
        let mut album_of = std::collections::HashMap::new();
        for a in g.albums.values() {
            let id = a.key.id();
            album_of.extend(a.tracks.iter().map(|t| (t.clone(), id.clone())));
            let under = ["Album", &a.artist].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            take(&format!("{} {}", a.title, a.artist), Thing { kind: "Albums", id: format!("album:{id}"), title: a.title.clone(), under, view: json!({ "kind": "album", "id": id }) });
        }
        for p in lib.playlists() {
            take(&p.name, Thing { kind: "Playlists", id: format!("playlist:{}", p.id), title: p.name.clone(), under: "Playlist".into(), view: json!({ "kind": "playlist", "id": p.id }) });
        }
        for (n, t) in lib.tracks().enumerate() {
            if n % 4096 == 0 && ask.ended() {
                return Ok(Found::default());
            }
            let (title, artist, album) = text_of(&t.tags());
            let under = [artist.as_str(), album.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            let view = album_of.get(&t.id).map_or_else(|| json!({ "kind": "songs" }), |a| json!({ "kind": "album", "id": a }));
            take(&format!("{title} {artist} {album}"), Thing { kind: "Songs", id: format!("song:{}", t.id), title, under, view });
        }
        // (a stable sort: artists, albums, playlists and songs stay in this order among equals)
        all.sort_by_cached_key(|t| (near(&ask.words, &t.title), t.kind == "Songs", t.title.to_lowercase(), t.id.clone()));
        let chips = narrowing(all.len(), all.iter().map(|t| ("kind", t.kind.to_string())), &["kind"], 4, &ask.chips);
        let n = all.len();
        let hits = all.into_iter().take(ask.most).map(|t| Hit {
            id: t.id, title: if t.title.is_empty() { "Untitled".into() } else { t.title }, under: t.under, at: None, how: How::Named, line: None, picture: None, open: ("music".into(), json!({ "view": t.view })),
        }).collect();
        Ok(Found { n: Some(n), more: n > ask.most, hits, chips, ..Found::default() })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::music::Store;
    use commonty_app_device::device::Device;
    use commonty_app_device::find::{find, held_to, Asked, Chip};
    use crate::turn_test::{alone, PIN};
    use commonty_music_core::tags::{self, Tags};

    fn add(d: &Device, title: &str, album: &str, artist: &str, pitch: f64) -> String {
        let file = crate::music::tests::wav(8_000, 1, pitch);
        let read = tags::read(file.as_slice()).unwrap();
        let tags = Tags { title: Some(title.into()), album: Some(album.into()).filter(|a: &String| !a.is_empty()), artists: vec![artist.into()], ..Default::default() };
        let o = opened(d).unwrap();
        let mut m = o.lib.write().unwrap();
        m.add_file(&Store(d), &|| -> std::io::Result<Box<dyn std::io::Read>> { Ok(Box::new(std::io::Cursor::new(file.clone()))) }, &read, tags, None, 100).unwrap()
    }

    /// The threat: a song in Trash is found
    #[test]
    fn music_is_found_by_artist_album_and_song_and_trash_by_nothing() {
        crate::register();
        let tmp = tempfile::tempdir().unwrap();
        let d = alone(tmp.path());
        d.unlock(Some(PIN)).unwrap();
        let ask = |w: &str, kind: Option<&str>| find(&d, Asked { app: "music".into(), words: w.into(), by: "t".into(), turn: 1, chips: kind.map(|k| Chip { kind: "kind".into(), value: k.into(), n: None }).into_iter().collect(), ..Asked::default() }).unwrap();
        assert!(ask("river", None).hits.is_empty() && !d.dir.join("music").exists(), "a search makes no library");
        add(&d, "River", "Water", "Ann Lake", 200.0);
        let loose = add(&d, "Down the river", "", "Bo", 300.0);
        let gone = add(&d, "River gone", "Lost", "Cy", 400.0);
        opened(&d).unwrap().lib.write().unwrap().remove(&Store(&d), &gone, 200).unwrap();
        held_to(&d, "music", "river", &["River gone"]);
        let all = ask("river", None);
        assert_eq!(all.hits.iter().map(|h| (h.title.as_str(), h.under.as_str())).collect::<Vec<_>>(), [("River", "Ann Lake · Water"), ("Down the river", "Bo")]);
        assert_eq!(all.hits[0].open.1["view"]["kind"], "album");
        assert_eq!((all.hits[1].id.clone(), all.hits[1].open.1["view"]["kind"].clone()), (format!("song:{loose}"), json!("songs")));
        // the artist before their album and song, and alone by its chip
        let of = ask("ann lake", None);
        assert_eq!(of.hits.iter().map(|h| h.under.as_str()).collect::<Vec<_>>(), ["Artist", "Album · Ann Lake", "Ann Lake · Water"]);
        assert_eq!(ask("ann lake", Some("Albums")).hits.len(), 1);
    }
}

//! Albums and artists are not stored (music.md, The library): they are the
//! grouping of the track entries, computed on the device. An album is its
//! MusicBrainz release when tagged with one, else its album artist and name.
use crate::entry::Track;
use crate::text::plain;
use std::collections::BTreeMap;

pub const VARIOUS: &str = "Various Artists";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AlbumKey {
    Release(String),
    Named { artist: String, album: String },
}

impl AlbumKey {
    /// A stable id for the window and the in-app server.
    pub fn id(&self) -> String {
        let s = match self {
            AlbumKey::Release(m) => format!("r:{m}"),
            AlbumKey::Named { artist, album } => format!("n:{artist}\u{1f}{album}"),
        };
        short_hash(&s)
    }
}

/// 64 bits of FNV-1a in hex: ids for groups the device computes. Not a
/// secret and not stored; only the same on every device.
pub fn short_hash(s: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in s.bytes() {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{h:016x}")
}

/// The artist an album is filed under: its album artist, else Various
/// Artists for a compilation, else the first track artist.
pub fn album_artist(t: &crate::tags::Tags) -> String {
    if let Some(a) = t.album_artists.first() {
        return a.clone();
    }
    if t.compilation {
        return VARIOUS.into();
    }
    t.artists.first().cloned().unwrap_or_default()
}

pub fn album_key(t: &crate::tags::Tags) -> Option<AlbumKey> {
    if let Some(m) = &t.mb_release {
        return Some(AlbumKey::Release(m.clone()));
    }
    let album = t.album.as_deref().map(plain).filter(|a| !a.is_empty())?;
    Some(AlbumKey::Named { artist: plain(&album_artist(t)), album })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Album {
    pub key: AlbumKey,
    pub title: String,
    pub artist: String,
    pub year: Option<i32>,
    /// in disc and track order, then by title
    pub tracks: Vec<String>,
    pub length_ms: u64,
    pub genres: Vec<String>,
    /// the first track's cover
    pub art: Option<String>,
    pub added: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artist {
    pub key: String,
    pub name: String,
    pub albums: Vec<AlbumKey>,
    pub tracks: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grouped {
    pub albums: BTreeMap<AlbumKey, Album>,
    /// by MusicBrainz artist id when known, else the plain name
    pub artists: BTreeMap<String, Artist>,
    /// tracks with no album
    pub loose: Vec<String>,
}

fn artist_key(name: &str, mbid: Option<&String>) -> String {
    match mbid {
        Some(m) => format!("mb:{m}"),
        None => format!("n:{}", plain(name)),
    }
}

/// Group a library's tracks (Trash left out by the caller).
pub fn group<'a>(tracks: impl IntoIterator<Item = &'a Track>) -> Grouped {
    let mut g = Grouped::default();
    let mut order: BTreeMap<AlbumKey, Vec<(u16, u16, String, String)>> = BTreeMap::new();
    let mut arts: BTreeMap<String, String> = BTreeMap::new();
    for t in tracks {
        let tags = t.tags();
        if let Some(art) = &t.art {
            arts.insert(t.id.clone(), art.clone());
        }
        match album_key(&tags) {
            Some(k) => {
                let a = g.albums.entry(k.clone()).or_insert_with(|| Album {
                    key: k.clone(),
                    title: tags.album.clone().unwrap_or_default(),
                    artist: album_artist(&tags),
                    year: tags.year,
                    tracks: Vec::new(),
                    length_ms: 0,
                    genres: Vec::new(),
                    art: None,
                    added: t.added,
                });
                a.length_ms += t.length_ms.unwrap_or(0);
                a.year = match (a.year, tags.year) {
                    (Some(x), Some(y)) => Some(x.min(y)),
                    (x, y) => x.or(y),
                };
                a.added = a.added.max(t.added);
                for genre in &tags.genres {
                    if !a.genres.contains(genre) && a.genres.len() < 8 {
                        a.genres.push(genre.clone());
                    }
                }
                order.entry(k.clone()).or_default().push((
                    tags.disc.unwrap_or(1),
                    tags.track.unwrap_or(u16::MAX),
                    plain(tags.title.as_deref().unwrap_or("")),
                    t.id.clone(),
                ));
                let ak = artist_key(&a.artist, tags.mb_album_artist.as_ref());
                let artist = g.artists.entry(ak.clone()).or_insert_with(|| Artist { key: ak, name: a.artist.clone(), albums: Vec::new(), tracks: Vec::new() });
                if !artist.albums.contains(&k) {
                    artist.albums.push(k.clone());
                }
            }
            None => g.loose.push(t.id.clone()),
        }
        for (i, name) in tags.artists.iter().enumerate() {
            let ak = artist_key(name, tags.mb_artists.get(i));
            let artist = g.artists.entry(ak.clone()).or_insert_with(|| Artist { key: ak, name: name.clone(), albums: Vec::new(), tracks: Vec::new() });
            artist.tracks.push(t.id.clone());
        }
    }
    for (k, mut list) in order {
        list.sort();
        if let Some(a) = g.albums.get_mut(&k) {
            a.tracks = list.into_iter().map(|x| x.3).collect();
            a.art = a.tracks.iter().find_map(|id| arts.get(id).cloned());
        }
    }
    for a in g.artists.values_mut() {
        a.tracks.sort();
        a.tracks.dedup();
    }
    g
}

/// Sort keys the way people expect a library: "The Beatles" under B.
pub fn sort_name(name: &str) -> String {
    let p = plain(name);
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = p.strip_prefix(article) {
            if !rest.is_empty() {
                return rest.to_string();
            }
        }
    }
    p
}

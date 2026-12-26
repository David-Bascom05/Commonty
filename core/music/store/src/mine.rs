//! The person's own records (music.md, The library: `music/p/...`), kept in
//! their own storage whichever library the songs are in, and how two
//! devices' copies of one merge: the same result on every device, whatever
//! order the copies meet in.
use commonty_music_core::entry::TrackRef;
use commonty_music_core::names::ok_id;
use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// Most tracks one playlist or one queue holds.
pub const MOST_TRACKS: usize = 20_000;
/// Longest playlist name, in bytes.
pub const MOST_NAME: usize = 200;

// Later wins; at the same second the larger encoding, so every device
// picks the same one
fn later<T: Serialize + Clone>(a: &T, at_a: i64, b: &T, at_b: i64) -> T {
    match at_a.cmp(&at_b) {
        Ordering::Greater => a.clone(),
        Ordering::Less => b.clone(),
        Ordering::Equal => {
            if serde_json::to_vec(a).unwrap_or_default() >= serde_json::to_vec(b).unwrap_or_default() { a.clone() } else { b.clone() }
        }
    }
}

/// A record that joins keep adding to. Two devices that each stay within a
/// limit can make more of it together: that reads and is changed like any
/// other, and only what would add yet more is refused
pub trait Grows {
    /// each count of it, with the most a person adds up to
    fn counts(&self) -> Vec<(usize, usize)>;
    /// whether it is past a limit, and further than `was`
    fn outgrows(&self, was: &Self) -> bool {
        let was = was.counts();
        self.counts().into_iter().enumerate().any(|(i, (n, most))| n > most && n > was.get(i).map_or(0, |w| w.0))
    }
}
impl Grows for Marks {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.items.len(), MOST_MARKS)] }
}
impl Grows for Subscriptions {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.feeds.len(), MOST_SUBSCRIPTIONS)] }
    // each podcast's episodes too
    fn outgrows(&self, was: &Self) -> bool {
        let of = |s: &Subscriptions, url: &String| s.feeds.get(url).map_or(0, |f| f.played.len());
        (self.feeds.len() > MOST_SUBSCRIPTIONS && self.feeds.len() > was.feeds.len())
            || self.feeds.keys().any(|u| of(self, u) > MOST_PLAYED && of(self, u) > of(was, u))
    }
}
impl Grows for Servers {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.items.len(), MOST_SERVERS)] }
}
impl Grows for Folders {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.items.len(), MOST_FOLDERS), (self.places.len(), MOST_TRACKS)] }
}
impl Grows for Saved {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.items.len(), MOST_SAVED)] }
}
impl Grows for Free {
    fn counts(&self) -> Vec<(usize, usize)> { vec![(self.items.len(), MOST_TRACKS)] }
}

fn ok_ref(r: &TrackRef) -> bool { ok_id(&r.space) && ok_id(&r.id) }

/// A playlist (`music/p/pl/<id>`): references in order, a name, a picture.
/// Removing one leaves `deleted` behind, so a device that still had it does
/// not bring it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Playlist {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<String>,
    pub tracks: Vec<TrackRef>,
    pub changed: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub deleted: bool,
}

impl Playlist {
    pub fn merge(&self, other: &Playlist) -> Playlist { later(self, self.changed, other, other.changed) }
    pub fn valid(&self) -> bool {
        ok_id(&self.id) && self.name.len() <= MOST_NAME && !self.name.chars().any(char::is_control) && self.tracks.len() <= MOST_TRACKS
            && self.tracks.iter().all(ok_ref) && self.picture.as_deref().is_none_or(ok_id)
    }
}

/// A star and a rating (1 to 5) on one track, album or artist.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mark {
    #[serde(default)]
    pub star: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    pub at: i64,
}

/// What a mark is on: a track by id, an album by its group id, an artist by
/// its group key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    Track(String),
    Album(String),
    Artist(String),
}

impl Item {
    pub fn key(&self) -> String {
        match self {
            Item::Track(t) => format!("t:{t}"),
            Item::Album(a) => format!("al:{a}"),
            Item::Artist(a) => format!("ar:{a}"),
        }
    }
}

/// One library's marks (`music/p/marks/<space>`), merged item by item.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marks {
    pub items: BTreeMap<String, Mark>,
}

/// Most marks one library's object keeps.
pub const MOST_MARKS: usize = 100_000;

impl Marks {
    pub fn merge(&self, other: &Marks) -> Marks {
        let mut items = self.items.clone();
        for (k, m) in &other.items {
            let v = match items.get(k) { Some(here) => later(here, here.at, m, m.at), None => m.clone() };
            items.insert(k.clone(), v);
        }
        Marks { items }
    }
    pub fn valid(&self) -> bool {
        self.items.iter().all(|(k, m)| k.len() <= 200 && m.rating.is_none_or(|r| (1..=5).contains(&r)))
    }
}

/// How far the person got in one episode, and whether they finished it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Played {
    pub ms: u64,
    #[serde(default)]
    pub done: bool,
    pub at: i64,
}

/// One subscription: a feed address's show, kept removed (not dropped) so a
/// device that has not heard of the removal cannot bring it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sub {
    pub title: String,
    pub added: i64,
    /// when the subscription (or its removal) was last said
    pub at: i64,
    #[serde(default)]
    pub removed: bool,
    #[serde(default)]
    pub played: BTreeMap<String, Played>,
}

/// The person's podcasts (`music/p/podcasts`), by feed address.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Subscriptions {
    pub feeds: BTreeMap<String, Sub>,
}

pub const MOST_SUBSCRIPTIONS: usize = 500;
pub const MOST_PLAYED: usize = 5000;

fn web_address(u: &str) -> bool {
    u.len() <= 2048 && (u.starts_with("https://") || u.starts_with("http://")) && !u.chars().any(|c| c.is_control() || c == ' ')
}

impl Subscriptions {
    /// Each feed by its later word, and each episode's place by its later word.
    pub fn merge(&self, other: &Subscriptions) -> Subscriptions {
        let mut feeds = self.feeds.clone();
        for (url, theirs) in &other.feeds {
            let merged = match feeds.get(url) {
                None => theirs.clone(),
                Some(mine) => {
                    let (newer, older) = if (theirs.at, &theirs.title) > (mine.at, &mine.title) { (theirs, mine) } else { (mine, theirs) };
                    let mut s = newer.clone();
                    s.added = mine.added.min(theirs.added);
                    s.played = older.played.clone();
                    for (ep, p) in &newer.played {
                        match s.played.get(ep) { Some(o) if (o.at, o.ms) > (p.at, p.ms) => {} _ => { s.played.insert(ep.clone(), p.clone()); } }
                    }
                    s
                }
            };
            feeds.insert(url.clone(), merged);
        }
        Subscriptions { feeds }
    }

    pub fn valid(&self) -> bool {
        self.feeds.iter().all(|(u, s)| web_address(u) && s.title.len() <= 400 && s.title.chars().all(|c| !c.is_control())
            && s.played.keys().all(|e| !e.is_empty() && e.len() <= 512 && e.chars().all(|c| !c.is_control())))
    }

    /// The subscriptions not removed, by address.
    pub fn active(&self) -> impl Iterator<Item = (&String, &Sub)> {
        self.feeds.iter().filter(|(_, s)| !s.removed)
    }
}

/// Another OpenSubsonic server the person added, kept removed (not dropped)
/// so a device that has not heard of the removal cannot bring it back.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Source {
    pub name: String,
    pub base: String,
    pub user: String,
    pub password: String,
    pub added: i64,
    pub at: i64,
    #[serde(default)]
    pub removed: bool,
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "Source({}, {})", self.name, self.base) }
}

/// The servers (`music/p/servers`), by a random id; the later word of each stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Servers {
    pub items: BTreeMap<String, Source>,
}

pub const MOST_SERVERS: usize = 20;

impl Servers {
    pub fn merge(&self, other: &Servers) -> Servers {
        let mut items = self.items.clone();
        for (id, theirs) in &other.items {
            match items.get(id) {
                Some(mine) if (mine.at, &mine.name) >= (theirs.at, &theirs.name) => {}
                _ => { items.insert(id.clone(), theirs.clone()); }
            }
        }
        Servers { items }
    }

    pub fn valid(&self) -> bool {
        self.items.iter().all(|(id, s)| !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric())
            && s.name.len() <= 100 && s.name.chars().all(|c| !c.is_control())
            && (s.base.starts_with("https://") || s.base.starts_with("http://")) && s.base.len() <= 300 && !s.base.chars().any(|c| c.is_control() || c == ' ')
            && !s.user.is_empty() && s.user.len() <= 100 && s.password.len() <= 300)
    }

    pub fn active(&self) -> impl Iterator<Item = (&String, &Source)> { self.items.iter().filter(|(_, s)| !s.removed) }
}

/// One folder of playlists; removed, its word stays, so no device brings it back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    pub at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// Where one playlist was last put: a folder, or none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    pub folder: Option<String>,
    pub at: i64,
}

/// The folders the person's playlists are in (`music/p/folders`), beside the
/// playlists and not in them: an app from before folders neither reads this
/// nor drops it. The later word on each folder and each playlist stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Folders {
    pub items: BTreeMap<String, Folder>,
    #[serde(default)]
    pub places: BTreeMap<String, Place>,
}

pub const MOST_FOLDERS: usize = 1000;

impl Folders {
    pub fn merge(&self, other: &Folders) -> Folders {
        let mut out = self.clone();
        for (id, theirs) in &other.items {
            let f = match out.items.get(id) { Some(mine) => later(mine, mine.at, theirs, theirs.at), None => theirs.clone() };
            out.items.insert(id.clone(), f);
        }
        for (id, theirs) in &other.places {
            let p = match out.places.get(id) { Some(mine) => later(mine, mine.at, theirs, theirs.at), None => theirs.clone() };
            out.places.insert(id.clone(), p);
        }
        out
    }

    pub fn valid(&self) -> bool {
        self.items.iter().all(|(id, f)| ok_id(id) && !f.name.trim().is_empty() && f.name.len() <= MOST_NAME && !f.name.chars().any(char::is_control))
            && self.places.iter().all(|(id, p)| ok_id(id) && p.folder.as_deref().is_none_or(ok_id))
    }

    pub fn active(&self) -> impl Iterator<Item = (&String, &Folder)> { self.items.iter().filter(|(_, f)| !f.removed) }

    /// The folder a playlist is in: none when it was put in none, or its folder is gone.
    pub fn of(&self, playlist: &str) -> Option<&str> {
        let f = self.places.get(playlist)?.folder.as_deref()?;
        self.items.get(f).filter(|f| !f.removed).map(|_| f)
    }
}

/// A record of a catalogue the person saved: what its cover and name are
/// drawn from with no network. Its songs stay with the catalogue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    pub source: String,
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub by: String,
    #[serde(default)]
    pub cover: bool,
    pub at: i64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub removed: bool,
}

/// The saved records (`music/p/saved`), by "<source>/<id>"; the later word
/// on each stands.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Saved {
    pub items: BTreeMap<String, Record>,
}

pub const MOST_SAVED: usize = 5000;

impl Saved {
    pub fn merge(&self, other: &Saved) -> Saved {
        let mut items = self.items.clone();
        for (key, theirs) in &other.items {
            let r = match items.get(key) { Some(mine) => later(mine, mine.at, theirs, theirs.at), None => theirs.clone() };
            items.insert(key.clone(), r);
        }
        Saved { items }
    }

    pub fn valid(&self) -> bool {
        let line = |s: &str, most: usize| s.len() <= most && !s.chars().any(char::is_control);
        self.items.iter().all(|(key, r)| *key == format!("{}/{}", r.source, r.id)
            && !r.source.is_empty() && r.source.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && r.source.len() <= 32
            && !r.id.is_empty() && line(&r.id, 300) && line(&r.title, 1000) && line(&r.by, 1000))
    }

    /// Those saved now, the newest first.
    pub fn active(&self) -> Vec<&Record> {
        let mut all: Vec<&Record> = self.items.values().filter(|r| !r.removed).collect();
        all.sort_by(|a, b| b.at.cmp(&a.at).then_with(|| a.id.cmp(&b.id)));
        all
    }
}

/// The space a playlist names a catalogue's song in: no library's, so an app from before them
/// neither shows such a song nor drops it when it writes the playlist.
pub const FREE: &str = "free";

/// A song of a catalogue's record that is in a playlist: what it is drawn and played from with the
/// catalogue not asked. The song itself stays with the catalogue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FreeSong {
    pub source: String,
    pub record: String,
    pub song: String,
    pub title: String,
    #[serde(default)]
    pub by: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
    pub bytes: u64,
    pub mime: String,
    /// the record's name, whose it is, and whether it has a cover
    pub album: String,
    #[serde(default)]
    pub maker: String,
    #[serde(default)]
    pub cover: bool,
    /// the licence the record is given under, and the page that says so
    #[serde(default)]
    pub licence: String,
    #[serde(default)]
    pub link: String,
    pub at: i64,
}

impl FreeSong {
    /// The id playlists name it by: the same on every device.
    pub fn id(source: &str, record: &str, song: &str) -> String {
        hex::encode(&blake3::derive_key("commonty music free song v1", format!("{source}\n{record}\n{song}").as_bytes())[..16])
    }
}

/// The catalogues' songs that are in the person's playlists (`music/p/free`), by `FreeSong::id`:
/// beside the playlists and not in them, which only name them.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Free {
    pub items: BTreeMap<String, FreeSong>,
}

impl Free {
    pub fn merge(&self, other: &Free) -> Free {
        let mut items = self.items.clone();
        for (id, theirs) in &other.items {
            let s = match items.get(id) { Some(mine) => later(mine, mine.at, theirs, theirs.at), None => theirs.clone() };
            items.insert(id.clone(), s);
        }
        Free { items }
    }

    pub fn valid(&self) -> bool {
        let line = |s: &str, most: usize| s.len() <= most && !s.chars().any(char::is_control);
        self.items.iter().all(|(id, s)| *id == FreeSong::id(&s.source, &s.record, &s.song)
            && !s.source.is_empty() && s.source.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit()) && s.source.len() <= 32
            && !s.record.is_empty() && !s.record.contains('/') && !s.song.is_empty()
            && line(&s.record, 300) && [&s.song, &s.title, &s.by, &s.album, &s.maker, &s.licence, &s.link].iter().all(|x| line(x, 1000)) && line(&s.mime, 100))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Repeat {
    #[default]
    Off,
    All,
    One,
}

/// The queue (`music/p/queue`): what plays, where, shuffled or repeated, so
/// another device carries on. The latest word wins.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub tracks: Vec<TrackRef>,
    pub index: usize,
    pub position_ms: u64,
    #[serde(default)]
    pub shuffle: bool,
    #[serde(default)]
    pub repeat: Repeat,
    pub changed: i64,
    pub device: String,
}

impl Queue {
    pub fn merge(&self, other: &Queue) -> Queue { later(self, self.changed, other, other.changed) }
    pub fn valid(&self) -> bool {
        self.tracks.len() <= MOST_TRACKS && (self.tracks.is_empty() || self.index < self.tracks.len()) && self.tracks.iter().all(ok_ref)
            && (self.device.is_empty() || ok_id(&self.device))
    }
}

/// Settings, Music (`music/p/settings`), the same on every device.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// the original plays on mobile data too (Quality)
    #[serde(default)]
    pub original_on_data: bool,
    /// downloads' and the smart cache's caps in bytes; none for the defaults
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub download_cap: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_cap: Option<u64>,
    /// MusicBrainz, the Cover Art Archive and LRCLIB are asked: once the
    /// person says so
    #[serde(default)]
    pub lookups: bool,
    #[serde(default)]
    pub history_paused: bool,
    #[serde(default)]
    pub changed: i64,
}


impl Settings {
    pub fn merge(&self, other: &Settings) -> Settings { later(self, self.changed, other, other.changed) }
    /// Two devices' settings: made from `base`, each setting as the one that
    /// changed it has it. Without one the later stands whole, but for what
    /// keeps something private: the services are asked only if both say so,
    /// and history runs only if neither paused it. The same either way round
    pub fn joined(base: Option<&Settings>, a: &Settings, b: &Settings) -> Settings {
        fn pick<T: PartialEq + Clone>(was: &T, a: &T, b: &T, last: &T) -> T {
            if a == was { b.clone() } else if b == was { a.clone() } else { last.clone() }
        }
        let last = a.merge(b);
        let mut all = match base {
            Some(was) => Settings {
                original_on_data: pick(&was.original_on_data, &a.original_on_data, &b.original_on_data, &last.original_on_data),
                download_cap: pick(&was.download_cap, &a.download_cap, &b.download_cap, &last.download_cap),
                cache_cap: pick(&was.cache_cap, &a.cache_cap, &b.cache_cap, &last.cache_cap),
                lookups: pick(&was.looks_up(), &a.looks_up(), &b.looks_up(), &last.looks_up()),
                history_paused: pick(&was.history_paused, &a.history_paused, &b.history_paused, &last.history_paused),
                changed: last.changed,
            },
            None => Settings { lookups: a.looks_up() && b.looks_up(), history_paused: a.history_paused || b.history_paused, ..last.clone() },
        };
        // later than either it was made of, so that it stands over both
        if all != last { all.changed = all.changed.saturating_add(1); }
        all
    }
    /// Whether the services are asked: what nobody ever chose (an earlier
    /// default said on) is off
    pub fn looks_up(&self) -> bool { self.lookups && self.changed > 0 }
}

/// What a person last chose of their settings on this device, each by itself,
/// until it is in their storage. A choice is one whatever it was before
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Choices {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub original_on_data: Option<bool>,
    /// (a cap, or none for the default)
    #[serde(skip_serializing_if = "Option::is_none")]
    pub download_cap: Option<Option<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cache_cap: Option<Option<u64>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lookups: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub history_paused: Option<bool>,
}

/// One that does not read is none, and takes no other with it: they are kept
/// in this device's state, beside everything else it holds
impl<'de> Deserialize<'de> for Choices {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Choices, D::Error> {
        let v = serde_json::Value::deserialize(d)?;
        let on = |k: &str| v.get(k).and_then(serde_json::Value::as_bool);
        let cap = |k: &str| v.get(k).and_then(|c| if c.is_null() { Some(None) } else { c.as_u64().map(Some) });
        Ok(Choices { original_on_data: on("original_on_data"), download_cap: cap("download_cap"), cache_cap: cap("cache_cap"), lookups: on("lookups"), history_paused: on("history_paused") })
    }
}

impl Choices {
    pub fn is_empty(&self) -> bool { *self == Choices::default() }
    /// These and `later`, which stands where both chose
    pub fn then(self, later: Choices) -> Choices {
        Choices {
            original_on_data: later.original_on_data.or(self.original_on_data),
            download_cap: later.download_cap.or(self.download_cap),
            cache_cap: later.cache_cap.or(self.cache_cap),
            lookups: later.lookups.or(self.lookups),
            history_paused: later.history_paused.or(self.history_paused),
        }
    }
    /// `s` with these laid over it
    pub fn over(&self, s: &Settings) -> Settings {
        if self.is_empty() { return s.clone(); }
        Settings {
            original_on_data: self.original_on_data.unwrap_or(s.original_on_data),
            download_cap: self.download_cap.unwrap_or(s.download_cap),
            cache_cap: self.cache_cap.unwrap_or(s.cache_cap),
            lookups: self.lookups.unwrap_or(s.looks_up()),
            history_paused: self.history_paused.unwrap_or(s.history_paused),
            // chosen: no longer what nobody chose (`looks_up`)
            changed: s.changed.max(1),
        }
    }
}

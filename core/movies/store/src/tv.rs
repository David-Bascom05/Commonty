//! What a TV gets of Movies (docs/design/tv.md, The shelf): a list of the
//! titles it was given, and an item for each picture, each subtitle and each
//! file's chunk keys. Made on one of the person's devices from the library it
//! holds, and read by the TV, which has nothing else.
//!
//! The list says what a TV draws and plays and no more: no file's own name,
//! no rating, nothing of titles in Trash or not given.
use crate::{art_name, original, Blobs, Movies};
use commonty_movies_core::library::{Kind, Track, Video};
use commonty_movies_core::meta::Found;
use commonty_movies_core::progress::{later, Place};
use commonty_storage::shared::{self, SharedFile};
use commonty_storage::shelf::{self, Item, ShelfKey};
use commonty_storage::Error;
use commonty_storage_media::kept;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The titles a TV was given.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Given {
    /// All there are, and those added later.
    All,
    Titles(BTreeSet<String>),
}

impl Given {
    pub fn has(&self, title: &str) -> bool {
        match self {
            Given::All => true,
            Given::Titles(t) => t.contains(title),
        }
    }
}

/// The list, as sealed on the shelf. Pictures, subtitles and keys are named
/// by their items.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub titles: Vec<OnTv>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnTv {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    pub added: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub overview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    /// A film's one file; a show's episodes in order. Never empty.
    pub files: Vec<File>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct File {
    pub id: String,
    /// an episode's own name, when it is known
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub overview: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<String>,
    pub size: u64,
    pub duration_ms: u64,
    pub container: String,
    pub tracks: Vec<Track>,
    /// language and item, each WebVTT
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<(String, String)>,
    /// the item with its chunk keys (`shared::SharedFile`)
    pub keys: String,
    /// where the person stopped
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<Place>,
}

impl List {
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        serde_json::to_vec(self).map_err(|e| e.to_string())
    }
    pub fn decode(bytes: &[u8]) -> Result<List, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }
}

/// How many places a TV's note holds, the newest: well under what a box takes.
const PLACES: usize = 300;
/// How far a TV's clock may be ahead, in seconds. A place from later than this
/// would win over every later one of the person's.
const AHEAD: i64 = 300;

/// Movies' part of what a TV leaves: where each file was stopped on it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stopped {
    pub places: BTreeMap<String, StoppedAt>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoppedAt {
    pub at: u32,
    pub when: i64,
}

impl Stopped {
    /// `file` was stopped now. Files the list no longer has go, and the
    /// oldest of too many.
    pub fn stop(&mut self, list: &List, file: &str, at: u32, when: i64) {
        self.places.insert(file.to_string(), StoppedAt { at, when });
        let there: BTreeSet<&str> = list.titles.iter().flat_map(|t| &t.files).map(|f| f.id.as_str()).collect();
        self.places.retain(|f, _| there.contains(f.as_str()));
        while self.places.len() > PLACES {
            let Some(oldest) = self.places.iter().min_by_key(|(_, p)| p.when).map(|(f, _)| f.clone()) else { break };
            self.places.remove(&oldest);
        }
    }

    /// Where a file of the list was stopped: here or on another device,
    /// whichever is later.
    pub fn place(&self, f: &File) -> Option<Place> {
        let here = self.places.get(&f.id).map(|p| p.of(f.duration_ms, ""));
        match (&here, &f.place) {
            (Some(a), Some(b)) => Some(later(a, b).clone()),
            _ => here.or_else(|| f.place.clone()),
        }
    }
}

impl StoppedAt {
    // its length and whether it was seen are never the TV's word
    fn of(&self, ms: u64, device: &str) -> Place {
        let of = u32::try_from(ms / 1000).ok().filter(|of| *of > 0);
        Place::new(of.map_or(self.at, |of| self.at.min(of)), of, self.when, device)
    }
}

impl Movies {
    /// Takes in where a TV says films were stopped, kept here and marked to be
    /// sent; whether any was new. A TV is believed for the titles it was given
    /// alone, and never over a later place.
    pub fn stopped_on_tv(&mut self, given: &Given, tv: &str, said: &Stopped, now: i64) -> Result<bool, String> {
        let mut any = false;
        for (video, s) in &said.places {
            let Some(v) = self.library().videos.get(video).filter(|v| given.has(&v.title)) else { continue };
            if s.when > now + AHEAD {
                continue;
            }
            let p = s.of(v.duration_ms, tv);
            let had = self.records().get(&v.title).and_then(|r| r.places.get(video));
            if had.is_some_and(|had| later(had, &p) == had) {
                continue;
            }
            self.place_here(video, p, true)?;
            any = true;
        }
        Ok(any)
    }
}

/// What a TV is to be given now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub list: List,
    /// every item the list names; any other on the shelf may go
    pub items: BTreeSet<String>,
    /// the stored objects its videos are in, for the pass
    pub objects: BTreeSet<[u8; 32]>,
    /// files the TV cannot have yet, each with why: they come when they can
    pub waiting: Vec<(String, String)>,
}

/// Where the parts come from, and where each item goes.
pub struct Making<'a> {
    pub key: &'a ShelfKey,
    /// the library's storage: pictures and subtitles not on this device
    pub from: &'a dyn Blobs,
    /// a stored file's own chunk keys (`Client::keyed_file`: nothing is read or sent for it)
    pub keys: &'a mut dyn FnMut(&str) -> Result<SharedFile, Error>,
    pub put: &'a mut dyn FnMut(Item) -> Result<(), String>,
}

impl Making<'_> {
    fn item(&mut self, shelf: &mut Shelf, plain: &[u8]) -> Result<String, String> {
        let item = self.key.item(plain).map_err(|e| e.to_string())?;
        let name = item.name.clone();
        if shelf.items.insert(name.clone()) {
            (self.put)(item)?;
        }
        Ok(name)
    }
}

impl Movies {
    /// The shelf of a TV given `given`. A picture or a subtitle that cannot
    /// be read now is left out, a video that is not on the boxes yet waits:
    /// neither holds up the rest. An item that cannot be put ends it, since
    /// the list would name what is not there.
    pub fn tv_shelf(&self, given: &Given, make: &mut Making) -> Result<Shelf, String> {
        let mut shelf = Shelf::default();
        let lib = self.library();
        for t in lib.titles().filter(|t| given.has(&t.id)) {
            let found = self.details(&t.id).and_then(|d| d.found.as_ref());
            let videos: Vec<&Video> = match t.kind {
                Kind::Film => lib.film_file(&t.id).into_iter().collect(),
                Kind::Show => lib.episodes(&t.id),
            };
            let mut files = Vec::new();
            for v in videos {
                match self.tv_file(v, found, make, &mut shelf)? {
                    Ok(f) => files.push(f),
                    Err(why) => shelf.waiting.push((v.id.clone(), why)),
                }
            }
            if files.is_empty() {
                continue;
            }
            let art = |f: fn(&Found) -> &Option<String>| found.and_then(|x| f(x).clone());
            let poster = self.tv_art(art(|f| &f.poster).or(t.still.clone()), make, &mut shelf)?;
            let backdrop = self.tv_art(art(|f| &f.backdrop), make, &mut shelf)?;
            shelf.list.titles.push(OnTv {
                id: t.id.clone(),
                kind: t.kind,
                name: t.name.clone(),
                year: t.year,
                added: t.added,
                overview: found.map(|f| f.overview.clone()).unwrap_or_default(),
                poster,
                backdrop,
                files,
            });
        }
        Ok(shelf)
    }

    // the outer error ends the shelf, the inner one is this file's alone
    fn tv_file(&self, v: &Video, found: Option<&Found>, make: &mut Making, shelf: &mut Shelf) -> Result<Result<File, String>, String> {
        let keys = match (make.keys)(&original(&v.content)) {
            Ok(k) => k,
            Err(e) => return Ok(Err(e.to_string())),
        };
        let encoded = shared::encode(&keys);
        if commonty_storage::crypto::padded_len(encoded.len()) + commonty_storage::crypto::OVERHEAD > shelf::MOST {
            return Ok(Err("too large for a TV".into()));
        }
        let keys_item = make.item(shelf, &encoded)?;
        shelf.objects.extend(shelf::objects(&keys));
        let mut subtitles = Vec::new();
        for n in 0..v.subtitles.len() {
            if let Ok((language, text)) = self.subtitle(make.from, &v.id, n) {
                subtitles.push((language, make.item(shelf, text.as_bytes())?));
            }
        }
        let said = found.and_then(|f| f.seasons.get(&v.season.unwrap_or(1))?.get(&v.episode?));
        let still = self.tv_art(said.and_then(|e| e.still.clone()), make, shelf)?;
        Ok(Ok(File {
            id: v.id.clone(),
            name: said.map(|e| e.name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| v.parsed.episode_title.clone()),
            overview: said.map(|e| e.overview.clone()).unwrap_or_default(),
            season: v.season,
            episode: v.episode,
            still,
            size: v.size,
            duration_ms: v.duration_ms,
            container: v.container.clone(),
            tracks: v.tracks.clone(),
            subtitles,
            keys: keys_item,
            place: self.records().values().find_map(|r| r.places.get(&v.id)).cloned().map(|p| Place { device: String::new(), ..p }),
        }))
    }

    fn tv_art(&self, name: Option<String>, make: &mut Making, shelf: &mut Shelf) -> Result<Option<String>, String> {
        match name.and_then(|n| self.art_local(&n).or_else(|| make.from.get(&art_name(&n)).ok().map(std::sync::Arc::new))) {
            Some(jpeg) => make.item(shelf, &jpeg).map(Some),
            None => Ok(None),
        }
    }
}

/// Where byte `at` of a video is in the stored file its keys are for.
pub fn stored_at(at: u64) -> u64 {
    at.saturating_add(kept::HEAD as u64)
}

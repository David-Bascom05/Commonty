//! What a TV gets of Photos (docs/design/tv.md, Photos): the person's own
//! albums they picked for it, one by one. Made on one of their devices, and
//! read by the TV, which has nothing else.
//!
//! A photo without edits is not copied: the TV gets the chunk keys of the
//! screen picture kept of it. One with edits is given as it is shown, drawn
//! here, and never as it was taken: something may be blurred on it. What a TV
//! is told of a photo is when it was taken, its size and its pictures: not
//! where, by what, by whom, or what was written to it.
use crate::library::{original, Photos};
use commonty_photos_core::library::Item;
use commonty_photos_core::{kept, mp4};
use commonty_storage::shared::{self, SharedFile};
use commonty_storage::shelf::{self, Item as OnShelf, ShelfKey};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Photos' part of the list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    pub albums: Vec<Album>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Album {
    pub id: String,
    pub name: String,
    pub photos: Vec<Photo>,
    /// the item with the chunk keys of its photos' files (`Keys`)
    pub keys: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Photo {
    pub id: String,
    pub taken: i64,
    pub offset: i16,
    pub width: u32,
    pub height: u32,
    /// how long a video is; none for a photo
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub video_ms: Option<u32>,
    /// the item with its small picture; a video may have none yet
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<String>,
    /// the item with its whole picture, for one that has edits
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<String>,
    /// what its pictures were made of, under the shelf's key: the same, and
    /// they are not made again
    pub made_of: String,
}

/// By photo, its screen picture's or its video's chunks (`SharedFile`, hex).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys(pub BTreeMap<String, String>);

impl Keys {
    pub fn decode(bytes: &[u8]) -> Result<Keys, String> {
        serde_json::from_slice(bytes).map_err(|e| e.to_string())
    }
    /// One photo's, as a TV opens a file by them.
    pub fn of(&self, photo: &str) -> Result<Vec<u8>, String> {
        hex::decode(self.0.get(photo).ok_or("no such photo")?).map_err(|e| e.to_string())
    }
}

/// What a TV is to be given now.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shelf {
    pub list: List,
    pub items: BTreeSet<String>,
    pub objects: BTreeSet<[u8; 32]>,
    /// photos the TV cannot have yet: they come when they can
    pub waiting: Vec<(String, String)>,
}

/// A photo's small picture and, for one with edits, its whole one, each with
/// the edits drawn.
pub type Pictures = (Vec<u8>, Option<Vec<u8>>);

/// Where the parts come from, and where each item goes.
pub struct Making<'a> {
    pub key: &'a ShelfKey,
    /// a stored file's own chunk keys (`Client::keyed_file`)
    pub keys: &'a mut dyn FnMut(&str) -> Result<SharedFile, String>,
    /// never without the edits: that is an error
    pub pictures: &'a mut dyn FnMut(&Item) -> Result<Pictures, String>,
    /// whether the item is on the shelf already
    pub has: &'a mut dyn FnMut(&str) -> bool,
    pub put: &'a mut dyn FnMut(OnShelf) -> Result<(), String>,
    /// what the TV has now
    pub before: &'a List,
}

type Before<'a> = BTreeMap<&'a str, &'a Photo>;

impl Making<'_> {
    fn item(&mut self, plain: &[u8]) -> Result<String, String> {
        let name = self.key.name(plain);
        if !(self.has)(&name) {
            (self.put)(self.key.item(plain).map_err(|e| e.to_string())?)?;
        }
        Ok(name)
    }
}

impl Photos {
    /// The shelf of a TV that was given `albums`. A photo in Trash or hidden
    /// is in none of them. One that cannot be had now waits and holds up no
    /// other; an item that cannot be put ends it.
    pub fn tv_shelf(&self, albums: &BTreeSet<String>, make: &mut Making) -> Result<Shelf, String> {
        let mut shelf = Shelf::default();
        let before: Before = make.before.albums.iter().flat_map(|a| &a.photos).map(|p| (p.id.as_str(), p)).collect();
        for (id, name, photos) in self.albums_shown(false).into_iter().filter(|a| albums.contains(&a.0)) {
            let (mut out, mut keys) = (Vec::new(), Keys::default());
            for i in photos.iter().filter_map(|p| self.get(p, false)).filter(|i| i.trashed.is_none()) {
                match self.tv_photo(i, make, &before, &mut keys, &mut shelf)? {
                    Ok(p) => out.push(p),
                    Err(why) => shelf.waiting.push((hex::encode(i.id), why)),
                }
            }
            let keys = make.item(&serde_json::to_vec(&keys).map_err(|e| e.to_string())?)?;
            shelf.items.insert(keys.clone());
            shelf.list.albums.push(Album { id, name, photos: out, keys });
        }
        Ok(shelf)
    }

    // the outer error ends the shelf, the inner one is this photo's alone
    fn tv_photo(&self, i: &Item, make: &mut Making, before: &Before, keys: &mut Keys, shelf: &mut Shelf) -> Result<Result<Photo, String>, String> {
        let video = i.media == 1;
        let has_tile = self.has_tile(&i.id);
        if !has_tile && !video {
            return Ok(Err("no picture of it yet".into()));
        }
        let edited = i.edits.as_ref().is_some_and(|r| !r.is_empty());
        if video && edited {
            return Ok(Err("a video with edits".into()));
        }
        let id = hex::encode(i.id);
        let made_of = make.key.name(&serde_json::to_vec(&(&id, i.changed, &i.edits)).map_err(|e| e.to_string())?);
        let file = if edited {
            None
        } else {
            let name = if video { original(&i.content) } else { crate::developed::shown(i)[0].clone() };
            match (make.keys)(&name) {
                Ok(f) => Some(f),
                Err(e) => return Ok(Err(e)),
            }
        };
        let had = before.get(id.as_str()).filter(|p| p.made_of == made_of && p.drawn.is_some() == edited && p.tile.is_some() == has_tile);
        let (tile, drawn) = match had.filter(|p| p.tile.iter().chain(&p.drawn).all(|n| (make.has)(n))) {
            Some(had) => (had.tile.clone(), had.drawn.clone()),
            None if !has_tile => (None, None),
            None => {
                let (tile, whole) = match (make.pictures)(i) {
                    Ok(p) if p.1.is_some() == edited => p,
                    Ok(_) => return Ok(Err("its edits are not drawn".into())),
                    Err(e) => return Ok(Err(e)),
                };
                (Some(make.item(&tile)?), whole.map(|w| make.item(&w)).transpose()?)
            }
        };
        shelf.items.extend(tile.iter().chain(&drawn).cloned());
        if let Some(f) = file {
            shelf.objects.extend(shelf::objects(&f));
            keys.0.insert(id.clone(), hex::encode(shared::encode(&f)));
        }
        Ok(Ok(Photo { id, taken: i.taken, offset: i.offset_minutes, width: i.width, height: i.height, video_ms: video.then_some(i.duration_ms), tile, drawn, made_of }))
    }
}

/// How much of a video's kept form `playable` reads.
pub const HEAD: u64 = kept::HEAD as u64;

/// Where a video's playable file starts in its kept form, and how long it is,
/// from the form's opening `HEAD` bytes.
pub fn playable(head: &[u8]) -> Result<(u64, u64), String> {
    let (codec, total) = kept::head(head)?;
    if codec != kept::STORED && codec != mp4::ID {
        return Err("not a video kept to play".into());
    }
    Ok((HEAD + mp4::playable_at(codec), total))
}

//! What a photo consists of in storage, for keeping it on a device
//! ("Keep on this device": docs/design/photos.md, Kept on this device)
use super::*;

/// What a person can keep on a device, by an id of its own that outlives a
/// rename: one photo, an album, a view
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    Photo([u8; 32]),
    Album(String),
    View(View),
}

impl Kept {
    /// "p/<id>", "a/<album>", "timeline" or "favourites". Hidden and Trash are
    /// nothing to keep
    pub fn parse(id: &str) -> Option<Kept> {
        match id {
            "timeline" => return Some(Kept::View(View::Timeline)),
            "favourites" => return Some(Kept::View(View::Favourites)),
            _ => {}
        }
        match id.split_once('/')? {
            ("p", i) => commonty_photos_core::fingerprint::parse(i).map(Kept::Photo),
            ("a", a) if !a.is_empty() => Some(Kept::Album(a.into())),
            _ => None,
        }
    }
}

impl Photos {
    /// The stored names of all that `what` is now: each photo as it was added,
    /// its pictures for the screen, and the packs its tiles are in. None where
    /// there is no such thing. A hidden photo is never among them, nor is one
    /// in Trash
    pub fn files_of(&self, what: &Kept) -> Option<Vec<String>> {
        let shown = |i: &[u8; 32]| self.get(i, false).filter(|x| !x.hidden && x.trashed.is_none());
        let ids: Vec<[u8; 32]> = match what {
            Kept::Photo(i) => vec![shown(i)?.id],
            Kept::Album(a) => self.lib.albums.get(a)?.items.iter().filter(|i| shown(i).is_some()).copied().collect(),
            // all photos: one that is archived stays on the device
            Kept::View(View::Timeline) => self.timeline().into_iter().map(|i| i.id).collect(),
            Kept::View(v) => self.listed(*v, false).into_iter().map(|(_, i)| i).collect(),
        };
        let mut names = BTreeSet::new();
        for i in &ids {
            let Some(item) = shown(i) else { continue };
            names.insert(original(&item.content));
            // what moves of it
            names.extend(self.lib.parts(i).iter().filter_map(|p| self.lib.get(p)).map(|p| original(&p.content)));
            // one with no picture yet has no tile either
            let tiles: Vec<_> = [Size::Grid, Size::Grid2x].iter().filter_map(|s| self.packs.at.get(&at_key(*s, i))).collect();
            if !tiles.is_empty() {
                names.extend([screen_name(i), half_name(i)]);
            }
            names.extend(tiles.into_iter().cloned());
        }
        Some(names.into_iter().collect())
    }
}

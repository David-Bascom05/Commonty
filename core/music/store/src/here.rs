//! What of a library a person keeps on this device (music.md, Downloads and the
//! smart cache): which stored files a song, an album or a playlist is now. The
//! device brings and keeps them; this only says which they are.
use crate::Music;
use commonty_music_core::entry::Track;
use commonty_music_core::names::{ok_id, Library};

/// A thing that can be kept, by the id the list of kept things has
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// `t/<track>`
    Song(String),
    /// `a/<album>`: every song filed under it, those added later too
    Album(String),
    /// `p/<playlist>`: its songs of this library
    Playlist(String),
    /// `all`: every song
    All,
}

impl Kept {
    pub fn parse(id: &str) -> Option<Kept> {
        if id == "all" { return Some(Kept::All); }
        let (kind, rest) = id.split_once('/')?;
        let rest = ok_id(rest).then(|| rest.to_string())?;
        match kind { "t" => Some(Kept::Song(rest)), "a" => Some(Kept::Album(rest)), "p" => Some(Kept::Playlist(rest)), _ => None }
    }
}

impl Music {
    /// The songs `what` is now, none twice; None: no such thing, or it is in Trash
    pub fn kept_songs(&self, what: &Kept) -> Option<Vec<&Track>> {
        match what {
            Kept::All => Some(self.tracks().collect()),
            Kept::Song(id) => self.tracks().find(|t| t.id == *id).map(|t| vec![t]),
            Kept::Album(id) => {
                let g = self.grouped();
                let of: std::collections::HashSet<&String> = g.albums.values().find(|a| a.key.id() == *id)?.tracks.iter().collect();
                Some(self.tracks().filter(|t| of.contains(&t.id)).collect())
            }
            Kept::Playlist(id) => {
                let p = self.playlist(id).filter(|p| !p.deleted)?;
                let of: std::collections::HashSet<&String> = p.tracks.iter().filter(|r| r.space == self.space()).map(|r| &r.id).collect();
                Some(self.tracks().filter(|t| of.contains(&t.id)).collect())
            }
        }
    }

    /// The stored files of `what`: each song as it was added, its small copy
    /// (either may be what plays), its cover and its words. One that a song has
    /// none of is not in storage: who asks looks what is
    pub fn files_of(&self, what: &Kept) -> Option<Vec<String>> {
        let mut out = std::collections::BTreeSet::new();
        for t in self.kept_songs(what)? {
            let names = [Library::original(&t.original), t.small.as_deref().and_then(Library::small), t.art.as_deref().and_then(Library::art), Library::lyrics(&t.id)];
            out.extend(names.into_iter().flatten().map(|n| n.as_str().to_string()));
        }
        Some(out.into_iter().collect())
    }
}

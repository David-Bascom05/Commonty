//! What of a library a person keeps on this device (movies.md, Downloads):
//! which stored files a film, a season or a show's next episodes are now. The
//! device brings and keeps them; this only says which they are.
use crate::{original, Movies};
use commonty_movies_core::library::{Kind, Video};
use commonty_movies_core::progress;
use std::collections::BTreeSet;

/// A thing that can be kept, by the id the list of kept things has
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// `f/<title>`: the file a film plays
    Film(String),
    /// `s/<show>/<season>`: a season's episodes, those added later too
    Season(String, u32),
    /// `n/<show>`: the next episodes not watched, as many as the person chose
    Next(String),
    /// `v/<video>`: one file, whatever the person plays
    Video(String),
}

impl Kept {
    pub fn parse(id: &str) -> Option<Kept> {
        let (kind, rest) = id.split_once('/')?;
        let ok = |s: &str| progress::ok_id(s).then(|| s.to_string());
        match kind {
            "f" => ok(rest).map(Kept::Film),
            "n" => ok(rest).map(Kept::Next),
            "v" => ok(rest).map(Kept::Video),
            "s" => {
                let (show, n) = rest.split_once('/')?;
                let season: u32 = n.parse().ok()?;
                // one season has one id
                (season.to_string() == n).then_some(())?;
                Some(Kept::Season(ok(show)?, season))
            }
            _ => None,
        }
    }

    pub fn id(&self) -> String {
        match self {
            Kept::Film(t) => format!("f/{t}"),
            Kept::Season(t, n) => format!("s/{t}/{n}"),
            Kept::Next(t) => format!("n/{t}"),
            Kept::Video(v) => format!("v/{v}"),
        }
    }
}

fn season(v: &Video) -> u32 { v.season.unwrap_or(1) }

impl Movies {
    fn watched_here(&self) -> BTreeSet<&str> { progress::watched(self.records()) }

    // a show's episodes, and those that came in as it and are in another now
    fn episodes_of(&self, show: &str) -> Vec<&Video> {
        let lib = self.library();
        let mut of = lib.episodes(show);
        of.extend(lib.videos.values().filter(|v| v.from.as_deref() == Some(show) && v.title != show && v.trashed.is_none() && lib.titles.get(&v.title).is_some_and(|t| t.trashed.is_none())));
        of
    }

    // the next episodes not watched, over the show's seasons
    fn next_of(&self, show: &str) -> Vec<&Video> {
        let watched = self.watched_here();
        let ahead = usize::from(self.prefs().ahead.clamp(1, 20));
        self.episodes_of(show).into_iter().filter(|e| !watched.contains(e.id.as_str())).take(ahead).collect()
    }

    /// The videos `what` is now; None: no such thing, or it is in Trash
    pub fn kept_videos(&self, what: &Kept) -> Option<Vec<&Video>> {
        let lib = self.library();
        let title = |id: &str, kind: Kind| lib.titles.get(id).filter(|t| t.trashed.is_none() && t.kind == kind);
        match what {
            Kept::Film(t) => { title(t, Kind::Film)?; lib.film_file(t).map(|v| vec![v]) }
            Kept::Video(v) => {
                let v = lib.videos.get(v).filter(|v| v.trashed.is_none())?;
                lib.titles.get(&v.title).filter(|t| t.trashed.is_none())?;
                Some(vec![v])
            }
            Kept::Next(show) => { title(show, Kind::Show)?; Some(self.next_of(show)) }
            Kept::Season(show, n) => {
                title(show, Kind::Show)?;
                let mut of: Vec<&Video> = self.episodes_of(show).into_iter().filter(|e| season(e) == *n).collect();
                if of.is_empty() { return None; }
                if self.prefs().auto_remove {
                    // what is watched goes, and the next ones come
                    let watched = self.watched_here();
                    of.retain(|e| !watched.contains(e.id.as_str()));
                    for e in self.next_of(show) { if !of.iter().any(|x| x.id == e.id) { of.push(e); } }
                }
                Some(of)
            }
        }
    }

    /// The stored files of `what`: each video as it was added, and its subtitles
    pub fn files_of(&self, what: &Kept) -> Option<Vec<String>> {
        Some(self.kept_videos(what)?.into_iter().flat_map(|v| std::iter::once(original(&v.content)).chain(v.subtitles.iter().map(|s| s.1.clone()))).collect())
    }

    /// The one file a video is played from, as storage has it
    pub fn stored_video(&self, video: &str) -> Option<String> {
        self.library().videos.get(video).map(|v| original(&v.content))
    }

    /// What this device downloaded before "Keep on this device" was one piece
    /// for every app, as what is to be kept now, and what it is called. A
    /// season all of which is here is that season; with watched downloads
    /// going by themselves, a show's are its next episodes.
    pub fn taken_over(&self) -> Vec<(String, Kept, String)> {
        let lib = self.library();
        let held = self.downloads();
        let mut out = Vec::new();
        for (id, d) in held {
            if d.moved { continue; }
            let Some(v) = lib.videos.get(id).filter(|v| v.trashed.is_none()) else { continue };
            let Some(t) = lib.titles.get(&v.title).filter(|t| t.trashed.is_none()) else { continue };
            let (what, name) = match t.kind {
                Kind::Film if lib.film_file(&t.id).is_some_and(|f| f.id == *id) => (Kept::Film(t.id.clone()), t.name.clone()),
                Kind::Film => (Kept::Video(id.clone()), t.name.clone()),
                Kind::Show => {
                    let n = season(v);
                    if lib.episodes(&t.id).iter().filter(|e| season(e) == n).all(|e| held.contains_key(&e.id)) {
                        (Kept::Season(t.id.clone(), n), format!("{}, season {n}", t.name))
                    } else if self.prefs().auto_remove {
                        (Kept::Next(t.id.clone()), format!("{}, next episodes", t.name))
                    } else {
                        (Kept::Video(id.clone()), v.episode.map_or_else(|| t.name.clone(), |e| format!("{}, season {n} episode {e}", t.name)))
                    }
                }
            };
            out.push((id.clone(), what, name));
        }
        out
    }

    /// These downloads are kept as `what` from now on: their old parts play on
    /// until all of it is there
    pub fn download_moved(&mut self, moved: &[(String, Kept)]) -> Result<(), String> {
        for (id, what) in moved {
            if let Some(d) = self.downloads_mut().get_mut(id) { d.moved = true; d.kept_as = what.id(); }
        }
        self.save()
    }
}

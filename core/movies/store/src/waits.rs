//! What a person changed in a shared library and is not there yet. It is
//! shown on this device at once, over each reading of the library, until it
//! has been carried there: kept in the account's saves by the app, which asks
//! again by itself (app/movies/src/movies_waits.rs).
use crate::{art_name, details_name, record, title_name, video_name, Blobs, Details, Movies, Title, Video};
use commonty_movies_core::library::{Kind, Library};
use commonty_movies_core::name::Parsed;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// One change, by what it leaves behind: made twice, it is as made once
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "do")]
pub enum Change {
    Trash { id: String, at: i64 },
    /// `when` the title went to Trash: what went with it comes back with it
    Restore { id: String, when: Option<i64> },
    Rename { id: String, name: String, year: Option<u32>, unmatched: bool },
    /// episodes under one show; `named`: the show takes the name
    Together { show: String, named: bool, name: String, videos: Vec<String> },
    /// a still from the film's own frames, its picture on this device
    Still { id: String, art: String },
}

impl Change {
    /// The title it is of
    pub fn id(&self) -> &str {
        match self {
            Change::Trash { id, .. } | Change::Restore { id, .. } | Change::Rename { id, .. } | Change::Still { id, .. } => id,
            Change::Together { show, .. } => show,
        }
    }
    /// The words the person typed for it
    pub fn typed(&self) -> Option<&str> {
        match self {
            Change::Rename { name, .. } | Change::Together { name, .. } => Some(name),
            _ => None,
        }
    }
    /// Whether the app made it, and no person
    pub fn by_the_app(&self) -> bool {
        matches!(self, Change::Still { .. })
    }
    fn names(&self) -> bool {
        matches!(self, Change::Rename { .. } | Change::Together { named: true, .. })
    }
    fn title(&self, t: &mut Title) {
        match self {
            // one in Trash already keeps its day
            Change::Trash { at, .. } => {
                t.trashed.get_or_insert(*at);
            }
            Change::Restore { .. } => t.trashed = None,
            Change::Rename { name, year, unmatched, .. } => {
                t.name.clone_from(name);
                (t.year, t.tmdb, t.unmatched) = (*year, None, *unmatched);
            }
            Change::Together { named: true, name, .. } => {
                t.name.clone_from(name);
                (t.year, t.tmdb, t.unmatched) = (None, None, false);
            }
            Change::Together { .. } => {}
            Change::Still { art, .. } => t.still = Some(art.clone()),
        }
    }
    // `day`: the one its title is in Trash since
    fn video(&self, v: &mut Video, day: Option<i64>) {
        match self {
            Change::Trash { at, .. } => {
                v.trashed.get_or_insert(day.unwrap_or(*at));
            }
            Change::Restore { when, .. } if v.trashed == *when || v.trashed == day => v.trashed = None,
            Change::Together { show, name, .. } => {
                if v.title != *show {
                    v.from = Some(std::mem::replace(&mut v.title, show.clone()));
                }
                v.parsed.title.clone_from(name);
            }
            _ => {}
        }
    }
    // the videos it is of
    fn videos(&self, lib: &Library) -> Vec<String> {
        match self {
            Change::Trash { id, .. } | Change::Restore { id, .. } => lib.videos.values().filter(|v| v.title == *id).map(|v| v.id.clone()).collect(),
            Change::Together { videos, .. } => videos.clone(),
            _ => vec![],
        }
    }
}

/// A change with what it needs of this device, to be carried with the library free
pub struct Carried {
    change: Change,
    videos: Vec<String>,
    art: Option<Vec<u8>>,
}

/// What came of carrying one
#[derive(Debug, PartialEq, Eq)]
pub enum Made {
    There,
    /// the title was deleted there meanwhile
    Gone,
    /// nothing is made yet: the title went to Trash on another day than the
    /// restore says, and its files are found by that day. Keep this one in its
    /// place, then carry it: a line lost half way would lose the day
    Dated(Change),
}

/// Made in the library itself, each record read fresh. A film's days in Trash
/// begin now, when it gets there, however long that waited
pub fn carry(b: &dyn Blobs, c: &Carried, now: i64) -> Result<Made, String> {
    let there: BTreeSet<String> = b.list("movies/")?.into_iter().map(|(n, _)| n).collect();
    let title = title_name(c.change.id());
    if !there.contains(&title) {
        return Ok(Made::Gone);
    }
    let mut change = c.change.clone();
    match &mut change {
        Change::Trash { at, .. } => *at = now,
        Change::Restore { id, when } => {
            let t: Title = serde_json::from_slice(&b.get(&title)?).map_err(|e| format!("{title} cannot be read, so it is kept: {e}"))?;
            if t.trashed.is_some() && t.trashed != *when {
                return Ok(Made::Dated(Change::Restore { id: id.clone(), when: t.trashed }));
            }
        }
        _ => {}
    }
    if let Change::Still { art, .. } = &c.change {
        // made again from the film, where this device has it no more
        let Some(jpeg) = &c.art else { return Ok(Made::There) };
        b.put(&art_name(art), jpeg)?;
    }
    let mut day = None;
    if !matches!(change, Change::Together { named: false, .. }) {
        day = record::change(b, &title, |t: &mut Title| change.title(t))?.trashed;
    }
    if c.change.names() {
        Movies::put_json(b, &details_name(c.change.id()), &Details { looked: 0, found: None })?;
    }
    for name in c.videos.iter().map(|v| video_name(v)).filter(|n| there.contains(n)) {
        record::change(b, &name, |v: &mut Video| change.video(v, day))?;
    }
    Ok(Made::There)
}

impl Movies {
    /// All that waits, in its order: shown from now on, over what is read
    pub fn set_waiting(&mut self, all: Vec<Change>) -> Result<(), String> {
        if self.waiting == all {
            return Ok(());
        }
        // of one that waits no more, what is there now is read again
        for c in std::mem::take(&mut self.waiting) {
            if !all.contains(&c) {
                self.read_again(&c);
            }
        }
        self.waiting = all;
        self.lay();
        self.follow();
        self.save()
    }

    // what waits, over the library as it was read
    pub(crate) fn lay(&mut self) {
        for c in &self.waiting {
            let lib = &mut self.local.lib;
            let day = lib.titles.get(c.id()).and_then(|t| t.trashed);
            for id in c.videos(lib) {
                if let Some(v) = lib.videos.get_mut(&id) {
                    c.video(v, day);
                }
            }
            if let Some(t) = lib.titles.get_mut(c.id()) {
                c.title(t);
                if c.names() {
                    self.local.details.insert(c.id().to_string(), Details { looked: 0, found: None });
                }
            }
        }
    }

    /// One that will not be made: what it changed is read again at the next refresh
    pub fn unlay(&mut self, c: &Change) -> Result<(), String> {
        self.read_again(c);
        self.save()
    }
    fn read_again(&mut self, c: &Change) {
        for id in c.videos(&self.local.lib) {
            self.local.stamps.remove(&video_name(&id));
        }
        self.local.stamps.remove(&title_name(c.id()));
        self.local.stamps.remove(&details_name(c.id()));
    }

    /// Whether this file's days in Trash are as storage has them: read there,
    /// and nothing changed here waits for it or its title
    pub(crate) fn days_known(&self, v: &Video) -> bool {
        let read = |n: &str| self.local.stamps.contains_key(n);
        read(&video_name(&v.id))
            && (!self.local.lib.titles.contains_key(&v.title) || read(&title_name(&v.title)))
            && !self.waiting.iter().any(|c| c.id() == v.title || matches!(c, Change::Together { videos, .. } if videos.contains(&v.id)))
    }
    pub(crate) fn waits_for(&self, title: &str) -> bool {
        self.waiting.iter().any(|c| c.id() == title)
    }

    pub fn carried(&self, change: Change) -> Carried {
        let art = match &change {
            Change::Still { art, .. } => self.art_local(art).map(|a| a.to_vec()),
            _ => None,
        };
        Carried { videos: change.videos(&self.local.lib), art, change }
    }

    /// Where these episodes go, put together under `name`: the show, and
    /// whether it takes the name
    pub fn joins(&self, videos: &[String], name: &str) -> Result<(String, bool), String> {
        let lib = &self.local.lib;
        let first = videos.first().and_then(|v| lib.videos.get(v)).ok_or("no such episode")?.title.clone();
        let apart: Vec<&str> = lib.apart(&first).iter().map(|v| v.id.as_str()).collect();
        if !videos.iter().all(|v| apart.contains(&v.as_str())) {
            return Err("these are of a show already".into());
        }
        let named = Parsed { title: name.to_string(), ..Default::default() };
        Ok(lib.find_title(Kind::Show, &named).map_or((first, true), |t| (t.id.clone(), false)))
    }

    /// A picture of this library's, on this device only so far: its name
    pub fn art_here(&self, what: &str, jpeg: &[u8]) -> Result<String, String> {
        let name = self.art_named(what);
        self.disk.put(&art_name(&name), jpeg)?;
        self.keep_art(&name, jpeg.to_vec());
        Ok(name)
    }
}

//! A library of films and shows (movies.md, The library): a video entry per
//! file, a title per film or show, and the questions the screens ask of
//! them (a show's seasons, the episode it goes on with, Continue watching,
//! Recently added). Each entry is its own object in storage, written only
//! when it changes.
use crate::name::{self, Parsed};
use crate::progress::{Place, Records};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind { Film, Show }

/// A track of a file, as the device read it at import.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    /// "video", "audio" or "text"
    pub kind: String,
    /// as MediaSource names it ("avc1.640028", "mp4a.40.2") or the
    /// container's own name when it has none ("V_MPEG2", "A_AC3")
    pub codec: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub language: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
}

/// One file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Video {
    pub id: String,
    /// the stored original's content name
    pub content: String,
    /// the file's own name, as it came
    pub name: String,
    pub size: u64,
    #[serde(default)]
    pub duration_ms: u64,
    /// "mp4", "mov", "mkv", "webm", "avi", …
    pub container: String,
    #[serde(default)]
    pub tracks: Vec<Track>,
    pub parsed: Parsed,
    /// the title it belongs to
    pub title: String,
    /// the show it came in as, where it was put together with others since:
    /// what a device keeps by that show's id is still this episode
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub episode: Option<u32>,
    pub added: i64,
    /// the phone-friendly copy's content name, when one was made
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub copy: Option<String>,
    /// sidecar subtitles kept with it: language and stored name
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitles: Vec<(String, String)>,
    /// text tracks inside it that could not be read: language and why
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unread: Vec<(String, String)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<i64>,
    /// what a later version writes here and this one does not know: kept
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

/// A film or a show.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Title {
    pub id: String,
    pub kind: Kind,
    /// what the person or the match settled on
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    /// TMDB's id, when matched; None when the person chose "No match"
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<u64>,
    #[serde(default)]
    pub unmatched: bool,
    pub added: i64,
    /// a film's file that plays, of several
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub main: Option<String>,
    /// a still from its own frames (an art name), for when TMDB has nothing
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub still: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trashed: Option<i64>,
    /// what a later version writes here and this one does not know: kept
    #[serde(flatten)]
    pub other: serde_json::Map<String, serde_json::Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub titles: BTreeMap<String, Title>,
    pub videos: BTreeMap<String, Video>,
}

/// What a row of the screens shows: a title, and for a show the episode it
/// stands for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shown<'a> { pub title: &'a Title, pub video: Option<&'a Video> }

impl Library {
    /// Titles not in Trash.
    pub fn titles(&self) -> impl Iterator<Item = &Title> { self.titles.values().filter(|t| t.trashed.is_none()) }
    /// What was removed, the last first.
    pub fn trashed(&self) -> Vec<&Title> {
        let mut v: Vec<&Title> = self.titles.values().filter(|t| t.trashed.is_some()).collect();
        v.sort_by(|a, b| b.trashed.cmp(&a.trashed).then_with(|| a.name.cmp(&b.name)));
        v
    }
    pub fn films(&self) -> Vec<&Title> { self.sorted(Kind::Film) }
    pub fn shows(&self) -> Vec<&Title> { self.sorted(Kind::Show) }
    fn sorted(&self, k: Kind) -> Vec<&Title> {
        let mut v: Vec<&Title> = self.titles().filter(|t| t.kind == k && self.has_videos(&t.id)).collect();
        v.sort_by(|a, b| name::key(&a.name).cmp(&name::key(&b.name)).then(a.year.cmp(&b.year)).then(a.id.cmp(&b.id)));
        v
    }
    fn has_videos(&self, title: &str) -> bool { self.videos_of(title).next().is_some() }
    /// A title's files not in Trash.
    pub fn videos_of<'a>(&'a self, title: &str) -> impl Iterator<Item = &'a Video> + 'a {
        let title = title.to_string();
        self.videos.values().filter(move |v| v.title == title && v.trashed.is_none())
    }

    /// A show's episodes in order: season, number, then name.
    pub fn episodes(&self, show: &str) -> Vec<&Video> {
        let mut v: Vec<&Video> = self.videos_of(show).collect();
        v.sort_by(|a, b| a.season.unwrap_or(1).cmp(&b.season.unwrap_or(1))
            .then(a.episode.unwrap_or(u32::MAX).cmp(&b.episode.unwrap_or(u32::MAX)))
            .then(a.name.cmp(&b.name)).then(a.id.cmp(&b.id)));
        v
    }
    pub fn seasons(&self, show: &str) -> Vec<u32> {
        let mut s: Vec<u32> = self.videos_of(show).map(|v| v.season.unwrap_or(1)).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    /// The file a film plays: the one chosen, else the first added.
    pub fn film_file(&self, film: &str) -> Option<&Video> {
        let t = self.titles.get(film)?;
        if let Some(m) = t.main.as_deref().and_then(|m| self.videos.get(m)).filter(|v| v.trashed.is_none() && v.title == film) { return Some(m); }
        self.videos_of(film).min_by(|a, b| a.added.cmp(&b.added).then(a.id.cmp(&b.id)))
    }

    /// The episode a show goes on with: the one being watched (newest),
    /// else the one after the last watched, else the first.
    pub fn next_episode<'a>(&'a self, show: &str, places: &BTreeMap<String, Place>) -> Option<&'a Video> {
        let eps = self.episodes(show);
        if let Some(w) = eps.iter().filter(|e| places.get(&e.id).is_some_and(Place::started)).max_by_key(|e| places[&e.id].when) {
            return Some(w);
        }
        let last = eps.iter().rposition(|e| places.get(&e.id).is_some_and(|p| p.done));
        match last { Some(i) => eps.get(i + 1).or(eps.first()).copied(), None => eps.first().copied() }
    }

    /// The episode after this one, for "Up next".
    pub fn after<'a>(&'a self, video: &Video) -> Option<&'a Video> {
        let eps = self.episodes(&video.title);
        eps.iter().position(|e| e.id == video.id).and_then(|i| eps.get(i + 1)).copied()
    }

    /// What the person was watching, newest first: each title once, a show
    /// standing for its newest started episode.
    pub fn continuing<'a>(&'a self, records: &Records) -> Vec<Shown<'a>> {
        let mut out: Vec<(i64, Shown<'a>)> = Vec::new();
        for t in self.titles() {
            let Some(r) = records.get(&t.id) else { continue };
            let best = self.videos_of(&t.id).filter_map(|v| r.places.get(&v.id).filter(|p| p.started()).map(|p| (p.when, v)))
                .max_by(|a, b| a.0.cmp(&b.0).then(b.1.id.cmp(&a.1.id)));
            if let Some((when, v)) = best { out.push((when, Shown { title: t, video: Some(v) })); }
        }
        out.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.title.id.cmp(&b.1.title.id)));
        out.into_iter().map(|(_, s)| s).collect()
    }

    /// The newest additions: each title once, by its newest file.
    pub fn recent(&self, most: usize) -> Vec<&Title> {
        let mut v: Vec<(i64, &Title)> = self.titles().filter_map(|t| self.videos_of(&t.id).map(|x| x.added).max().map(|a| (a, t))).collect();
        v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
        v.into_iter().take(most).map(|(_, t)| t).collect()
    }

    /// The title an incoming file joins: the same kind and name (and year,
    /// when both have one), else none.
    pub fn find_title(&self, kind: Kind, parsed: &Parsed) -> Option<&Title> {
        let k = name::key(&parsed.title);
        self.titles().filter(|t| t.kind == kind && name::key(&t.name) == k)
            .find(|t| kind == Kind::Show || t.year.is_none() || parsed.year.is_none() || t.year == parsed.year)
    }

    /// The episodes that each came in as a show of its own, this one's first, as
    /// their names say no show: none where this is a show with a name.
    pub fn apart(&self, show: &str) -> Vec<&Video> {
        let mut out: Vec<&Video> = Vec::new();
        for t in self.titles().filter(|t| t.kind == Kind::Show) {
            let eps = self.episodes(&t.id);
            if !eps.is_empty() && eps.iter().all(|v| name::is_mark(&v.parsed.title)) { out.extend(eps); }
        }
        if !out.iter().any(|v| v.title == show) { return vec![]; }
        out.sort_by(|a, b| (a.title != show).cmp(&(b.title != show)).then(a.season.cmp(&b.season)).then(a.episode.cmp(&b.episode)).then(a.added.cmp(&b.added)).then(a.id.cmp(&b.id)));
        out
    }

    /// Trash: a title and its files, or one file.
    pub fn trash_title(&mut self, id: &str, now: i64) -> Result<(), String> {
        self.titles.get_mut(id).ok_or("no such title")?.trashed = Some(now);
        for v in self.videos.values_mut().filter(|v| v.title == id && v.trashed.is_none()) { v.trashed = Some(now); }
        Ok(())
    }
    pub fn restore_title(&mut self, id: &str) -> Result<(), String> {
        let t = self.titles.get_mut(id).ok_or("no such title")?;
        let when = t.trashed.take();
        for v in self.videos.values_mut().filter(|v| v.title == id && v.trashed == when) { v.trashed = None; }
        Ok(())
    }
    /// Files whose time in Trash is up, by its days. One another device added
    /// to a title in Trash, which carries no mark of its own, goes with the
    /// title: its days begin when it was added, if that was later.
    pub fn expired(&self, now: i64, days: u32) -> Vec<&Video> {
        let limit = i64::from(days) * 86_400;
        let since = |v: &Video| v.trashed.or_else(|| Some(self.titles.get(&v.title)?.trashed?.max(v.added)));
        self.videos.values().filter(|v| since(v).is_some_and(|t| now.saturating_sub(t) >= limit)).collect()
    }
    /// Whether any entry still refers to this stored original (or copy).
    pub fn refers(&self, content: &str) -> bool {
        self.videos.values().any(|v| v.content == content || v.copy.as_deref() == Some(content))
    }
}

/// A file about to be imported: its name and the folders it came in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Incoming { pub folders: Vec<String>, pub name: String }

/// What the Import screen shows: titles, each with its files in order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Planned {
    pub kind: Kind,
    pub name: String,
    pub year: Option<u32>,
    /// indexes into the incoming files, in episode order for a show
    pub files: Vec<usize>,
    pub parsed: Vec<Parsed>,
}

/// Is this a video file the Import screen takes?
pub fn is_video(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "mp4" | "m4v" | "mov" | "mkv" | "webm" | "avi" | "ts" | "m2ts" | "mpg" | "mpeg" | "wmv" | "flv" | "ogv")
}

/// Is this a sidecar subtitle file?
pub fn is_subtitle(name: &str) -> bool {
    let ext = name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default();
    matches!(ext.as_str(), "srt" | "vtt" | "ass" | "ssa")
}

/// A sidecar's language and the video it belongs to: "Film.en.srt" is
/// English for "Film.*"; "Film.srt" has no language.
pub fn sidecar(name: &str) -> Option<(String, String)> {
    if !is_subtitle(name) { return None; }
    let base = name.rsplit_once('.')?.0;
    let mut parts: Vec<&str> = base.split('.').collect();
    // flags after the language ("Film.en.forced.srt"), then the language
    // ("hi" is the hearing-impaired flag only after a language, "Film.en.hi.srt"; "Film.hi.srt" is Hindi)
    let is_language = |w: &str| language_named(&w.to_ascii_lowercase()).is_some() || ((2..=3).contains(&w.len()) && w.bytes().all(|c| c.is_ascii_alphabetic()));
    while parts.len() > 1 {
        let flag = match parts[parts.len() - 1].to_ascii_lowercase().as_str() {
            "hi" => parts.len() > 2 && is_language(parts[parts.len() - 2]),
            "forced" | "sdh" | "cc" | "default" | "full" | "signs" => true,
            _ => false,
        };
        if !flag { break; }
        parts.pop();
    }
    let mut lang = String::new();
    if parts.len() > 1 {
        let last = parts[parts.len() - 1].to_ascii_lowercase();
        if let Some(code) = language_named(&last) {
            lang = code.to_string();
            parts.pop();
        } else if (2..=3).contains(&last.len()) && last.bytes().all(|c| c.is_ascii_alphabetic()) {
            lang = last;
            parts.pop();
        }
    }
    Some((parts.join("."), lang))
}

// a language as a file's name spells it out: its three-letter code
fn language_named(word: &str) -> Option<&'static str> {
    Some(match word {
        "english" => "eng", "french" | "francais" | "français" => "fre", "german" | "deutsch" => "ger", "spanish" | "espanol" | "español" => "spa",
        "italian" | "italiano" => "ita", "portuguese" | "portugues" => "por", "dutch" | "nederlands" => "dut", "swedish" => "swe",
        "norwegian" => "nor", "danish" => "dan", "finnish" => "fin", "polish" => "pol", "russian" => "rus", "chinese" => "chi",
        "japanese" => "jpn", "korean" => "kor", "arabic" => "ara", "hindi" => "hin", "turkish" => "tur", "greek" => "gre", "hebrew" => "heb",
        _ => return None,
    })
}

/// Files grouped into titles: films alone (or with a second file of the
/// same name and year), episodes under their show. `forced`: the screen's
/// "Add a show" (every file is an episode of the show its folder names).
pub fn plan(files: &[Incoming], forced_show: bool) -> Vec<Planned> {
    let mut by: BTreeMap<(Kind, String, Option<u32>), Planned> = BTreeMap::new();
    for (i, f) in files.iter().enumerate() {
        if !is_video(&f.name) { continue; }
        let dirs: Vec<&str> = f.folders.iter().map(String::as_str).collect();
        let mut p = name::parse_in(&dirs, &f.name);
        if forced_show && !p.is_episode() {
            if let Some(show) = name::show_folder(&dirs) { p.title = show.title; }
            p.season.get_or_insert(1);
        }
        let kind = if p.is_episode() { Kind::Show } else { Kind::Film };
        let year = if kind == Kind::Film { p.year } else { None };
        let e = by.entry((kind, name::key(&p.title), year)).or_insert_with(|| Planned { kind, name: p.title.clone(), year: p.year, files: vec![], parsed: vec![] });
        e.files.push(i);
        e.parsed.push(p);
    }
    let mut out: Vec<Planned> = by.into_values().collect();
    for t in &mut out {
        let mut both: Vec<(usize, Parsed)> = t.files.iter().copied().zip(t.parsed.iter().cloned()).collect();
        both.sort_by(|a, b| (a.1.season, a.1.episode.unwrap_or(u32::MAX), &files[a.0].name).cmp(&(b.1.season, b.1.episode.unwrap_or(u32::MAX), &files[b.0].name)));
        t.files = both.iter().map(|b| b.0).collect();
        t.parsed = both.into_iter().map(|b| b.1).collect();
    }
    out
}

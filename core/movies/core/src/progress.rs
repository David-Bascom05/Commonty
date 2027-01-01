//! Where each person stopped (movies.md, Progress, ratings and Continue
//! watching): always the person's own, kept in their own storage under a
//! name only `personal` makes, whichever library the title is in.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Seconds in before a video counts as started: under it, Play starts over.
pub const STARTED: u32 = 30;
/// Watched: past this share of its length (per mille)…
pub const DONE_PERMILLE: u64 = 950;
/// …or with less than this left, in seconds (credits).
pub const DONE_LEFT: u32 = 120;
/// How often a playing video's place is saved to storage, in seconds; the
/// device keeps it at once, and pause and close save it too.
pub const SAVE_EVERY: i64 = 120;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// seconds in
    pub at: u32,
    /// its length in seconds, when known
    pub of: Option<u32>,
    /// when, in seconds since 1970
    pub when: i64,
    /// the device's own name, for "on the app on Linux"
    #[serde(default)]
    pub device: String,
    pub done: bool,
}

impl Place {
    pub fn new(at: u32, of: Option<u32>, when: i64, device: &str) -> Place {
        let done = of.is_some_and(|of| of > 0 && (u64::from(at) * 1000 > u64::from(of) * DONE_PERMILLE || of.saturating_sub(at) < DONE_LEFT));
        Place { at, of, when, device: device.to_string(), done }
    }
    /// Part-way through: Continue watching shows it, Play resumes it.
    pub fn started(&self) -> bool { !self.done && self.at > STARTED }
    /// Where Play starts: where it stopped, unless watched to the end or
    /// barely begun, or the person asked to start over.
    pub fn resume_from(&self, resume: bool) -> u32 { if resume && self.started() { self.at } else { 0 } }
    pub fn left(&self) -> Option<u32> { self.of.map(|of| of.saturating_sub(self.at)) }
}

/// The later of two places of the same video (another device's sync): the
/// later `when`, and on a tie the further on, so every device settles on
/// the same one whatever order they come in.
pub fn later<'a>(a: &'a Place, b: &'a Place) -> &'a Place {
    match a.when.cmp(&b.when) {
        std::cmp::Ordering::Greater => a,
        std::cmp::Ordering::Less => b,
        std::cmp::Ordering::Equal => if (b.at, b.done, &b.device) > (a.at, a.done, &a.device) { b } else { a },
    }
}

/// One person's record of one title: each of its videos' places, their
/// rating, and whether it is on their list.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Record {
    #[serde(default)]
    pub places: BTreeMap<String, Place>,
    /// one to five stars, theirs alone
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<u8>,
    #[serde(default)]
    pub listed: bool,
    /// when the rating or the list last changed
    #[serde(default)]
    pub marked: i64,
    /// when the one that did not change last did: none, as in a record an
    /// older version wrote, says that both are of `marked`
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rated_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub listed_at: Option<i64>,
}

impl Record {
    pub fn set_place(&mut self, video: &str, p: Place) {
        let keep = match self.places.get(video) { Some(old) => later(old, &p).clone(), None => p };
        self.places.insert(video.to_string(), keep);
    }
    pub fn rate(&mut self, stars: Option<u8>, when: i64) -> Result<(), String> {
        if stars.is_some_and(|s| !(1..=5).contains(&s)) { return Err("a rating is one to five stars".into()); }
        self.rating = stars;
        let (rated, listed) = self.when();
        self.at(rated.max(when), listed);
        Ok(())
    }
    pub fn list(&mut self, on: bool, when: i64) {
        self.listed = on;
        let (rated, listed) = self.when();
        self.at(rated, listed.max(when));
    }
    // when the rating changed, and when the list did
    fn when(&self) -> (i64, i64) { (self.rated_at.unwrap_or(self.marked), self.listed_at.unwrap_or(self.marked)) }
    fn at(&mut self, rated: i64, listed: i64) {
        self.marked = rated.max(listed);
        (self.rated_at, self.listed_at) = (Some(rated).filter(|t| *t < self.marked), Some(listed).filter(|t| *t < self.marked));
    }
    /// Two devices' records of the same title, put together: each video's
    /// later place, the later rating, and the list as it was put later.
    pub fn merge(&self, other: &Record) -> Record {
        let mut out = self.clone();
        for (v, p) in &other.places { out.set_place(v, p.clone()); }
        let (mine, theirs) = (self.when(), other.when());
        if theirs.0 > mine.0 { out.rating = other.rating; }
        if theirs.1 > mine.1 { out.listed = other.listed; }
        out.at(mine.0.max(theirs.0), mine.1.max(theirs.1));
        out
    }
    /// Its newest place.
    pub fn newest(&self) -> Option<(&str, &Place)> {
        self.places.iter().max_by_key(|(v, p)| (p.when, v.as_str())).map(|(v, p)| (v.as_str(), p))
    }
}

/// The name of a person's record of one title of one library, in the
/// person's OWN storage. Only this makes one, and the store writes it only
/// to personal storage (`Personal`): a shared library never holds anyone's
/// progress (proofs/model/Movies/Progress.lean).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Personal(String);

impl Personal {
    pub fn as_str(&self) -> &str { &self.0 }
    /// The prefix of every record of one library.
    pub fn prefix(space: &str) -> Option<String> { ok_id(space).then(|| format!("movies/p/{space}/")) }
}

/// `space`: the library's space id ("me" for the person's own); `title`: the
/// title's id. Both are ids, never names.
pub fn personal(space: &str, title: &str) -> Option<Personal> {
    (ok_id(space) && ok_id(title)).then(|| Personal(format!("movies/p/{space}/{title}")))
}

pub fn ok_id(s: &str) -> bool { !s.is_empty() && s.len() <= 64 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_') }

/// Every title's record a person has in one library, as kept on a device.
pub type Records = BTreeMap<String, Record>;

/// Titles on the person's list, newest mark first.
pub fn listed(r: &Records) -> Vec<&str> {
    let mut v: Vec<(&str, i64)> = r.iter().filter(|(_, x)| x.listed).map(|(t, x)| (t.as_str(), x.marked)).collect();
    v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
    v.into_iter().map(|(t, _)| t).collect()
}

/// The videos watched to the end, of every title.
pub fn watched(r: &Records) -> BTreeSet<&str> {
    r.values().flat_map(|x| x.places.iter().filter(|(_, p)| p.done).map(|(v, _)| v.as_str())).collect()
}

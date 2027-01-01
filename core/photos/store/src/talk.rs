//! What an album's members say in it (docs/design/photos-shared-albums.md, Likes and
//! comments): who likes a photo or the album, and the comments on them.
//!
//! In the album's space, beside its entries (album.rs):
//!   talk/<account>      all one member says in it (Said, JSON)
//!   talk-off/<account>  the comments of others this member took out (Off, JSON)
//!
//! A file counts only as the account in its name signed it, and one under
//! talk-off/ only if that account might manage the album when it signed.
//! Whoever may write in the album can also put back an older file of somebody
//! else's, put their own in its place or take it away. So what a device has
//! read once is joined with what it reads next and never goes backwards, and
//! the writer's own devices put their file back (`send`).
//!
//! The form stays behind this file: the app hands in what the person did
//! (`Act`) and shows what counts (`Talk`), and knows no file of it, so that
//! Records (docs/design/records.md) can hold it instead.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::collections::{BTreeMap, BTreeSet};

type Key = [u8; 32];

/// A comment's longest text, in characters
pub const MOST_TEXT: usize = 2_000;
// comments one member has in one album, those taken back with them
const MOST_NOTES: usize = 5_000;
// likes of one member, and comments one manager took out
const MOST_MARKS: usize = 50_000;
/// A file longer than this is not read
pub const MOST_BYTES: u64 = 8 << 20;

const SAID: &str = "talk/";
const OFF: &str = "talk-off/";

fn yes(v: &bool) -> bool { *v }
fn truly() -> bool { true }

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Like {
    pub at: i64,
    // taken back: kept, so that a device that has not heard does not bring it back
    #[serde(default = "truly", skip_serializing_if = "yes")]
    pub on: bool,
    // what a newer app keeps here
    #[serde(flatten)]
    more: Map<String, Value>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Note {
    // the photo's id, or "" for the album
    #[serde(default)]
    pub on: String,
    #[serde(default)]
    pub text: String,
    // in milliseconds, as every time here
    pub at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edited: Option<i64>,
    // taken back: its words are gone, and it does not come back
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub gone: bool,
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// All one member says in an album
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Said {
    #[serde(default)]
    pub likes: BTreeMap<String, Like>,
    #[serde(default)]
    pub notes: BTreeMap<String, Note>,
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// The comments a member took out of the album: `<account>/<id>`, and when
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Off {
    #[serde(default)]
    pub off: BTreeMap<String, i64>,
    #[serde(flatten)]
    more: Map<String, Value>,
}

/// One thing the person did, kept on the device until the album has it
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "lowercase")]
pub enum Act {
    Like { on: String, yes: bool, at: i64 },
    Say { id: String, on: String, text: String, at: i64 },
    Change { id: String, text: String, at: i64 },
    Back { id: String },
    Out { by: String, id: String, at: i64 },
}

// The later of two, and of two as late the same one on every device
fn later<T: Serialize>(a: &T, at: i64, b: &T, bt: i64) -> bool {
    let text = |v: &T| serde_json::to_string(v).unwrap_or_default();
    bt > at || (bt == at && text(b) > text(a))
}

fn join_more(a: &mut Map<String, Value>, b: &Map<String, Value>) {
    for (k, v) in b { if !a.contains_key(k) { a.insert(k.clone(), v.clone()); } }
}

impl Said {
    /// With all that `other`, another copy of the same member's file, has:
    /// the later of each, and what was taken back stays so
    pub fn join(&mut self, other: &Said) {
        for (on, b) in &other.likes {
            match self.likes.get(on) {
                Some(a) if !later(a, a.at, b, b.at) => {}
                _ => { self.likes.insert(on.clone(), b.clone()); }
            }
        }
        for (id, b) in &other.notes {
            match self.notes.get(id) {
                Some(a) if a.gone && !b.gone => {}
                Some(a) if a.gone == b.gone && !later(a, a.edited.unwrap_or(a.at), b, b.edited.unwrap_or(b.at)) => {}
                _ => { self.notes.insert(id.clone(), b.clone()); }
            }
        }
        join_more(&mut self.more, &other.more);
    }

    fn does(&mut self, act: &Act) {
        match act {
            Act::Like { on, yes, at } => {
                let like = Like { at: *at, on: *yes, more: self.likes.get(on).map(|l| l.more.clone()).unwrap_or_default() };
                if self.likes.get(on).is_none_or(|l| later(l, l.at, &like, *at)) { self.likes.insert(on.clone(), like); }
            }
            // sent a second time, as when the answer to the first was lost: the
            // one that is there stays, changed or taken back since
            Act::Say { id, on, text, at } => {
                self.notes.entry(id.clone()).or_insert_with(|| Note { on: on.clone(), text: text.clone(), at: *at, ..Default::default() });
            }
            Act::Change { id, text, at } => if let Some(n) = self.notes.get_mut(id).filter(|n| !n.gone && *at >= n.edited.unwrap_or(n.at)) {
                n.text = text.clone();
                n.edited = Some(*at);
            },
            Act::Back { id } => if let Some(n) = self.notes.get_mut(id) {
                *n = Note { on: n.on.clone(), at: n.at, gone: true, ..Default::default() };
            },
            Act::Out { .. } => {}
        }
    }
}

impl Off {
    pub fn join(&mut self, other: &Off) {
        for (k, at) in &other.off { self.off.entry(k.clone()).or_insert(*at); }
        join_more(&mut self.more, &other.more);
    }
    fn does(&mut self, act: &Act) {
        if let Act::Out { by, id, at } = act { self.off.entry(format!("{by}/{id}")).or_insert(*at); }
    }
}

/// The album's space, as the app opens it
pub trait Place {
    /// Every file, with its size
    fn files(&self) -> Vec<(String, u64)>;
    /// Another content, another version
    fn version(&self, name: &str) -> Option<String>;
    /// Who signed it, checked against the access record, and the record's
    /// length then
    fn signed(&self, name: &str) -> Option<(Key, u64)>;
    fn get(&self, name: &str) -> Result<Vec<u8>, String>;
    fn put(&mut self, name: &str, bytes: &[u8]) -> Result<(), String>;
}

/// What a device keeps of it, by member: the version last read, and all it
/// ever read of that member, joined
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    #[serde(default)]
    pub said: BTreeMap<String, (String, Said)>,
    #[serde(default)]
    pub off: BTreeMap<String, (String, Off)>,
    // the members whose file in the album lacks some of it, is not there or is
    // somebody else's
    #[serde(default)]
    short: BTreeSet<String>,
}

impl Kept {
    /// Whether `me`'s own file in the album lacks something this device has of
    /// it: `send` puts it back
    pub fn lacks(&self, me: &Key) -> bool { self.short.contains(&hex::encode(me)) }
}

fn account_of(name: &str, folder: &str) -> Option<String> {
    let a = name.strip_prefix(folder)?;
    (a.len() == 64 && a.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))).then(|| a.to_string())
}

fn parse<T: for<'a> Deserialize<'a>>(name: &str, bytes: &[u8]) -> Result<T, String> {
    serde_json::from_slice(bytes).map_err(|e| format!("{name} does not read: {e}"))
}

/// Takes what changed in the album since this device last looked; whether
/// anything here changed. `managed`: whether an account might manage the album
/// when its access record had that length.
pub fn read(place: &dyn Place, kept: &mut Kept, managed: &mut dyn FnMut(&Key, u64) -> bool) -> bool {
    let (mut changed, mut whole) = (false, BTreeSet::new());
    for (name, size) in place.files() {
        if size > MOST_BYTES { continue; }
        let Some(version) = place.version(&name) else { continue };
        if let Some(who) = account_of(&name, SAID) {
            if place.signed(&name).is_none_or(|(by, _)| hex::encode(by) != who) { continue; }
            // (one that lacked something is looked at again)
            if kept.said.get(&who).is_some_and(|(v, _)| *v == version) && !kept.short.contains(&who) {
                whole.insert(who);
                continue;
            }
            // one that does not come, or not read, leaves what was read before
            match place.get(&name).and_then(|b| parse::<Said>(&name, &b)) {
                Ok(said) => {
                    let k = kept.said.entry(who.clone()).or_default();
                    let had = k.clone();
                    k.1.join(&said);
                    k.0 = version;
                    changed |= *k != had;
                    if k.1 == said { whole.insert(who); }
                }
                // (not known to lack anything)
                Err(e) => { eprintln!("photos: {e}"); whole.insert(who); }
            }
        } else if let Some(who) = account_of(&name, OFF) {
            if kept.off.get(&who).is_some_and(|(v, _)| *v == version) { continue; }
            let Some((by, at)) = place.signed(&name) else { continue };
            if hex::encode(by) != who || !managed(&by, at) { continue; }
            match place.get(&name).and_then(|b| parse::<Off>(&name, &b)) {
                Ok(off) => { let k = kept.off.entry(who).or_default(); k.1.join(&off); k.0 = version; changed = true; }
                Err(e) => eprintln!("photos: {e}"),
            }
        }
    }
    let short: BTreeSet<String> = kept.said.keys().filter(|k| !whole.contains(*k)).cloned().collect();
    changed |= short != kept.short;
    kept.short = short;
    changed
}

/// Writes `me`'s own files anew with what waits here, `acts`, in them. With
/// nothing waiting it puts back what somebody else took away or wrote over.
/// Whether anything was written, for the caller to commit. An own file that
/// does not come or does not read is an error, and nothing is written over it.
pub fn send(place: &mut dyn Place, kept: &Kept, me: &Key, acts: &[Act]) -> Result<bool, String> {
    let who = hex::encode(me);
    let there = |place: &dyn Place, folder: &str| -> Result<Option<Vec<u8>>, String> {
        let name = format!("{folder}{who}");
        if place.version(&name).is_none() || place.signed(&name).is_none_or(|(by, _)| by != *me) { return Ok(None); }
        place.get(&name).map(Some)
    };
    let mut wrote = false;
    let had = there(place, SAID)?.map(|b| parse::<Said>(SAID, &b)).transpose()?;
    let mut now = had.clone().unwrap_or_default();
    if let Some((_, k)) = kept.said.get(&who) { now.join(k); }
    for a in acts { now.does(a); }
    if now.notes.len() > MOST_NOTES || now.likes.len() > MOST_MARKS { return Err("there is no room for more of your comments in this album".into()); }
    if now != had.unwrap_or_default() {
        place.put(&format!("{SAID}{who}"), &serde_json::to_vec(&now).map_err(|e| e.to_string())?)?;
        wrote = true;
    }
    let had = there(place, OFF)?.map(|b| parse::<Off>(OFF, &b)).transpose()?;
    let mut now = had.clone().unwrap_or_default();
    // (written again only for a comment taken out: what somebody did who no
    // longer manages the album is not signed anew, which would end it)
    for a in acts { now.does(a); }
    if now != had.unwrap_or_default() {
        if let Some((_, k)) = kept.off.get(&who) { now.join(k); }
        if now.off.len() > MOST_MARKS { return Err("too many comments were taken out of this album".into()); }
        place.put(&format!("{OFF}{who}"), &serde_json::to_vec(&now).map_err(|e| e.to_string())?)?;
        wrote = true;
    }
    Ok(wrote)
}

/// A comment as it is shown
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub by: String,
    pub id: String,
    pub on: String,
    pub text: String,
    pub at: i64,
    pub edited: bool,
    /// when it was last changed
    pub last: i64,
}

/// What counts of all that is kept: the comments oldest first, and who likes
/// what
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Talk {
    pub lines: Vec<Line>,
    /// by what is liked ("" is the album): each account, and when
    pub likes: BTreeMap<String, BTreeMap<String, i64>>,
}

/// What a comment may be on: a photo by its id, or the album
pub fn target(on: &str) -> bool { on.is_empty() || (on.len() == 64 && on.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))) }
/// A comment's id, as `Act::Say` names it
pub fn named(id: &str) -> bool { id.len() == 32 && id.bytes().all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c)) }

/// A comment's words as they are kept and shown: no more than `MOST_TEXT`, and
/// nothing in them that is no writing
pub fn words(text: &str) -> String {
    let drawn = |c: &char| *c == '\n' || !(c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'));
    text.trim().chars().filter(drawn).take(MOST_TEXT).collect::<String>().trim().to_string()
}

/// `kept` with `me`'s waiting `acts` in it. A comment from after `now`, by a
/// clock that is ahead, is shown as from now.
pub fn talk(kept: &Kept, me: &Key, acts: &[Act], now: i64) -> Talk {
    let who = hex::encode(me);
    let mut mine = kept.said.get(&who).map(|k| k.1.clone()).unwrap_or_default();
    let mut out = kept.off.get(&who).map(|k| k.1.clone()).unwrap_or_default();
    for a in acts { mine.does(a); out.does(a); }
    let off: BTreeSet<&str> = kept.off.values().flat_map(|(_, o)| o.off.keys()).chain(out.off.keys()).map(String::as_str).collect();
    let mut all = Talk::default();
    let others = kept.said.iter().filter(|(k, _)| **k != who).map(|(k, v)| (k, &v.1));
    for (by, said) in others.chain([(&who, &mine)]) {
        for (on, l) in said.likes.iter().filter(|(on, l)| l.on && target(on)).take(MOST_MARKS) {
            all.likes.entry(on.clone()).or_default().insert(by.clone(), l.at.min(now));
        }
        for (id, n) in said.notes.iter().filter(|(id, n)| !n.gone && named(id) && target(&n.on)).take(MOST_NOTES) {
            let text = words(&n.text);
            if text.is_empty() || off.contains(format!("{by}/{id}").as_str()) { continue; }
            all.lines.push(Line { by: by.clone(), id: id.clone(), on: n.on.clone(), text, at: n.at.min(now), edited: n.edited.is_some(), last: n.edited.unwrap_or(n.at).min(now) });
        }
    }
    all.lines.sort_by(|a, b| a.at.cmp(&b.at).then_with(|| a.id.cmp(&b.id)).then_with(|| a.by.cmp(&b.by)));
    all
}

#[cfg(test)]
#[path = "talk_tests.rs"]
mod tests;

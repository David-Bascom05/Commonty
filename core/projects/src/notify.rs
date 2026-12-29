//! Notifications (docs/design/projects.md, Notifications): made on the
//! recipient's device from the changes it merges, never from the person's
//! own. Subscriptions, the inbox's read, snoozed and archived states and the
//! person's settings are in `Personal`, their own file (a sealed file in
//! their personal storage once the store is on Pages' engine; kept in
//! memory with a serialisable format until then), never in a team's
//! records, so teammates do not learn who watches what (P12). Settings are
//! applied by the recipient's device to what it makes and to the preview
//! notes writers' devices seal for it (P20)
use crate::model::{Kind, Limit, Rung, StatusKind, View};
use crate::rules::made_id;
use crate::store::{Change, Entity, Key, Team};
use crate::words;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// What a notification is about: each person chooses per kind
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoteKind {
    /// assigned to them, or taken off
    Assigned,
    Mentioned,
    /// a comment on an issue they subscribe to
    Comments,
    /// a status change on an issue they subscribe to
    Status,
    /// a new sub-issue under an issue they subscribe to
    SubIssues,
    /// their issue's dates moved by scheduling (the extras' pull request
    /// makes these)
    Dates,
    /// an issue blocking theirs was closed
    Blocker,
    /// an update on a project they lead or subscribe to
    Updates,
    /// a guest's issue in triage, for those who triage
    Triage,
    /// their due dates, as local alarms
    Due,
}

pub const KINDS: [NoteKind; 10] = [
    NoteKind::Assigned, NoteKind::Mentioned, NoteKind::Comments, NoteKind::Status, NoteKind::SubIssues,
    NoteKind::Dates, NoteKind::Blocker, NoteKind::Updates, NoteKind::Triage, NoteKind::Due,
];

impl NoteKind {
    /// Said of an issue's course: several within a while are told as one
    pub fn joins(self) -> bool {
        matches!(self, NoteKind::Comments | NoteKind::Status)
    }

    /// Its name as it is stored
    pub fn word(self) -> &'static str {
        match self {
            NoteKind::Assigned => "assigned",
            NoteKind::Mentioned => "mentioned",
            NoteKind::Comments => "comments",
            NoteKind::Status => "status",
            NoteKind::SubIssues => "subIssues",
            NoteKind::Dates => "dates",
            NoteKind::Blocker => "blocker",
            NoteKind::Updates => "updates",
            NoteKind::Triage => "triage",
            NoteKind::Due => "due",
        }
    }
}

/// One thing for the person to be told outside the app
#[derive(Debug, Clone, PartialEq)]
pub struct Say {
    pub kind: NoteKind,
    /// what it is about: a later one of the same takes the first one's place
    pub about: String,
    pub title: String,
    pub text: String,
    /// where it opens, as the pages name places
    pub place: serde_json::Value,
}

/// Where a kind reaches the person
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reach {
    Off,
    Inbox,
    /// the inbox and a pop-up
    Popup,
}

/// A team, a project or one issue, to mute or to turn a kind off in
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(tag = "on", content = "id", rename_all = "lowercase")]
pub enum Scope {
    Team(String),
    Project(String),
    Issue(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Note {
    /// made from what it is about, so two devices of one person make one
    pub id: String,
    pub kind: NoteKind,
    /// "assigned", "unassigned", "mentioned", "comment", "status", "subIssue",
    /// "blocker", "update", "triage", "reminder", "passed"
    pub what: String,
    pub team: String,
    pub project: Option<String>,
    pub issue: Option<String>,
    /// who did it
    pub by: String,
    pub at: i64,
    /// a status id, a comment's first words, an update's health
    pub detail: String,
    pub popup: bool,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteState {
    pub read: bool,
    pub snoozed: Option<i64>,
    pub archived: bool,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sub {
    pub on: bool,
    /// chosen by the person, not from creating, being assigned, commenting
    /// or being mentioned
    pub manual: bool,
    pub at: i64,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    pub reach: BTreeMap<NoteKind, Reach>,
    pub muted: BTreeSet<Scope>,
    /// a kind turned off within a team, a project or an issue
    pub off: BTreeSet<(Scope, NoteKind)>,
    pub at: i64,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

impl Settings {
    /// Changed now, by the person
    pub(crate) fn changed(&mut self, now: i64) {
        self.at = after(self.at, now);
    }

    pub fn reach_of(&self, k: NoteKind) -> Reach {
        self.reach.get(&k).copied().unwrap_or(match k {
            // the last two only of issues that are theirs (`theirs`, below)
            NoteKind::Assigned | NoteKind::Mentioned | NoteKind::Due | NoteKind::Comments | NoteKind::Status => Reach::Popup,
            _ => Reach::Inbox,
        })
    }

    /// How a note about this reaches the person, muting and kinds within
    /// scopes applied
    pub fn decide(&self, k: NoteKind, team: &str, project: Option<&str>, issue: Option<&str>) -> Reach {
        let mut scopes = vec![Scope::Team(team.to_string())];
        if let Some(p) = project {
            scopes.push(Scope::Project(p.to_string()));
        }
        if let Some(i) = issue {
            scopes.push(Scope::Issue(i.to_string()));
        }
        if scopes.iter().any(|s| self.muted.contains(s) || self.off.contains(&(s.clone(), k))) {
            return Reach::Off;
        }
        self.reach_of(k)
    }
}

/// How a list was last shown at a place that is no saved view: kept among the
/// person's own views, under this and the place, as a view with no team. An
/// app that does not know of it keeps it and shows it nowhere
const SHAPE: &str = "shape:";
/// In a place's shape, which of its groups are folded, by what it is grouped
/// by. An app that does not know of it keeps it when it saves the shape
pub const FOLDED: &str = "folded";
/// The most places whose shape is kept: past it the oldest go
pub const MAX_SHAPES: usize = 500;

/// What a person has begun to write and not sent, by what it is for: when it
/// was kept, and the words (none: sent or thrown away since). Kept under a
/// name of its own among what an app may not know, as `[at, words]`: one that
/// does not know of it keeps it, and takes the later of two
pub const DRAFTS: &str = "drafts";
/// When the person asked to be told of an issue again: the issue -> `[when it
/// was chosen, the time]`, none once it is taken back. Kept as drafts are
pub const REMINDERS: &str = "reminders";
pub const MAX_REMINDERS: usize = 200;
/// How long after its time one is still told: longer, and its note may be gone
/// from a full inbox, and would come again
const REMIND_FOR: i64 = 30 * 86_400;

/// The most of them, words or not, and the most bytes: past either the oldest go
pub const MAX_DRAFTS: usize = 200;
pub const MAX_DRAFT_BYTES: usize = 200_000;

// as it stands in the file
fn draft_size(of: &str, entry: &serde_json::Value) -> usize {
    of.len() + entry.to_string().len() + 4
}

/// Fields this app does not know, of two copies of one thing: what either has
/// stays. Where both have one, maps are taken together key by key, a value
/// that starts with its time (`[at, ..]`) is the later's, and else this one's
fn both(mine: &mut serde_json::Map<String, serde_json::Value>, theirs: &serde_json::Map<String, serde_json::Value>) {
    use serde_json::Value;
    let at = |v: &Value| v.get(0).and_then(Value::as_i64);
    for (k, t) in theirs {
        match (mine.get_mut(k), t) {
            (None, _) => {
                mine.insert(k.clone(), t.clone());
            }
            (Some(Value::Object(m)), Value::Object(t)) => both(m, t),
            (Some(m), t) if at(t) > at(m) && at(m).is_some() => *m = t.clone(),
            _ => {}
        }
    }
}

/// The most notes the inbox keeps
pub const MAX_NOTES: usize = 2000;
/// The largest personal file read back
/// what core saves of one name at most
pub const MAX_FILE: usize = 1 << 20;

/// A person's own Projects file: subscriptions, inbox and settings
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Personal {
    pub v: u32,
    /// issue id -> subscription
    pub subs: BTreeMap<String, Sub>,
    /// project id -> subscription
    pub projects: BTreeMap<String, Sub>,
    /// newest last
    pub inbox: Vec<Note>,
    pub state: BTreeMap<String, NoteState>,
    pub settings: Settings,
    /// each device's timer: when it was started or stopped, and the issue
    /// while it runs
    #[serde(default)]
    pub timers: BTreeMap<String, (i64, Option<String>)>,
    /// views not shared with their team, by id: when it was saved, the team,
    /// and none once it is deleted or shared
    #[serde(default)]
    pub views: BTreeMap<String, (i64, String, Option<View>)>,
    /// what a newer app put here, kept as it is
    #[serde(flatten)]
    pub more: serde_json::Map<String, serde_json::Value>,
}

impl Default for Personal {
    fn default() -> Self {
        Personal { v: 1, subs: BTreeMap::new(), projects: BTreeMap::new(), inbox: vec![], state: BTreeMap::new(), settings: Settings::default(), timers: BTreeMap::new(), views: BTreeMap::new(), more: Default::default() }
    }
}

// when a choice is dated: later than the one it replaces, whatever this
// device's clock says, or one made under a clock ahead stands until that day
fn after(was: i64, now: i64) -> i64 {
    now.max(was.saturating_add(1))
}

fn choose(subs: &mut BTreeMap<String, Sub>, id: &str, on: bool, now: i64) {
    let was = subs.remove(id);
    let at = was.as_ref().map_or(now, |s| after(s.at, now));
    subs.insert(id.to_string(), Sub { on, manual: true, at, more: was.map(|s| s.more).unwrap_or_default() });
}

impl Personal {
    pub fn subscribed(&self, issue: &str) -> bool {
        self.subs.get(issue).is_some_and(|s| s.on)
    }

    /// Subscribed for creating, being assigned, commenting or being
    /// mentioned, unless they chose otherwise before
    pub fn auto_sub(&mut self, issue: &str, at: i64) {
        self.subs.entry(issue.to_string()).or_insert(Sub { on: true, manual: false, at, ..Default::default() });
    }

    pub fn set_sub(&mut self, issue: &str, on: bool, at: i64) {
        choose(&mut self.subs, issue, on, at);
    }

    pub fn set_project_sub(&mut self, project: &str, on: bool, at: i64) {
        choose(&mut self.projects, project, on, at);
    }

    /// How the list at a place is shown from now on; the time it took
    pub fn set_shape(&mut self, place: &str, mut shape: View, now: i64) -> i64 {
        let key = format!("{SHAPE}{place}");
        let was = self.views.remove(&key);
        let at = was.as_ref().map_or(now, |w| now.max(w.0 + 1));
        let mut more = was.and_then(|w| w.2).map(|v| v.more).unwrap_or_default();
        more.append(&mut shape.more);
        more.retain(|k, v| k != FOLDED || v.as_object().is_some_and(|f| !f.is_empty()));
        shape.more = more;
        self.views.insert(key, (at, String::new(), Some(shape)));
        self.few_shapes();
        at
    }

    /// Each place's shape: the place, when it was chosen, and how
    pub fn shapes(&self) -> impl Iterator<Item = (&str, i64, &View)> {
        self.views.range(SHAPE.to_string()..).map_while(|(k, v)| Some((k.strip_prefix(SHAPE)?, v))).filter_map(|(k, v)| Some((k, v.0, v.2.as_ref()?)))
    }

    /// What was begun and not sent: what it is for, when it was kept, and it
    pub fn drafts(&self) -> impl Iterator<Item = (&str, i64, &serde_json::Value)> {
        let all = self.more.get(DRAFTS).and_then(|d| d.as_object());
        all.into_iter().flatten().filter_map(|(k, d)| Some((k.as_str(), d.get(0)?.as_i64()?, d.get(1)?)))
    }

    /// Words begun for `of` kept, or (null) sent or thrown away; the time it took
    pub fn set_draft(&mut self, of: &str, words: serde_json::Value, now: i64) -> Result<i64, String> {
        let at = self.drafts().find(|d| d.0 == of).map_or(now, |d| after(d.1, now));
        let entry = serde_json::json!([at, words]);
        // what the rest of the file leaves it, with some to spare: an app that
        // does not know of drafts makes no room by letting one go
        let rest = Personal { more: self.more.iter().filter(|m| m.0 != DRAFTS).map(|(k, v)| (k.clone(), v.clone())).collect(), ..self.clone() }.to_bytes().len();
        let room = MAX_DRAFT_BYTES.min((MAX_FILE / 8 * 7).saturating_sub(rest));
        if !entry[1].is_null() && entry.to_string().len() + of.len() > room {
            return Err("This is too long to be kept before it is sent".into());
        }
        let all = self.more.entry(DRAFTS).or_insert_with(|| serde_json::json!({}));
        all.as_object_mut().ok_or("a newer app keeps these another way")?.insert(of.to_string(), entry);
        self.few_drafts(room, Some(of));
        Ok(at)
    }

    // the oldest let go until the rest fit in `room`; `but` stays
    fn few_drafts(&mut self, room: usize, but: Option<&str>) {
        let Some(all) = self.more.get_mut(DRAFTS).and_then(|d| d.as_object_mut()) else { return };
        let mut each: Vec<(i64, String, usize)> = all.iter().map(|(k, d)| (d.get(0).and_then(|a| a.as_i64()).unwrap_or(0), k.clone(), draft_size(k, d))).collect();
        each.sort();
        let (mut n, mut bytes) = (each.len(), each.iter().map(|e| e.2).sum::<usize>());
        for (_, k, size) in each {
            if n <= MAX_DRAFTS && bytes <= room {
                break;
            }
            if Some(k.as_str()) != but {
                all.remove(&k);
                (n, bytes) = (n - 1, bytes - size);
            }
        }
    }

    /// Each reminder that stands: the issue and its time
    pub fn reminders(&self) -> impl Iterator<Item = (&str, i64)> {
        let all = self.more.get(REMINDERS).and_then(|d| d.as_object());
        all.into_iter().flatten().filter_map(|(k, d)| Some((k.as_str(), d.get(1)?.as_i64()?)))
    }

    /// To be told of `issue` at `at`, or not any more
    pub fn set_reminder(&mut self, issue: &str, at: Option<i64>, now: i64) {
        let all = self.more.entry(REMINDERS).or_insert_with(|| serde_json::json!({}));
        if !all.is_object() {
            *all = serde_json::json!({});
        }
        if let Some(all) = all.as_object_mut() {
            let chosen = all.get(issue).and_then(|d| d.get(0)?.as_i64()).map_or(now, |was| after(was, now));
            all.insert(issue.into(), serde_json::json!([chosen, at]));
        }
        self.few_reminders();
    }

    // those of the longest ago go, one that is still to come last
    fn few_reminders(&mut self) {
        let Some(all) = self.more.get_mut(REMINDERS).and_then(|d| d.as_object_mut()) else { return };
        let mut each: Vec<(i64, String)> = all.iter().map(|(k, d)| (d.get(1).and_then(|t| t.as_i64()).unwrap_or(0), k.clone())).collect();
        each.sort();
        for (_, k) in each.iter().take(each.len().saturating_sub(MAX_REMINDERS)) {
            all.remove(k);
        }
    }

    /// Those whose time has come and that are not in the inbox yet
    pub(crate) fn due_reminders(&self, now: i64) -> Vec<(String, i64)> {
        let has: HashSet<&str> = self.inbox.iter().map(|n| n.id.as_str()).collect();
        self.reminders().filter(|(i, at)| *at <= now && *at > now - REMIND_FOR && !has.contains(reminder_id(i, *at).as_str())).map(|(i, at)| (i.to_string(), at)).collect()
    }

    fn few_shapes(&mut self) {
        let mut all: Vec<(i64, String)> = self.shapes().map(|(k, at, _)| (at, format!("{SHAPE}{k}"))).collect();
        if all.len() > MAX_SHAPES {
            all.sort();
            for (_, k) in &all[..all.len() - MAX_SHAPES] {
                self.views.remove(k);
            }
        }
    }

    /// A note, when the settings let it through; kept once
    /// `theirs`: about an issue they made, have or wrote on. A comment or a
    /// status on any other they follow stays in the inbox, unless they chose
    /// pop-ups for it themselves
    pub fn push(&mut self, mut n: Note, theirs: bool) -> bool {
        let reach = self.settings.decide(n.kind, &n.team, n.project.as_deref(), n.issue.as_deref());
        if reach == Reach::Off || self.inbox.iter().any(|x| x.id == n.id) {
            return false;
        }
        n.popup = reach == Reach::Popup && (theirs || !n.kind.joins() || self.settings.reach.contains_key(&n.kind));
        self.add(n);
        true
    }

    pub(crate) fn add(&mut self, n: Note) {
        self.inbox.push(n);
        if self.inbox.len() > MAX_NOTES {
            let gone: Vec<String> = self.inbox.drain(..self.inbox.len() - MAX_NOTES).map(|n| n.id).collect();
            for g in gone {
                self.state.remove(&g);
            }
        }
    }

    /// The inbox, newest first: what is not archived and not snoozed past
    /// `now`, or everything archived
    pub fn shown(&self, now: i64, archived: bool) -> Vec<(&Note, NoteState)> {
        let mut out: Vec<(&Note, NoteState)> = self
            .inbox
            .iter()
            .enumerate()
            .map(|(i, n)| (i, n, self.state.get(&n.id).cloned().unwrap_or_default()))
            .filter(|(_, _, s)| if archived { s.archived } else { !s.archived && s.snoozed.is_none_or(|t| t <= now) })
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|(_, n, s)| (n, s))
            .collect();
        // newest first; among one second's, the later made first
        out.sort_by_key(|x| std::cmp::Reverse(x.0.at));
        out
    }

    /// What waits until a time to come back, the first to come back first
    pub fn snoozed(&self, now: i64) -> Vec<(&Note, NoteState)> {
        let state = |n: &Note| self.state.get(&n.id).cloned().unwrap_or_default();
        let mut out: Vec<_> = self.inbox.iter().map(|n| (n, state(n))).filter(|(_, s)| !s.archived && s.snoozed.is_some_and(|t| t > now)).collect();
        out.sort_by_key(|x| x.1.snoozed);
        out
    }

    /// How many of the inbox's rows are unread: an issue is one, whatever is
    /// said of it
    pub fn unread(&self, now: i64) -> usize {
        let unread = self.shown(now, false).into_iter().filter(|(_, s)| !s.read);
        unread.map(|(n, _)| n.issue.as_ref().unwrap_or(&n.id)).collect::<HashSet<_>>().len()
    }

    /// At most `MAX_FILE`: past it the oldest automatic subscriptions are left
    /// out, which `scan` makes again while their reason stands, and then the
    /// oldest drafts
    pub fn to_bytes(&self) -> Vec<u8> {
        let all = serde_json::to_vec(self).unwrap_or_default();
        if all.len() <= MAX_FILE {
            return all;
        }
        let mut less = self.clone();
        let mut auto: Vec<(i64, String)> = less.subs.iter().filter(|(_, s)| !s.manual).map(|(id, s)| (s.at, id.clone())).collect();
        auto.sort();
        let mut over = all.len() - MAX_FILE;
        for (_, id) in auto {
            // each takes at least its id and its two booleans
            over = over.saturating_sub(id.len() + 30);
            less.subs.remove(&id);
            if over == 0 {
                break;
            }
        }
        let left = serde_json::to_vec(&less).unwrap_or_default();
        if left.len() <= MAX_FILE {
            return left;
        }
        let drafts: usize = less.more.get(DRAFTS).and_then(|d| d.as_object()).into_iter().flatten().map(|(k, d)| draft_size(k, d)).sum();
        less.few_drafts(drafts.saturating_sub(left.len() - MAX_FILE), None);
        serde_json::to_vec(&less).unwrap_or_default()
    }

    pub fn from_bytes(b: &[u8]) -> Result<Personal, String> {
        if b.len() > MAX_FILE {
            return Err("the Projects file is too large".into());
        }
        let p: Personal = serde_json::from_slice(b).map_err(|e| format!("not a Projects file: {e}"))?;
        if p.v != 1 {
            return Err(format!("a Projects file of version {}", p.v));
        }
        Ok(p)
    }

    /// Another device's copy of the file taken in: notes kept once, a note
    /// read or archived on either stays so, subscriptions and settings the
    /// later one's
    pub fn merge(&mut self, other: &Personal) {
        for n in &other.inbox {
            if !self.inbox.iter().any(|x| x.id == n.id) {
                self.inbox.push(n.clone());
            }
        }
        self.inbox.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
        for (id, s) in &other.state {
            let e = self.state.entry(id.clone()).or_default();
            e.read |= s.read;
            e.archived |= s.archived;
            e.snoozed = e.snoozed.max(s.snoozed);
            both(&mut e.more, &s.more);
        }
        for (mine, theirs) in [(&mut self.subs, &other.subs), (&mut self.projects, &other.projects)] {
            for (id, s) in theirs {
                if mine.get(id).is_none_or(|m| m.at < s.at) {
                    mine.insert(id.clone(), s.clone());
                }
            }
        }
        if other.settings.at > self.settings.at {
            self.settings = other.settings.clone();
        }
        for (device, t) in &other.timers {
            if self.timers.get(device).is_none_or(|m| m.0 < t.0) {
                self.timers.insert(device.clone(), t.clone());
            }
        }
        for (id, v) in &other.views {
            if self.views.get(id).is_none_or(|m| m.0 < v.0) {
                self.views.insert(id.clone(), v.clone());
            }
        }
        self.few_shapes();
        both(&mut self.more, &other.more);
        self.few_drafts(MAX_DRAFT_BYTES, None);
        self.few_reminders();
    }

    /// A preview note a writer's device sealed, as this person's phone
    /// takes it: shown only if it names them and their settings let it
    /// through (P20)
    pub fn take_preview(&self, me: &str, p: &Preview) -> Option<Reach> {
        if p.who != me {
            return None;
        }
        let kind = if p.what == "assigned" { NoteKind::Assigned } else { NoteKind::Mentioned };
        match self.settings.decide(kind, &p.team, p.project.as_deref(), Some(&p.issue)) {
            Reach::Off => None,
            r => Some(r),
        }
    }
}

/// Where the personal file is kept: a sealed file in personal storage, once
/// the store is on Pages' engine; in memory until then
pub trait PersonalFile: Send {
    /// Ok(None): there is no file yet. A file that could not be read is an
    /// Err, never None: it is not taken as empty and written over
    fn load(&self) -> Result<Option<Vec<u8>>, String>;
    /// Ok only once the bytes are where they are kept (on the disk): nothing
    /// is shown as saved before that
    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String>;
}

#[derive(Default)]
pub struct MemoryFile(pub Option<Vec<u8>>);

impl PersonalFile for MemoryFile {
    fn load(&self) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.clone())
    }
    fn save(&mut self, bytes: Vec<u8>) -> Result<(), String> {
        self.0 = Some(bytes);
        Ok(())
    }
}

// ---- made from what the device merged ----

#[derive(Debug, Clone, Default)]
struct Was {
    assignee: Option<String>,
    status: String,
    closed: bool,
    parent: Option<String>,
    mentions: Vec<String>,
}

/// What this device last saw of a team, to tell what changed since. Kept
/// in memory; the first look notes nothing, but in a team just shared with
/// the person what they were given and where they were mentioned
#[derive(Debug, Clone, Default)]
pub struct Seen {
    /// issues that moved to a team that is here: what is said of one is told
    /// where it is now
    pub(crate) away: HashSet<String>,
    ready: bool,
    pub(crate) given: bool,
    version: u64,
    issues: HashMap<String, Was>,
    comments: HashSet<String>,
    updates: HashSet<String>,
}

fn note_id(kind: &str, team: &str, about: &str, at: &str) -> String {
    made_id("commonty projects note v1", &[kind, team, about, at])
}

/// The note of a reminder, one on all of the person's devices
pub(crate) fn reminder_id(issue: &str, at: i64) -> String {
    note_id("reminder", "", issue, &at.to_string())
}

fn stamp_of(team: &Team, entity: Entity, id: &str, field: &str) -> (String, i64) {
    team.reg(&Key::new(entity, id, field)).map_or((String::new(), 0), |r| (r.author.clone(), r.at))
}

fn stamp_str(team: &Team, id: &str, field: &str) -> String {
    team.reg(&Key::new(Entity::Issue, id, field)).map_or(String::new(), |r| format!("{}.{}", r.stamp.lamport, r.stamp.peer))
}

// a picture in a text is said, and not its address
fn no_pictures(text: &str) -> String {
    let (mut out, mut rest) = (String::new(), text);
    while let Some(at) = rest.find("![") {
        let Some(end) = rest[at..].find("](").and_then(|m| Some(at + m + rest[at + m..].find(')')? + 1)) else { break };
        out.push_str(&rest[..at]);
        out.push_str("Picture");
        rest = &rest[end..];
    }
    out + rest
}

fn excerpt(text: &str) -> String {
    let text = no_pictures(text);
    let mut s: String = text.chars().take(140).collect();
    if text.chars().count() > 140 {
        s.push('…');
    }
    s
}

/// The notes a team's merged changes make for `me` since this device last
/// looked, added to their inbox where their settings let them through;
/// their automatic subscriptions kept up on the way
pub fn scan(team: &Team, me: &str, seen: &mut Seen, p: &mut Personal) -> Vec<Note> {
    if seen.ready && seen.version == team.version {
        return vec![];
    }
    let who = team.access().people().into_iter().find(|x| x.account == me);
    let means_me = |m: &String| m.eq_ignore_ascii_case(me) || who.as_ref().is_some_and(|w| w.is(m));
    let issues = team.issues();
    let (rung, role) = team.rung_of(me, crate::store::NOW);
    let triages = rung >= Rung::Write && !role.forbids(Limit::Triage) && team.access().kind(me) != Kind::Guest;
    let first = !seen.ready;
    let given = first && seen.given;
    let mut made: Vec<Note> = Vec::new();
    let tid = team.id.clone();
    let note = |kind: NoteKind, what: &str, issue: &crate::model::Issue, by: &str, at: i64, about: String, detail: String| Note {
        id: note_id(what, &tid, &issue.id, &about),
        kind,
        what: what.into(),
        team: tid.clone(),
        project: issue.project.clone(),
        issue: Some(issue.id.clone()),
        by: by.into(),
        at,
        detail,
        popup: false,
        more: Default::default(),
    };
    let mut now_seen: HashMap<String, Was> = HashMap::with_capacity(issues.len());
    let mut newly_closed: Vec<String> = Vec::new();
    for i in &issues {
        let closed = team.status_kind(&i.status).is_some_and(|k| k.closed());
        let mentions = words::mentions(&i.description);
        let was = seen.issues.get(&i.id);
        if i.creator == me {
            p.auto_sub(&i.id, i.created);
        }
        if i.assignee.as_deref() == Some(me) {
            p.auto_sub(&i.id, i.updated);
        }
        if mentions.iter().any(means_me) {
            p.auto_sub(&i.id, i.updated);
        }
        // one that moved was told of before, here or where it came from
        let quiet = seen.away.contains(&i.id) || was.is_none() && team.val(Entity::Issue, &i.id, "created").is_some_and(|v| v.get("from").is_some());
        if !quiet && (!first || given && !closed) {
            let (a_by, a_at) = stamp_of(team, Entity::Issue, &i.id, "assignee");
            let before = was.and_then(|w| w.assignee.as_deref());
            if i.assignee.as_deref() == Some(me) && before != Some(me) && a_by != me && !(was.is_none() && i.creator == me) {
                made.push(note(NoteKind::Assigned, "assigned", i, &a_by, a_at, stamp_str(team, &i.id, "assignee"), String::new()));
            }
            if before == Some(me) && i.assignee.as_deref() != Some(me) && a_by != me {
                made.push(note(NoteKind::Assigned, "unassigned", i, &a_by, a_at, stamp_str(team, &i.id, "assignee"), String::new()));
            }
            // whoever has an issue this person made hands it back, or on to another
            if i.creator == me && a_by != me && before == Some(a_by.as_str()) && i.assignee.as_deref() != before && i.assignee.as_deref() != Some(me) && p.subscribed(&i.id) {
                made.push(note(NoteKind::Status, "passed", i, &a_by, a_at, stamp_str(team, &i.id, "assignee"), i.assignee.clone().unwrap_or_default()));
            }
            let (d_by, d_at) = stamp_of(team, Entity::Issue, &i.id, "description");
            if mentions.iter().any(means_me) && !was.is_some_and(|w| w.mentions.iter().any(means_me)) && d_by != me && !d_by.is_empty() {
                made.push(note(NoteKind::Mentioned, "mentioned", i, &d_by, d_at, stamp_str(team, &i.id, "description"), excerpt(&i.description)));
            }
            match was {
                Some(w) => {
                    let (s_by, s_at) = stamp_of(team, Entity::Issue, &i.id, "status");
                    if w.status != i.status && s_by != me && p.subscribed(&i.id) {
                        made.push(note(NoteKind::Status, "status", i, &s_by, s_at, stamp_str(team, &i.id, "status"), i.status.clone()));
                    }
                    if closed && !w.closed {
                        newly_closed.push(i.id.clone());
                    }
                    if i.parent != w.parent {
                        if let Some(par) = i.parent.as_ref() {
                            let (by, at) = stamp_of(team, Entity::Issue, &i.id, "parent");
                            if by != me && p.subscribed(par) {
                                if let Some(pi) = issues.iter().find(|x| &x.id == par) {
                                    made.push(note(NoteKind::SubIssues, "subIssue", pi, &by, at, i.id.clone(), i.id.clone()));
                                }
                            }
                        }
                    }
                }
                None if given => {}
                None => {
                    if let Some(par) = i.parent.as_ref() {
                        if i.creator != me && p.subscribed(par) {
                            if let Some(pi) = issues.iter().find(|x| &x.id == par) {
                                made.push(note(NoteKind::SubIssues, "subIssue", pi, &i.creator, i.created, i.id.clone(), i.id.clone()));
                            }
                        }
                    }
                    let triage = team.status_kind(&i.status) == Some(StatusKind::Triage) && i.from_triage && !i.accepted;
                    if triage && triages && i.creator != me && team.access().kind(&i.creator) == Kind::Guest {
                        made.push(note(NoteKind::Triage, "triage", i, &i.creator, i.created, String::new(), String::new()));
                    }
                }
            }
        }
        now_seen.insert(i.id.clone(), Was { assignee: i.assignee.clone(), status: i.status.clone(), closed, parent: i.parent.clone(), mentions });
    }
    // a blocking issue closed: told to those on the issue it blocked
    if !newly_closed.is_empty() {
        for r in team.relations().into_iter().filter(|r| r.kind == crate::model::RelationKind::Blocks && newly_closed.contains(&r.from)) {
            let (Some(blocker), Some(blocked)) = (issues.iter().find(|i| i.id == r.from), issues.iter().find(|i| i.id == r.to)) else { continue };
            let (by, at) = stamp_of(team, Entity::Issue, &blocker.id, "status");
            if by != me && (p.subscribed(&blocked.id) || blocked.assignee.as_deref() == Some(me)) {
                made.push(note(NoteKind::Blocker, "blocker", blocked, &by, at, format!("{}:{}", blocker.id, stamp_str(team, &blocker.id, "status")), blocker.id.clone()));
            }
        }
    }
    // comments
    let mut wrote = HashSet::new();
    let mut comments_now = HashSet::new();
    for i in &issues {
        for c in team.comments(&i.id) {
            comments_now.insert(c.id.clone());
            if c.by == me && !c.deleted {
                wrote.insert(i.id.clone());
            }
            if seen.comments.contains(&c.id) || c.deleted {
                continue;
            }
            if seen.away.contains(&i.id) {
                continue;
            }
            // said before its issue came here
            if c.at <= i.created && team.val(Entity::Comment, &c.id, "created").is_some_and(|v| v.get("from").is_some()) {
                continue;
            }
            let mentioned = words::mentions(&c.text).iter().any(means_me);
            if c.by == me {
                p.auto_sub(&i.id, c.at);
                continue;
            }
            if mentioned {
                p.auto_sub(&i.id, c.at);
            }
            if first && !(given && mentioned) {
                continue;
            }
            if mentioned {
                made.push(note(NoteKind::Mentioned, "mentioned", i, &c.by, c.at, c.id.clone(), excerpt(&c.text)));
            } else if p.subscribed(&i.id) {
                made.push(note(NoteKind::Comments, "comment", i, &c.by, c.at, c.id.clone(), excerpt(&c.text)));
            }
        }
    }
    // project updates, for its lead and those who subscribe
    let mut updates_now = HashSet::new();
    for pr in team.projects() {
        let lead = pr.lead.as_deref() == Some(me);
        let subbed = p.projects.get(&pr.id).map(|s| s.on).unwrap_or(lead);
        for u in team.updates(&pr.id) {
            updates_now.insert(u.id.clone());
            // an answer is told to who posted the update, who answered it and
            // who follows the project, and to anybody it names
            let answers = team.answers(&u.id);
            let in_it = subbed || u.by == me || answers.iter().any(|c| c.by == me);
            for c in answers {
                let new = comments_now.insert(c.id.clone()) && !seen.comments.contains(&c.id);
                let named = words::mentions(&c.text).iter().any(means_me);
                if first || !new || c.deleted || c.by == me || !(in_it || named) {
                    continue;
                }
                let (kind, what) = if named { (NoteKind::Mentioned, "mentioned") } else { (NoteKind::Updates, "answered") };
                made.push(Note {
                    id: note_id(what, &tid, &c.id, ""),
                    kind,
                    what: what.into(),
                    team: tid.clone(),
                    project: Some(pr.id.clone()),
                    issue: None,
                    by: c.by.clone(),
                    at: c.at,
                    detail: excerpt(&c.text),
                    popup: false,
                    more: Default::default(),
                });
            }
            if first || seen.updates.contains(&u.id) || u.by == me || !subbed {
                continue;
            }
            made.push(Note {
                id: note_id("update", &tid, &u.id, ""),
                kind: NoteKind::Updates,
                what: "update".into(),
                team: tid.clone(),
                project: Some(pr.id.clone()),
                issue: None,
                by: u.by.clone(),
                at: u.at,
                detail: excerpt(&u.text),
                popup: false,
                more: Default::default(),
            });
        }
    }
    seen.issues = now_seen;
    seen.comments = comments_now;
    seen.updates = updates_now;
    seen.ready = true;
    seen.version = team.version;
    let theirs = |n: &Note| issues.iter().any(|i| n.issue.as_ref() == Some(&i.id) && (i.creator == me || i.assignee.as_deref() == Some(me) || wrote.contains(&i.id)));
    made.into_iter().filter(|n| p.push(n.clone(), theirs(n))).collect()
}

// ---- previews for phones ----

/// What a writer's device seals for a phone when its change assigns or
/// mentions someone: `{who, what, issue}` and enough to apply the
/// recipient's settings. Sealing it to the space's preview key and its tag
/// are the feed's (feed.md, Notify-only key), not built here
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Preview {
    pub who: String,
    /// "assigned" or "mentioned"
    pub what: String,
    pub team: String,
    pub project: Option<String>,
    pub issue: String,
    /// `ENG-42: Fix the gate`
    pub label: String,
    pub by: String,
}

/// The preview notes a writer's changes call for: each person they assign
/// or mention, never the writer, and only people of the team
pub fn previews(team: &Team, changes: &[Change], writer: &str, label: &dyn Fn(&crate::model::Issue) -> String) -> Vec<Preview> {
    let people = team.access().people();
    let mut out: Vec<Preview> = Vec::new();
    let mut add = |who: &str, what: &str, issue_id: &str| {
        // a mention names a person, a change's value their account
        let Some(who) = people.iter().find(|p| p.is(who)).map(|p| &p.account) else { return };
        if who == writer || out.iter().any(|x| &x.who == who && x.what == what && x.issue == issue_id) {
            return;
        }
        let Some(i) = team.issue(issue_id) else { return };
        out.push(Preview { who: who.clone(), what: what.into(), team: team.id.clone(), project: i.project.clone(), issue: i.id.clone(), label: label(&i), by: writer.into() });
    };
    // what came with an issue moved here was told where it was
    let carried: HashSet<&str> = changes.iter().filter(|c| c.key.field == "created" && c.value.get("from").is_some()).map(|c| c.key.id.as_str()).collect();
    for c in changes.iter().filter(|c| c.author == writer && !carried.contains(c.key.id.as_str()) && team.allowed(c)) {
        match (c.key.entity, c.key.field.as_str()) {
            (Entity::Issue, "assignee") => {
                if let Some(a) = c.value.as_str().filter(|a| !a.is_empty()) {
                    add(a, "assigned", &c.key.id);
                }
            }
            (Entity::Issue, "description") => {
                for m in words::mentions(c.value.as_str().unwrap_or("")) {
                    add(&m, "mentioned", &c.key.id);
                }
            }
            (Entity::Comment, "created") => {
                if let Some(issue) = c.value.get("issue").and_then(|i| i.as_str()) {
                    for m in words::mentions(c.value.get("text").and_then(|t| t.as_str()).unwrap_or("")) {
                        add(&m, "mentioned", issue);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_round_trips_and_refuses_junk() {
        let mut p = Personal::default();
        p.set_sub("i1", false, 5);
        p.settings.muted.insert(Scope::Project("p".into()));
        p.settings.off.insert((Scope::Team("t".into()), NoteKind::Comments));
        p.settings.reach.insert(NoteKind::Status, Reach::Off);
        let b = p.to_bytes();
        assert_eq!(Personal::from_bytes(&b).unwrap(), p);
        assert!(Personal::from_bytes(b"{\"v\":2}").is_err());
        assert!(Personal::from_bytes(&vec![b' '; MAX_FILE + 1]).is_err());
    }

    #[test]
    fn a_full_file_leaves_out_what_it_makes_again() {
        let mut p = Personal::default();
        for n in 0..20_000 {
            p.subs.insert(format!("{n:032x}"), Sub { on: true, manual: n % 1000 == 0, at: n, ..Default::default() });
        }
        assert!(serde_json::to_vec(&p).unwrap().len() > MAX_FILE);
        let kept = Personal::from_bytes(&p.to_bytes()).unwrap();
        assert_eq!(kept.subs.values().filter(|s| s.manual).count(), 20, "what the person chose stays");
        assert!(kept.subs.contains_key(&format!("{:032x}", 19_999)) && !kept.subs.contains_key(&format!("{:032x}", 1)), "the oldest go first");
    }

    #[test]
    fn the_later_view_and_timer_win_whichever_way_they_meet() {
        let (mut a, mut b) = (Personal::default(), Personal::default());
        let v = |name: &str| Some(View { name: name.into(), ..Default::default() });
        a.views.insert("v".into(), (5, "t".into(), v("Old")));
        b.views.insert("v".into(), (6, "t".into(), None));
        a.timers.insert("d".into(), (9, None));
        b.timers.insert("d".into(), (8, Some("i".into())));
        let (mut ab, mut ba) = (a.clone(), b.clone());
        ab.merge(&b);
        ba.merge(&a);
        assert_eq!((&ab.views, &ab.timers), (&ba.views, &ba.timers));
        assert_eq!((&ab.views["v"].2, &ab.timers["d"].1), (&None, &None), "a view deleted later stays deleted");
    }

    #[test]
    fn a_picture_is_said_and_not_its_address() {
        assert_eq!(excerpt("See ![door](.commonty/a) and ![](b)!"), "See Picture and Picture!");
        assert_eq!(excerpt("Wow![x] (y) and ![half](z"), "Wow![x] (y) and ![half](z");
    }

    #[test]
    fn settings_decide() {
        let mut s = Settings::default();
        assert_eq!(s.decide(NoteKind::Assigned, "t", None, Some("i")), Reach::Popup);
        assert_eq!(s.decide(NoteKind::Comments, "t", None, Some("i")), Reach::Popup);
        assert_eq!(s.decide(NoteKind::SubIssues, "t", None, Some("i")), Reach::Inbox);
        s.reach.insert(NoteKind::Comments, Reach::Inbox);
        assert_eq!(s.decide(NoteKind::Comments, "t", None, Some("i")), Reach::Inbox, "what they chose stands");
        s.off.insert((Scope::Project("p".into()), NoteKind::Comments));
        assert_eq!(s.decide(NoteKind::Comments, "t", Some("p"), Some("i")), Reach::Off);
        assert_eq!(s.decide(NoteKind::Comments, "t", Some("q"), Some("i")), Reach::Inbox);
        s.muted.insert(Scope::Issue("i".into()));
        assert_eq!(s.decide(NoteKind::Assigned, "t", None, Some("i")), Reach::Off);
    }
}

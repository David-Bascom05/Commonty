//! Chat history (docs/design/ai.md, History): each chat is a folder of
//! sealed records in the member's space, `ai/chats/<chat>/`, one record per
//! message with its provenance and its parent, and a `meta` record (title,
//! pin). Synced by storage like any file: two devices answering in one
//! chat make two branches, never a lost answer. Editing a message or
//! regenerating an answer is a new record under the same parent.
use crate::files::{self, File};
use crate::provenance::Provenance;
use crate::route::Limit;
use crate::search::Source;
use commonty_ai_runtime::backend::{Message, Part, Role, ToolCall};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const FOLDER: &str = "ai/chats/";
/// A mark for each chat deleted, until its files are gone from the boxes
pub const GONE: &str = "ai/gone/";
/// A record's largest size (pictures included)
pub const MOST_RECORD: usize = 16 * 1024 * 1024;

pub fn new_id() -> String {
    let mut b = [0u8; 16];
    getrandom::getrandom(&mut b).expect("the system's randomness");
    hex::encode(b)
}

pub fn id_ok(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

pub fn chat_folder(chat: &str) -> Option<String> {
    id_ok(chat).then(|| format!("{FOLDER}{chat}/"))
}

pub fn record_path(chat: &str, msg: &str) -> Option<String> {
    (id_ok(chat) && id_ok(msg)).then(|| format!("{FOLDER}{chat}/{msg}"))
}

pub fn meta_path(chat: &str) -> Option<String> {
    id_ok(chat).then(|| format!("{FOLDER}{chat}/meta"))
}

/// One of the person's own things: whose it is, what its app opens it by, and its name
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Thing {
    pub service: String,
    pub item: String,
    pub title: String,
}

/// Whose things the answers left out were made from, and whether that was for a web search
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Without {
    pub apps: Vec<String>,
    pub search: bool,
}

/// Sent in the place of an answer left out, so that the turns stay in order
pub const LEFT_OUT: &str = "(This answer is left out here. If it is needed, say that it was made from things that may not be sent with this question.)";

/// One message, as kept
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub id: String,
    #[serde(default)]
    pub parent: Option<String>,
    pub role: Role,
    pub parts: Vec<Part>,
    /// given with a question. Beside its parts: an app that knows none still shows the words
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<File>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provenance: Option<Provenance>,
    /// the pages its links go to, found by a web search
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sources: Vec<Source>,
    /// the person's own things whose passages were sent for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub things: Option<Vec<Thing>>,
    /// the apps whose things an answer's words may hold: of the passages sent for it, and of the earlier
    /// answers it was given
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub from: Vec<String>,
    /// the earlier answers that were not sent for it
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub without: Option<Without>,
    /// the projects whose instructions or files were sent for it. Not among `from`: they are for whoever answers its chats
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<crate::project::Used>,
    /// an answer stopped or failed: why, shown in place of more text
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub at: u64,
    /// an answer still being written, or cut by a lock: its device goes on with it
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unfinished: bool,
}

impl Record {
    pub fn parse(bytes: &[u8]) -> Option<Record> {
        if bytes.len() > MOST_RECORD {
            return None;
        }
        let r: Record = serde_json::from_slice(bytes).ok()?;
        (id_ok(&r.id) && r.parent.as_deref().is_none_or(id_ok)).then_some(r)
    }

    pub fn bytes(&self) -> Vec<u8> {
        serde_json::to_vec(self).unwrap_or_default()
    }

    pub fn message(&self) -> Message {
        Message { role: self.role, parts: self.parts.clone(), tool_calls: self.tool_calls.clone(), tool_call_id: self.tool_call_id.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Meta {
    pub title: String,
    /// the person gave it that title; else it is the first question's words, which may have been edited since
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    /// the project it is in (project.rs), or none
    #[serde(default)]
    pub folder: String,
    /// a chat pinned to a route, a model or a provider key
    #[serde(default)]
    pub pin: Limit,
    /// its model thinks longer before it answers
    #[serde(default)]
    pub thorough: bool,
    /// it may search the web
    #[serde(default)]
    pub search: bool,
    /// the person's own things are looked through for it
    #[serde(default)]
    pub things: bool,
    /// what the person has remembered is left out of it
    #[serde(default)]
    pub no_memory: bool,
    /// its copies in shared spaces, one of each (share.rs)
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shared: Vec<crate::share::Copy>,
    pub at: u64,
}

impl Meta {
    pub fn parse(bytes: &[u8]) -> Option<Meta> {
        let mut m: Meta = serde_json::from_slice(bytes).ok().filter(|_| bytes.len() <= 64 * 1024)?;
        m.title = m.title.chars().take(120).collect();
        m.folder = m.folder.chars().take(80).collect();
        Some(m)
    }

    pub fn merge(a: &Meta, b: &Meta) -> Meta {
        if b.at > a.at { b.clone() } else { a.clone() }
    }
}

/// A chat's records as a tree
#[derive(Debug, Default, Clone)]
pub struct Chat {
    pub records: BTreeMap<String, Record>,
}

impl Chat {
    pub fn add(&mut self, r: Record) {
        self.records.insert(r.id.clone(), r);
    }

    pub fn children(&self, parent: Option<&str>) -> Vec<&Record> {
        let mut out: Vec<&Record> = self.records.values().filter(|r| r.parent.as_deref() == parent).collect();
        out.sort_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)));
        out
    }

    /// From the first message to `leaf`; a missing parent ends the walk
    /// (a record not synced yet) and a loop never runs forever
    pub fn path(&self, leaf: &str) -> Vec<&Record> {
        let mut out = vec![];
        let mut at = self.records.get(leaf);
        while let Some(r) = at {
            if out.len() > self.records.len() {
                break;
            }
            out.push(r);
            at = r.parent.as_deref().and_then(|p| self.records.get(p));
        }
        out.reverse();
        out
    }

    /// The newest record with no children: the branch shown by default
    pub fn latest_leaf(&self) -> Option<&Record> {
        self.records
            .values()
            .filter(|r| !self.records.values().any(|c| c.parent.as_deref() == Some(r.id.as_str())))
            .max_by(|a, b| a.at.cmp(&b.at).then(a.id.cmp(&b.id)))
    }

    /// The branch of `leaf` without the words of answers made from apps that are not `allowed` where it goes: the
    /// chat to send, the apps those that stay were made from, and the apps of those left out
    pub fn only(&self, leaf: &str, allowed: &dyn Fn(&str) -> bool) -> (Chat, Vec<String>, Vec<String>) {
        let (mut out, mut from, mut left) = (Chat::default(), vec![], vec![]);
        for r in self.path(leaf) {
            let mut r = r.clone();
            let goes = r.from.iter().all(|a| allowed(a));
            for a in &r.from {
                let to = if goes { &mut from } else if allowed(a) { continue } else { &mut left };
                if !to.contains(a) {
                    to.push(a.clone());
                }
            }
            if !goes {
                r.parts = vec![Part::Text { text: LEFT_OUT.into() }];
            }
            out.add(r);
        }
        (out, from, left)
    }

    /// The other answers or edits beside a record, itself included, in order
    pub fn siblings(&self, id: &str) -> Vec<&Record> {
        let Some(r) = self.records.get(id) else { return vec![] };
        self.children(r.parent.as_deref())
    }

    /// What a model is sent of a branch: not the answers that failed before their first word
    pub fn branch(&self, leaf: &str) -> Vec<&Record> {
        self.path(leaf).into_iter().filter(|r| r.error.is_none() || !r.parts.is_empty()).collect()
    }

    /// The messages a model is sent for a branch. `budget`: files::messages
    pub fn messages(&self, leaf: &str, budget: Option<usize>) -> Vec<Message> {
        files::messages(&self.branch(leaf), budget)
    }

    /// A short title from the first question
    pub fn title(&self) -> String {
        title_of(&self.children(None))
    }
}

/// The same from the first question of `all`: of one branch, say, when another holds words taken back
pub fn title_of(all: &[&Record]) -> String {
    let first = all.iter().find(|r| r.role == Role::User).map(|r| Some(r.message().joined()).filter(|t| !t.trim().is_empty()).or(r.files.first().map(|f| f.name.clone())).unwrap_or_default()).unwrap_or_default();
    let t: String = first.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() > 60 { format!("{}…", t.chars().take(59).collect::<String>()) } else if t.is_empty() { "New chat".into() } else { t }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn h(n: u8) -> String {
        format!("{:032x}", n)
    }

    fn rec(id: u8, parent: Option<u8>, role: Role, text: &str, at: u64) -> Record {
        Record { id: h(id), parent: parent.map(h), role, parts: vec![Part::Text { text: text.into() }], files: vec![], tool_calls: vec![], tool_call_id: None, provenance: None, sources: vec![], things: None, from: vec![], without: None, projects: vec![], error: None, at, unfinished: false }
    }

    #[test]
    fn two_devices_answering_make_two_branches_and_the_newest_shows() {
        let mut c = Chat::default();
        c.add(rec(1, None, Role::User, "What is Rust?", 1));
        c.add(rec(2, Some(1), Role::Assistant, "A language.", 2));
        c.add(rec(3, Some(1), Role::Assistant, "A programming language.", 3));
        assert_eq!(c.siblings(&h(2)).len(), 2);
        assert_eq!(c.latest_leaf().unwrap().id, h(3));
        assert_eq!(c.messages(&h(2), None).iter().map(|m| m.joined()).collect::<Vec<_>>(), vec!["What is Rust?", "A language."]);
        assert_eq!(c.title(), "What is Rust?");
    }

    #[test]
    fn a_missing_parent_or_a_loop_ends_the_walk() {
        let mut c = Chat::default();
        c.add(rec(5, Some(9), Role::User, "orphan", 1));
        assert_eq!(c.path(&h(5)).len(), 1);
        let mut a = rec(6, Some(7), Role::User, "a", 1);
        let b = rec(7, Some(6), Role::User, "b", 2);
        a.parent = Some(h(7));
        c.add(a);
        c.add(b);
        assert!(c.path(&h(6)).len() <= c.records.len() + 1);
    }

    #[test]
    fn records_and_paths_check_their_ids() {
        let r = rec(1, None, Role::User, "x", 1);
        assert_eq!(Record::parse(&r.bytes()), Some(r));
        assert!(Record::parse(br#"{"id":"../x","role":"user","parts":[],"at":1}"#).is_none());
        assert!(record_path("../../mail", &h(1)).is_none());
        assert_eq!(record_path(&h(1), &h(2)).unwrap(), format!("ai/chats/{}/{}", h(1), h(2)));
        assert!(id_ok(&new_id()));
    }
}

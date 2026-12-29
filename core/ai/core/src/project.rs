//! Projects (docs/design/ai.md, Projects): chats with the same instructions
//! and files. A project is `ai/projects/<id>/about` and a record for each
//! file, so two devices adding files lose none. A chat names its project in
//! its `folder`; deleted, a project leaves its chats as they are.
use crate::chat::{id_ok, Chat};
use crate::files::{self, File};
use crate::memory;
use commonty_ai_runtime::backend::{Message, Role};
use serde::{Deserialize, Serialize};

pub const FOLDER: &str = "ai/projects/";
/// Characters of instructions: some 2,000 tokens
pub const MOST_TOLD: usize = 8000;
pub const MOST_NAME: usize = 80;

pub fn about_path(id: &str) -> Option<String> {
    id_ok(id).then(|| format!("{FOLDER}{id}/about"))
}

pub fn file_path(id: &str, file: &str) -> Option<String> {
    (id_ok(id) && id_ok(file)).then(|| format!("{FOLDER}{id}/{file}"))
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct About {
    pub name: String,
    /// the person's instructions for its chats
    #[serde(default)]
    pub told: String,
    pub at: u64,
}

impl About {
    pub fn parse(bytes: &[u8]) -> Option<About> {
        serde_json::from_slice(bytes).ok()
    }
    pub fn merge(a: About, b: About) -> About {
        if b.at > a.at { b } else { a }
    }
}

/// What an answer was given of a project, by the name it had then
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Used {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub told: bool,
    #[serde(default)]
    pub files: bool,
}

impl Used {
    /// `all` with this one: a project is in it once, by its last name
    pub fn into(self, all: &mut Vec<Used>) {
        match all.iter_mut().find(|u| u.id == self.id) {
            Some(u) => *u = Used { told: u.told || self.told, files: u.files || self.files, ..self },
            None => all.push(self),
        }
    }
}

/// What goes with each question of a chat besides the chat itself: what its project gives it, and the lines remembered
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub told: String,
    pub files: Vec<File>,
    pub remembered: Vec<String>,
}

impl Project {
    pub fn used(&self) -> Option<Used> {
        let (told, files) = (!self.told.trim().is_empty(), !self.files.is_empty());
        (told || files).then(|| Used { id: self.id.clone(), name: self.name.clone(), told, files })
    }

    /// A chat's messages as they are sent: its instructions first, its files with the chat's first question.
    /// `budget`: files::messages
    pub fn messages(&self, chat: &Chat, leaf: &str, budget: Option<usize>) -> Vec<Message> {
        let mut branch: Vec<_> = chat.branch(leaf).into_iter().cloned().collect();
        if let Some(first) = branch.iter_mut().find(|r| r.role == Role::User) {
            first.files.splice(0..0, self.files.iter().cloned());
        }
        let mut out = files::messages(&branch.iter().collect::<Vec<_>>(), budget);
        let told = Some(self.told.trim().to_string()).filter(|t| !t.is_empty());
        let first: Vec<String> = told.into_iter().chain(memory::framed(&self.remembered)).collect();
        if !first.is_empty() {
            out.insert(0, Message::text(Role::System, first.join("\n\n")));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chat::Record;
    use commonty_ai_runtime::backend::Part;

    fn rec(n: u8, parent: Option<u8>, role: Role, text: &str, files: Vec<File>) -> Record {
        let id = |n: u8| format!("{n:032x}");
        Record { id: id(n), parent: parent.map(id), role, parts: vec![Part::Text { text: text.into() }], files, tool_calls: vec![], tool_call_id: None, provenance: None, sources: vec![], things: None, from: vec![], without: None, projects: vec![], error: None, at: n.into(), unfinished: false }
    }

    #[test]
    fn a_chat_has_its_projects_instructions_first_and_its_files_once() {
        let file = |name: &str, text: &str| File { name: name.into(), text: text.into(), cut: false };
        let mut c = Chat::default();
        c.add(rec(1, None, Role::User, "How wide?", vec![file("own.txt", "of the chat")]));
        c.add(rec(2, Some(1), Role::Assistant, "80 cm", vec![]));
        c.add(rec(3, Some(2), Role::User, "And high?", vec![]));
        let leaf = format!("{:032x}", 3);
        let p = Project { told: " Answer in centimetres \n".into(), files: vec![file("plan.txt", "of the project")], ..Project::default() };
        let m = p.messages(&c, &leaf, None);
        assert_eq!((m.len(), m[0].role, m[0].joined().as_str()), (4, Role::System, "Answer in centimetres"));
        let first = m[1].joined();
        assert!(first.find("of the project").unwrap() < first.find("of the chat").unwrap() && first.ends_with("How wide?"));
        assert_eq!(m[3].joined(), "And high?");
        // too long for the person's own hardware: a later question has the parts that fit it
        let long = (0..400).map(|i| format!("Line {i} says nothing of note here.\n")).collect::<String>() + "The shelf is 211 cm high.\n";
        let p = Project { told: String::new(), files: vec![file("plan.txt", &long)], ..Project::default() };
        let m = p.messages(&c, &leaf, Some(600));
        assert!(m[0].role == Role::User && m[2].joined().contains("…]"));
        // what is said to be used is what went along
        let used = |told: &str, files: Vec<File>| Project { id: "1".into(), name: "Shelf".into(), told: told.into(), files, ..Project::default() }.used().map(|u| (u.told, u.files));
        assert_eq!((used(" \n", vec![]), used("x", vec![]), used("", vec![file("a", "b")])), (None, Some((true, false)), Some((false, true))));
        // no project: as the chat alone
        assert_eq!(Project::default().messages(&c, &leaf, None), c.messages(&leaf, None));
    }
}

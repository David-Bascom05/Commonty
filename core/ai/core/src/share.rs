//! A chat's shared copy (docs/design/ai.md, Sharing a chat): its branch as one
//! text for people to read. Of what was sent with it, only what stands in the
//! chat is in it: no instructions of a project, no remembered line, no passage
//! of the person's own things.
use crate::chat::Record;
use crate::project::Used;
use commonty_ai_runtime::backend::{Part, Role};
use serde::{Deserialize, Serialize};

/// A copy made: the file it is, and what this device put in it last
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copy {
    pub space: String,
    pub name: String,
    pub sum: String,
    pub size: u64,
    pub at: u64,
    /// the shared item it is: another's file may come to have its name
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thing: Option<String>,
}

/// What a copy holds, said before it is shared
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Holds {
    pub messages: usize,
    pub files: Vec<String>,
    /// left out: a text has no pictures
    pub pictures: usize,
    /// the apps whose things its answers were made from ("memory": what is remembered)
    pub from: Vec<String>,
    /// the projects whose instructions or files its answers were given
    pub projects: Vec<Used>,
}

/// `path`: the branch to share, first message first; `me`: who asked
pub fn text(title: &str, me: &str, path: &[&Record]) -> (String, Holds) {
    let (mut out, mut holds) = (format!("# {}\n", line(title)), Holds::default());
    for r in path {
        let said: Vec<&str> = r.parts.iter().filter_map(|p| if let Part::Text { text } = p { Some(text.trim()) } else { None }).filter(|t| !t.is_empty()).collect();
        holds.pictures += r.parts.iter().filter(|p| !matches!(p, Part::Text { .. })).count();
        let who = match r.role {
            Role::User => line(me),
            Role::Assistant => r.provenance.as_ref().and_then(|p| p.provider_model.clone().or_else(|| p.model.as_ref().map(|m| m.id.clone()))).map_or("AI".into(), |m| format!("AI ({})", line(&m))),
            _ => continue,
        };
        if r.unfinished || (said.is_empty() && r.files.is_empty()) {
            continue;
        }
        holds.messages += 1;
        out += &format!("\n## {who}\n\n{}\n", said.join("\n\n"));
        for f in &r.files {
            let fence = "`".repeat(ticks(&f.text).max(2) + 1);
            out += &format!("\n**{}**\n\n{fence}\n{}\n{fence}\n", line(&f.name).replace('*', "\\*"), f.text);
            holds.files.push(f.name.clone());
        }
        for u in &r.projects {
            u.clone().into(&mut holds.projects);
        }
        for a in &r.from {
            if !holds.from.contains(a) {
                holds.from.push(a.clone());
            }
        }
    }
    (out, holds)
}

// a name in a line of its own: it begins no other
fn line(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

// the longest run of ` in it
fn ticks(s: &str) -> usize {
    s.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn record(role: &str, with: serde_json::Value) -> Record {
        let mut r = json!({ "id": "0".repeat(32), "role": role, "parts": [], "at": 1 });
        r.as_object_mut().unwrap().extend(with.as_object().unwrap().clone());
        serde_json::from_value(r).unwrap()
    }

    #[test]
    fn a_branch_is_titled_by_its_own_first_question() {
        let ask = |id: &str, text: &str| record("user", json!({ "id": id.repeat(32), "parts": [{ "type": "text", "text": text }] }));
        let mut c = crate::chat::Chat::default();
        c.add(ask("1", "WORDS TAKEN BACK"));
        c.add(ask("2", "What did it cost?"));
        assert_eq!(c.title(), "WORDS TAKEN BACK");
        assert_eq!(crate::chat::title_of(&c.path(&"2".repeat(32))), "What did it cost?");
    }

    #[test]
    fn a_copy_holds_what_stands_in_the_chat_and_says_what_that_is() {
        let all = [
            record("system", json!({ "parts": [{ "type": "text", "text": "SECRET-TOLD" }] })),
            record("user", json!({ "parts": [{ "type": "text", "text": "What did it cost?" }], "files": [{ "name": "a\n# b.txt", "text": "has ``` in it", "cut": false }] })),
            record("assistant", json!({ "parts": [{ "type": "text", "text": "42 euros" }], "from": ["mail", "memory"], "projects": [{ "id": "1", "name": "Shelf", "told": true }], "things": [{ "service": "mail", "item": "1", "title": "SECRET-TITLE" }] })),
            record("user", json!({ "parts": [{ "type": "text", "text": "Sure?" }] })),
            record("assistant", json!({ "parts": [{ "type": "text", "text": "HALF" }], "unfinished": true })),
            record("assistant", json!({ "error": "overloaded" })),
            record("assistant", json!({ "parts": [{ "type": "text", "text": "Yes" }], "projects": [{ "id": "1", "name": "Shelves", "files": true }] })),
        ];
        let (t, h) = text("The\nkettle", "ann", &all.iter().collect::<Vec<_>>());
        assert_eq!(t, "# The kettle\n\n## ann\n\nWhat did it cost?\n\n**a # b.txt**\n\n````\nhas ``` in it\n````\n\n## AI\n\n42 euros\n\n## ann\n\nSure?\n\n## AI\n\nYes\n");
        assert_eq!(h, Holds { messages: 4, files: vec!["a\n# b.txt".into()], pictures: 0, from: vec!["mail".into(), "memory".into()], projects: vec![Used { id: "1".into(), name: "Shelves".into(), told: true, files: true }] });
    }
}

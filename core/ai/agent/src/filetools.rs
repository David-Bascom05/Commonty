//! The Read and Edit tools over the session's folder, as a `Tools`: the
//! arguments are JSON the model wrote, so nothing in them is trusted; the
//! rules see the path each call names and whether it changes anything.
use crate::folder::Folder;
use crate::Tools;
use commonty_ai::rules::{Request, Resource};
use commonty_ai::runtime::backend::{Tool, ToolCall};
use serde_json::{json, Value};

pub struct FileTools {
    pub folder: Folder,
}

fn args(c: &ToolCall) -> Result<Value, String> {
    if c.arguments.len() > 2 << 20 {
        return Err("the arguments are too long".into());
    }
    serde_json::from_str(&c.arguments).map_err(|_| "the arguments are not JSON".to_string())
}

fn path_of(v: &Value) -> Result<String, String> {
    match v["path"].as_str() {
        Some(p) if !p.is_empty() && p.len() <= 4096 && !p.contains('\0') => Ok(p.to_string()),
        _ => Err("a call names a path".into()),
    }
}

impl Tools for FileTools {
    fn specs(&self) -> Vec<Tool> {
        vec![
            Tool { name: "Read".into(), description: "Read a text file in the session's folder".into(), parameters: json!({ "type": "object", "properties": { "path": { "type": "string" } }, "required": ["path"] }) },
            Tool { name: "Edit".into(), description: "Write a text file in the session's folder".into(), parameters: json!({ "type": "object", "properties": { "path": { "type": "string" }, "text": { "type": "string" } }, "required": ["path", "text"] }) },
        ]
    }

    fn request(&self, c: &ToolCall) -> Result<Request, String> {
        let v = args(c)?;
        let path = path_of(&v)?;
        match c.name.as_str() {
            "Read" => Ok(Request { name: "Read".into(), resources: vec![Resource::Path(path)], change: false, risky: false }),
            "Edit" => Ok(Request { name: "Edit".into(), resources: vec![Resource::Path(path)], change: true, risky: false }),
            _ => Err("not a tool of this session".into()),
        }
    }

    fn in_folder(&self, c: &ToolCall) -> bool {
        args(c).and_then(|v| path_of(&v)).is_ok_and(|p| self.folder.resolve(&p).is_ok())
    }

    fn run(&mut self, c: &ToolCall) -> Result<String, String> {
        let v = args(c)?;
        let path = path_of(&v)?;
        match c.name.as_str() {
            "Read" => self.folder.read(&path).map_err(|e| format!("{e:?}")),
            "Edit" => {
                let text = v["text"].as_str().ok_or("an edit has text")?;
                self.folder.write(&path, text).map_err(|e| format!("{e:?}"))?;
                Ok(format!("wrote {} bytes", text.len()))
            }
            _ => Err("not a tool of this session".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{run, Answer, Model, Outcome, Session, Turn};
    use commonty_ai::rules::{Mode, Rules};
    use commonty_ai::runtime::backend::{Message, Part, Role};
    use std::fs;

    struct Script(Vec<Turn>);
    impl Model for Script {
        fn turn(&mut self, _: &[Message], _: &[Tool]) -> Result<Turn, String> {
            Ok(self.0.remove(0))
        }
    }
    fn call(id: &str, name: &str, args: Value) -> ToolCall {
        ToolCall { id: id.into(), name: name.into(), arguments: args.to_string() }
    }

    #[test]
    fn in_folder_reads_and_edits_run_in_accept_edits_mode_and_outside_ones_never() {
        let d = std::env::temp_dir().join(format!("commonty-agent-ft-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(d.join("in")).unwrap();
        fs::write(d.join("secret"), "s").unwrap();
        let mut tools = FileTools { folder: Folder::new(&d.join("in")).unwrap() };
        let member = Rules::default();
        let s = Session { mode: Mode::AcceptEdits, member: &member, program: None, max_turns: 5 };
        let mut model = Script(vec![
            Turn { text: String::new(), calls: vec![call("1", "Edit", json!({ "path": "n.txt", "text": "hello" })), call("2", "Read", json!({ "path": "n.txt" })), call("3", "Read", json!({ "path": "../secret" }))] },
            Turn { text: "fin".into(), calls: vec![] },
        ]);
        let mut m = vec![Message { role: Role::User, parts: vec![Part::Text { text: "go".into() }], tool_calls: vec![], tool_call_id: None }];
        let mut asked = Vec::new();
        let o = run(&s, &mut model, &mut tools, &mut m, &mut |c| {
            asked.push(c.id.clone());
            Answer::No
        });
        assert_eq!(o, Outcome::Done("fin".into()));
        assert_eq!(fs::read_to_string(d.join("in/n.txt")).unwrap(), "hello");
        let text = |id: &str| m.iter().find(|x| x.tool_call_id.as_deref() == Some(id)).map(|x| match &x.parts[0] { Part::Text { text } => text.clone(), _ => String::new() }).unwrap();
        assert_eq!(text("2"), "hello");
        assert!(text("3").starts_with("refused") || text("3").starts_with("failed"), "{}", text("3"));
        assert_ne!(text("3"), "s", "the file outside was not read");
    }

    #[test]
    fn bad_arguments_and_unknown_tools_are_refused_before_anything_runs() {
        let d = std::env::temp_dir().join(format!("commonty-agent-ft2-{}", std::process::id()));
        fs::create_dir_all(&d).unwrap();
        let t = FileTools { folder: Folder::new(&d).unwrap() };
        for bad in [call("1", "Read", json!({})), call("2", "Read", json!({ "path": "" })), call("3", "Run", json!({ "path": "x" })), ToolCall { id: "4".into(), name: "Read".into(), arguments: "not json".into() }] {
            assert!(t.request(&bad).is_err());
        }
    }
}

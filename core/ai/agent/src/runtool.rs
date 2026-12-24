//! The Run tool (docs/design/ai.md, Agent): a shell command judged before it
//! runs, then handed to the session's sandbox. The sandbox is the box the
//! command runs in (Landlock and seccomp on Linux, Seatbelt on macOS, a job
//! object on Windows; they come with the OS parts), so this crate only
//! asks it and bounds what comes back.
use crate::command::judge;
use crate::Tools;
use commonty_ai::rules::{Request, Resource};
use commonty_ai::runtime::backend::{Tool, ToolCall};
use serde_json::{json, Value};

pub const MAX_COMMAND: usize = 16 * 1024;
pub const MAX_OUTPUT: usize = 64 * 1024;

/// What runs a command inside the session's sandbox
pub trait Sandbox {
    fn exec(&mut self, command: &str) -> Result<Outcome, String>;
}

/// Why no command runs on this system, in words for a person, or none where a sandbox is built and
/// tested: Linux. Seatbelt on macOS and a job object on Windows are not yet, and until they are a
/// command does not run there at all, never without a sandbox
pub fn no_commands_here() -> Option<&'static str> {
    if cfg!(target_os = "linux") {
        None
    } else if cfg!(target_os = "macos") {
        Some("Running commands is not available on macOS yet: the sandbox for them is not built, so the agent reads and edits files in its folder but runs nothing.")
    } else {
        Some("Running commands is not available on this system yet: the sandbox for them is not built, so the agent reads and edits files in its folder but runs nothing.")
    }
}

/// The sandbox of a system that has none: every command is refused, and said so plainly
pub struct NoSandbox;

impl Sandbox for NoSandbox {
    fn exec(&mut self, _: &str) -> Result<Outcome, String> {
        Err(no_commands_here().unwrap_or("No sandbox was given, so the command did not run.").to_string())
    }
}

pub struct Outcome {
    pub code: i32,
    pub output: String,
}

pub struct RunTools<S: Sandbox> {
    pub sandbox: S,
}

fn command_of(c: &ToolCall) -> Result<String, String> {
    let v: Value = serde_json::from_str(&c.arguments).map_err(|_| "the arguments are not JSON".to_string())?;
    match v["command"].as_str() {
        Some(s) if !s.trim().is_empty() && s.len() <= MAX_COMMAND && !s.contains('\0') => Ok(s.to_string()),
        _ => Err("a call names a command".into()),
    }
}

/// The output kept to its bound, at a character boundary, saying so
pub fn bound(mut s: String) -> String {
    if s.len() > MAX_OUTPUT {
        let mut at = MAX_OUTPUT;
        while !s.is_char_boundary(at) {
            at -= 1;
        }
        s.truncate(at);
        s.push_str("\n[output cut]");
    }
    s
}

impl<S: Sandbox> Tools for RunTools<S> {
    fn specs(&self) -> Vec<Tool> {
        vec![Tool { name: "Run".into(), description: "Run a shell command in the session's sandbox".into(), parameters: json!({ "type": "object", "properties": { "command": { "type": "string" } }, "required": ["command"] }) }]
    }

    fn request(&self, c: &ToolCall) -> Result<Request, String> {
        if c.name != "Run" {
            return Err("not a tool of this session".into());
        }
        let cmd = command_of(c)?;
        let j = judge(&cmd);
        Ok(Request { name: "Run".into(), resources: vec![Resource::Command(cmd)], change: j.change, risky: j.risky })
    }

    fn in_folder(&self, _: &ToolCall) -> bool {
        false
    }

    fn run(&mut self, c: &ToolCall) -> Result<String, String> {
        let cmd = command_of(c)?;
        let o = self.sandbox.exec(&cmd)?;
        Ok(bound(format!("exit {}\n{}", o.code, o.output)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fake(Vec<String>);
    impl Sandbox for Fake {
        fn exec(&mut self, command: &str) -> Result<Outcome, String> {
            self.0.push(command.into());
            Ok(Outcome { code: 0, output: "é".repeat(MAX_OUTPUT) })
        }
    }
    fn call(args: &str) -> ToolCall {
        ToolCall { id: "1".into(), name: "Run".into(), arguments: args.into() }
    }

    #[test]
    fn the_rules_see_the_command_and_what_it_does() {
        let t = RunTools { sandbox: Fake(vec![]) };
        let r = t.request(&call(r#"{"command":"ls -la"}"#)).unwrap();
        assert_eq!((r.change, r.risky), (false, false));
        let r = t.request(&call(r#"{"command":"git push --force"}"#)).unwrap();
        assert_eq!((r.change, r.risky), (true, true));
        assert_eq!(r.resources, vec![Resource::Command("git push --force".into())]);
    }

    // where no sandbox is built (macOS, Windows) the command is refused whatever it is, with words a person
    // can read; Linux has one
    #[test]
    fn where_there_is_no_sandbox_no_command_runs_and_it_is_said() {
        let mut t = RunTools { sandbox: NoSandbox };
        let said = t.run(&call(r#"{"command":"echo hi > made.txt"}"#)).unwrap_err();
        assert!(said.contains("not available") && said.contains("runs nothing") || said.contains("did not run"), "{said}");
        assert!(!said.contains("hi"));
        assert_eq!(no_commands_here().is_none(), cfg!(target_os = "linux"));
    }

    #[test]
    fn bad_calls_never_reach_the_sandbox() {
        let t = RunTools { sandbox: Fake(vec![]) };
        for bad in [r#"{}"#, r#"{"command":"  "}"#, r#"{"command":"a\u0000b"}"#, "nope"] {
            assert!(t.request(&call(bad)).is_err(), "{bad}");
        }
        assert!(t.request(&ToolCall { name: "Read".into(), ..call(r#"{"command":"ls"}"#) }).is_err());
        assert!(t.sandbox.0.is_empty());
    }

    #[test]
    fn output_is_bounded_at_a_character() {
        let mut t = RunTools { sandbox: Fake(vec![]) };
        let out = t.run(&call(r#"{"command":"cat big"}"#)).unwrap();
        assert!(out.ends_with("[output cut]"));
        assert!(out.len() <= MAX_OUTPUT + 20);
        assert_eq!(t.sandbox.0, ["cat big"]);
    }
}

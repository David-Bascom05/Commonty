//! The command as built, with a made-up app at the other end of its socket
#![cfg(unix)]
use commonty_agent::commands::COMMANDS;
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Grant, Request, Risk};
use commonty_agent::server::{Backend, Question, Reply, Server};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Arc, Mutex};

type Answers = Box<dyn Fn(&Request) -> Result<Value, String> + Send + Sync>;

struct App {
    answers: Answers,
    asked_of_it: Mutex<Vec<String>>,
}

impl Backend for App {
    fn session(&self) -> Option<u64> {
        Some(1)
    }
    fn show_unlock(&self) {}
    fn ask(&self, _: &Question) -> bool {
        true
    }
    fn grant_for(&self, _: &Question) -> Grant {
        Grant::all()
    }
    fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.asked_of_it.lock().unwrap().push(req.name().to_string());
        (self.answers)(&req).map(Reply::Json)
    }
}

struct World {
    tmp: tempfile::TempDir,
    app: Arc<App>,
    server: Arc<Server>,
}

const CLI: &str = env!("CARGO_BIN_EXE_commonty-cli");

impl World {
    fn new(answers: impl Fn(&Request) -> Result<Value, String> + Send + Sync + 'static) -> World {
        peer::init_known(Known::system().with([PathBuf::from(CLI)]));
        let tmp = tempfile::tempdir().unwrap();
        let app = Arc::new(App { answers: Box::new(answers), asked_of_it: Mutex::default() });
        let server = Server::start(app.clone(), Listener::bind(&tmp.path().join("agent").join("agent.sock")).unwrap(), &tmp.path().join("in"));
        World { tmp, app, server }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(CLI);
        c.args(args).current_dir(self.tmp.path()).env("COMMONTY_AGENT", self.tmp.path().join("agent").join("agent.sock")).stdin(Stdio::null());
        c
    }

    fn run(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// The requests the app was asked since the last look
    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.app.asked_of_it.lock().unwrap())
    }
}

impl Drop for World {
    fn drop(&mut self) {
        self.server.stop();
    }
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

fn files(req: &Request) -> Result<Value, String> {
    Ok(match req {
        Request::FilesList { .. } => json!([{ "name": "plans/may.txt", "size": 10, "time": 0 }, { "name": "plans/may.txt.old", "size": 7, "time": 0 }]),
        _ => Value::Null,
    })
}

#[test]
fn an_option_a_command_does_not_have_is_refused_before_anything_is_asked_of_the_app() {
    let w = World::new(files);
    for c in COMMANDS {
        for unknown in ["--no-such-option", "-n", "--dry-run=yes"] {
            // enough words for any of them; `computer ssh` hands on what follows the name
            let words: Vec<&str> = match (c.group, c.verb) {
                ("computer", "ssh") => vec!["computer", "ssh", unknown, "workshop"],
                ("queue", _) => vec!["queue", "tool", "off", unknown],
                (g, v) => vec![g, v, "tool", "1", "approve", unknown],
            };
            let o = w.run(&words);
            assert_eq!(o.status.code(), Some(1), "{words:?}");
            assert!(text(&o.stderr).contains(&format!("no option {unknown} here, so nothing was done")), "{words:?}: {}", text(&o.stderr));
            assert!(o.stdout.is_empty(), "{words:?}");
            assert_eq!(w.asked(), Vec::<String>::new(), "{words:?}");
        }
    }
    // another command's option is not this one's
    for words in [&["git", "delete", "tool", "--draft"][..], &["photos", "trash", "ab", "--force"], &["files", "put", "a.txt", "--dry-run"]] {
        assert_eq!(w.run(words).status.code(), Some(1), "{words:?}");
        assert_eq!(w.asked(), Vec::<String>::new(), "{words:?}");
    }
    // and after `--` a word is a name, whatever it starts with
    assert!(w.run(&["files", "delete", "--", "-n"]).status.success());
    assert_eq!(w.asked(), ["files.delete"]);
}

#[test]
fn a_dry_run_of_a_delete_names_the_file_and_deletes_nothing() {
    let w = World::new(files);
    let o = w.run(&["files", "delete", "plans/may.txt", "--dry-run"]);
    assert!(o.status.success(), "{}", text(&o.stderr));
    assert_eq!(text(&o.stdout), "would delete plans/may.txt (10 bytes)\n");
    assert_eq!(w.asked(), ["files.list"]);
    // a name that only starts others is no file
    let o = w.run(&["files", "delete", "--dry-run", "plans/"]);
    assert_eq!(o.status.code(), Some(1));
    assert_eq!(w.asked().iter().filter(|r| *r != "files.list").count(), 0);
    assert!(w.run(&["files", "delete", "plans/may.txt"]).status.success());
    assert_eq!(w.asked(), ["files.delete"]);
}

//! The command as built, with a made-up app at the other end of its socket
#![cfg(unix)]
use commonty_agent::commands::COMMANDS;
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Grant, Request, Risk, Service};
use commonty_agent::server::{Backend, Question, Reply, Server};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

type Answers = Box<dyn Fn(&Request) -> Result<Value, String> + Send + Sync>;

struct App {
    answers: Answers,
    asked_of_it: Mutex<Vec<String>>,
    off: AtomicBool,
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
        let v = (self.answers)(&req)?;
        // a file's bytes follow its size
        Ok(match (&req, v["bytes"].as_str()) {
            (Request::FilesGet { .. } | Request::GitRunOutput { .. } | Request::PhotosCollages { .. }, Some(b)) => {
                Reply::Then(json!({ "size": b.len() }), vec![Box::new(std::io::Cursor::new(b.as_bytes().to_vec()))])
            }
            _ => Reply::Json(v),
        })
    }
    fn serve_photos(&self, req: Request, _: &peer::Program, _: &Grant, _: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        self.serve(req, None, confirm)
    }
    fn service_on(&self, _: Service) -> Result<(), String> {
        if self.off.load(Ordering::SeqCst) { Err("Git is off for programs on this computer. Turn it on in the Commonty app: Settings, Developer settings".into()) } else { Ok(()) }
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
        let app = Arc::new(App { answers: Box::new(answers), asked_of_it: Mutex::default(), off: AtomicBool::new(false) });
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

// With an app that really deletes: after every way to write the dry run all
// the files are there, and only the list was asked for
#[test]
fn a_dry_run_leaves_every_file_where_it_is() {
    let kept = Arc::new(Mutex::new(vec!["a.txt", "plans/may.txt", "plans/may.txt.old", "--dry-run"]));
    let held = kept.clone();
    let w = World::new(move |req| {
        let mut k = held.lock().unwrap();
        Ok(match req {
            Request::FilesList { prefix } => k.iter().filter(|n| n.starts_with(prefix.as_deref().unwrap_or(""))).map(|n| json!({ "name": n, "size": 1, "time": 0 })).collect(),
            Request::FilesDelete { name } => {
                k.retain(|n| n != name);
                Value::Null
            }
            _ => return Err("not asked for here".into()),
        })
    });
    let all = kept.lock().unwrap().clone();
    for (words, code) in [
        (&["a.txt", "--dry-run"][..], 0),
        (&["--dry-run", "a.txt"], 0),
        (&["plans/may.txt", "--dry-run"], 0),
        (&["--dry-run", "--", "--dry-run"], 0),
        (&["plans/", "--dry-run"], 1),
        (&["plans/may", "--dry-run"], 1),
        (&["no-such-file", "--dry-run"], 1),
        (&["--dry-run"], 1),
        (&["", "--dry-run"], 1),
    ] {
        let o = w.run(&[&["files", "delete"], words].concat());
        assert_eq!(o.status.code(), Some(code), "{words:?}: {}", text(&o.stderr));
        assert_eq!(*kept.lock().unwrap(), all, "{words:?}");
        assert!(w.asked().iter().all(|r| r == "files.list"), "{words:?}");
    }
    // and without it the one named goes, and no other
    assert!(w.run(&["files", "delete", "plans/may.txt"]).status.success());
    assert_eq!(*kept.lock().unwrap(), ["a.txt", "plans/may.txt.old", "--dry-run"]);
}

// what reads the command's output takes one line and goes, as `head -n 1`
fn first_line(mut c: Command) -> (String, Output) {
    use std::io::{BufRead, BufReader};
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let mut line = String::new();
    BufReader::with_capacity(16, child.stdout.take().unwrap()).read_line(&mut line).unwrap();
    (line, child.wait_with_output().unwrap())
}

#[test]
fn a_reader_that_goes_early_ends_the_command_quietly() {
    let w = World::new(|req| {
        Ok(match req {
            // far more than a pipe holds
            Request::GitRuns { .. } => (0..20_000).map(|n| json!({ "run": format!("{n:064x}"), "conclusion": "success", "workflow": "ci.yml", "job": "test", "started": 20_000 - n })).collect(),
            Request::GitRunOutput { .. } => json!({ "bytes": "beans\n".repeat(200_000) }),
            _ => json!({ "done": "x".repeat(200_000) }),
        })
    });
    // the first use waits for the person, and says so
    assert!(w.run(&["git", "list"]).status.success());
    let (line, o) = first_line(w.command(&["git", "runs", "tool"]));
    assert!(line.ends_with("success  ci.yml  test\n"), "{line}");
    assert_eq!((o.status.code(), text(&o.stderr).as_str()), (Some(0), ""));
    let (line, o) = first_line(w.command(&["git", "run-output", "tool", "1"]));
    assert_eq!((line.as_str(), o.status.code(), text(&o.stderr).as_str()), ("beans\n", Some(0), ""));
    // a command of several changes makes them all, read or not
    w.asked();
    let mut c = w.command(&["pr", "edit", "tool", "4", "--title", "T", "--body", "B", "--state", "done"]);
    let mut child = c.stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    drop(child.stdout.take());
    let o = child.wait_with_output().unwrap();
    assert_eq!((o.status.code(), text(&o.stderr).as_str()), (Some(0), ""));
    assert_eq!(w.asked().len(), 3);
}

#[test]
fn help_goes_to_standard_output_and_asks_nothing_of_the_app() {
    let w = World::new(files);
    for (words, says) in [
        (&["--help"][..], "commonty files delete <name>"),
        (&["help"], "commonty git list"),
        (&["files", "--help"], "commonty files put"),
        (&["queue", "-h"], "commonty queue <repo>"),
        (&["files", "delete", "--help"], "--dry-run: Say what"),
        (&["files", "delete", "plans/may.txt", "-h"], "Deletes a file."),
        (&["pr", "edit", "tool", "4", "--title", "T", "--help"], "Changes a pull request."),
        (&["computer", "ssh", "--help"], "Opens a shell"),
    ] {
        let o = w.run(words);
        assert_eq!((o.status.code(), text(&o.stderr).as_str()), (Some(0), ""), "{words:?}");
        assert!(text(&o.stdout).contains(says), "{words:?}: {}", text(&o.stdout));
        assert_eq!(w.asked(), Vec::<String>::new(), "{words:?}");
    }
    // as another option's value, or after `--`, it is a word
    assert!(w.run(&["pr", "comment", "tool", "4", "--body", "--help"]).status.success());
    assert!(w.run(&["files", "delete", "--", "--help"]).status.success());
    assert_eq!(w.asked(), ["git.talk", "files.delete"]);
    // and what is no command still says so on standard error
    for words in [&[][..], &["nothing", "--help"], &["files", "rename", "--help"]] {
        let o = w.run(words);
        assert_eq!((o.status.code(), text(&o.stdout).as_str()), (Some(1), ""), "{words:?}");
    }
}

#[test]
fn every_command_ends_with_3_while_its_service_is_off() {
    let w = World::new(files);
    w.app.off.store(true, Ordering::SeqCst);
    for words in [&["git", "list"][..], &["pr", "list", "tool"], &["issue", "view", "tool", "4"], &["queue", "tool"], &["files", "list"]] {
        let o = w.run(words);
        assert_eq!(o.status.code(), Some(3), "{words:?}: {}", text(&o.stderr));
        assert!(text(&o.stderr).contains("off for programs on this computer"), "{words:?}");
    }
    let o = w.run(&["pr", "list", "tool"]);
    let said: Value = serde_json::from_slice(&o.stderr).unwrap();
    assert_eq!(said["error"]["code"], "denied");
    w.app.off.store(false, Ordering::SeqCst);
    assert!(w.run(&["pr", "list", "tool"]).status.success());
}

#[test]
fn files_get_is_never_over_a_file_there_unless_forced() {
    let w = World::new(|req| if matches!(req, Request::FilesGet { .. }) { Ok(json!({ "bytes": "new" })) } else { files(req) });
    let mine = w.tmp.path().join("may.txt");
    std::fs::write(&mine, "mine").unwrap();
    for words in [&["files", "get", "plans/may.txt"][..], &["files", "get", "plans/june.txt", "may.txt"]] {
        let o = w.run(words);
        assert_eq!(o.status.code(), Some(1));
        assert!(text(&o.stderr).contains("already there (--force to replace it)"), "{}", text(&o.stderr));
    }
    assert_eq!((std::fs::read_to_string(&mine).unwrap().as_str(), w.asked()), ("mine", vec![]));
    assert!(w.run(&["files", "get", "plans/may.txt", "--force"]).status.success());
    assert_eq!(std::fs::read_to_string(&mine).unwrap(), "new");
    assert!(w.run(&["files", "get", "plans/june.txt"]).status.success());
    assert_eq!(std::fs::read_to_string(w.tmp.path().join("june.txt")).unwrap(), "new");
    assert_eq!(text(&w.run(&["files", "get", "plans/may.txt", "-"]).stdout), "new");
}

#[test]
fn secrets_and_on_failure_print_the_name_and_the_choice() {
    let w = World::new(|req| {
        Ok(match req {
            Request::GitSecrets { .. } => json!([{ "name": "DEPLOY_TOKEN", "branches": ["main"], "workflows": [], "set": 1 }, { "name": "KEY", "branches": [], "workflows": [], "set": 2 }]),
            Request::GitOnFailure { choice: Some(c), .. } if c == "stop" => json!({ "onFailure": "stop" }),
            Request::GitOnFailure { .. } => json!({ "onFailure": null }),
            _ => Value::Null,
        })
    });
    let said = |words: &[&str]| text(&w.run(words).stdout);
    assert_eq!(said(&["git", "secrets", "tool"]), "DEPLOY_TOKEN\nKEY\n");
    assert_eq!(said(&["git", "on-failure", "tool"]), "default\n");
    assert_eq!(said(&["git", "on-failure", "tool", "stop"]), "stop\n");
}

#[test]
fn a_collage_is_made_then_saved_and_never_over_a_file_or_half_asked() {
    let id = "ab".repeat(16);
    let back = id.clone();
    let w = World::new(move |r| Ok(match r {
        Request::PhotosCollage(c) => { assert!(c.ids.len() == 2 && c.size.as_deref() == Some("a4")); json!({ "id": back }) }
        Request::PhotosCollages { of: Some(of), kind: Some(k), .. } => { assert!(*of == back && k == "pdf"); json!({ "bytes": "%PDF-1" }) }
        _ => Value::Null,
    }));
    let (a, b) = ("1".repeat(64), "2".repeat(64));
    let args = ["photos", "collage", &a, &b, "--size", "a4", "--save", "us.pdf"];
    let o = w.run(&args);
    assert!(o.status.success() && text(&o.stdout).trim() == id, "{}", text(&o.stderr));
    assert_eq!(std::fs::read(w.tmp.path().join("us.pdf")).unwrap(), b"%PDF-1");
    assert_eq!(w.asked(), ["photos.collage", "photos.collages"]);
    // a second time the file is there: nothing is made that could not be saved
    assert!(!w.run(&args).status.success() && w.asked().is_empty());
    assert!(!w.run(&["photos", "collage", &a, "--save", "us.doc"]).status.success() && w.asked().is_empty());
    // one there is, only saved
    let o = w.run(&["photos", "collage", "--of", &id, "--save", "us.pdf", "--force"]);
    assert!(o.status.success() && w.asked() == ["photos.collages"], "{}", text(&o.stderr));
}

// each app is asked by itself: one that says no, or has nothing to say, is
// named and holds up no other
#[test]
fn a_search_asks_each_app_and_leaves_out_one_that_does_not_answer() {
    let w = World::new(|req| match req {
        Request::Find { app: Service::Files, words, limit, .. } => {
            assert_eq!((words.as_str(), *limit), ("lake house", Some(5)));
            Ok(json!({ "hits": [{ "id": "trip/lake.pdf", "title": "lake.pdf", "under": "trip", "at": 86_400, "how": "named" }, { "id": "a\u{1b}[2J", "title": "two\nlines", "under": "", "at": null, "how": "said" }], "more": true }))
        }
        Request::Find { .. } => Err("Mail is off in the Commonty app: Settings, Apps".into()),
        _ => Err("another request".into()),
    });
    let o = w.run(&["find", "lake", "house", "--in", "mail,files", "--limit", "5"]);
    let (out, err) = (text(&o.stdout), text(&o.stderr));
    assert!(o.status.success(), "{err}");
    let lines: Vec<&str> = out.lines().collect();
    assert!(lines.len() == 2 && lines[0].starts_with("files   trip/lake.pdf  1970-01-02") && lines[0].ends_with("lake.pdf  trip"), "{out}");
    assert!(lines[1].contains("two lines") && !out.contains('\u{1b}'), "{out:?}");
    assert!(err.contains("Mail: Mail is off") && err.contains("(Files: more"), "{err}");
    assert_eq!(w.asked(), ["find", "find"]);
    // none answers: an error, and what was off has its own exit code
    assert_eq!(w.run(&["find", "x", "--in", "mail"]).status.code(), Some(3));
    w.asked();
    // refused before anything is asked
    for bad in [&["find"][..], &["find", "x", "--in", "passwords"], &["find", "x", "--limit", "many"], &["find", "x", "--limit", "500"]] {
        assert_eq!(w.run(bad).status.code(), Some(1), "{bad:?}");
    }
    assert!(w.asked().is_empty());
}

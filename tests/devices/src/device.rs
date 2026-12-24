//! A device as the story sees it: a process, spoken to as a person at its window

use serde_json::{json, Value};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

/// The longest one thing at the window may take before the story fails
const ANSWER: Duration = Duration::from_secs(60);

struct Running {
    child: Child,
    stdin: ChildStdin,
    answers: Receiver<Value>,
}

pub struct Person {
    pub name: String,
    config: Value,
    log: PathBuf,
    running: Option<Running>,
}

impl Person {
    pub(crate) fn new(name: &str, config: Value, log: PathBuf) -> Person {
        let mut p = Person { name: name.to_string(), config, log, running: None };
        p.start();
        p
    }

    /// The app opened
    pub fn start(&mut self) {
        let err = File::options().create(true).append(true).open(&self.log).expect("the device's log");
        let mut child = Command::new(crate::world::built("two-devices-device"))
            .arg(self.config.to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(err)
            .spawn()
            .expect("a device starts");
        let stdin = child.stdin.take().unwrap();
        let out = BufReader::new(child.stdout.take().unwrap());
        let (tx, answers) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in out.lines().map_while(Result::ok) {
                if let Some(v) = line.strip_prefix('@').and_then(|l| serde_json::from_str(l).ok()) {
                    let _ = tx.send(v);
                }
            }
        });
        self.running = Some(Running { child, stdin, answers });
    }

    pub fn ask(&mut self, request: Value) -> Result<Value, String> {
        let r = self.running.as_mut().expect("the app is open");
        writeln!(r.stdin, "{request}").map_err(|e| format!("{}'s app is gone: {e}", self.name))?;
        match r.answers.recv_timeout(ANSWER) {
            Ok(v) => match v.get("err") {
                Some(e) => Err(e.as_str().unwrap_or_default().to_string()),
                None => Ok(v["ok"].clone()),
            },
            Err(RecvTimeoutError::Timeout) => panic!("{}: no answer to {} within {} s", self.name, request["do"], ANSWER.as_secs()),
            Err(RecvTimeoutError::Disconnected) => panic!("{}'s app ended (see its log)", self.name),
        }
    }

    pub fn does(&mut self, request: Value) -> Value {
        let what = request.clone();
        self.ask(request).unwrap_or_else(|e| panic!("{}: {what}: {e}", self.name))
    }

    pub fn sign_up(&mut self, invite: &str, name: &str) {
        let done = self.does(json!({ "do": "signUp", "invite": invite, "name": name }));
        assert_eq!(done["done"], true, "{name} is not signed up: {done}");
    }

    /// This device asks to join `name`'s account and shows a code, for another
    /// device to approve
    pub fn join(&mut self, name: &str) -> String {
        let shown = self.does(json!({ "do": "join", "name": name }));
        shown["code"].as_str().unwrap_or_else(|| panic!("no code shown: {shown}")).to_string()
    }

    /// The person types a new device's code
    pub fn approve(&mut self, code: &str) -> Result<(), String> {
        self.ask(json!({ "do": "approve", "code": code })).map(drop)
    }

    /// The new device's screen moves on by itself
    pub fn signed_in(&mut self) {
        let name = self.name.clone();
        crate::until(&format!("the {name} signed in"), Duration::from_secs(60), || {
            (self.ask(json!({ "do": "poll" })).ok()?["done"] == true).then_some(())
        });
    }

    /// The person closes the app and opens it again until it has heard where
    /// the boxes answer. A new member's first openings can be before the
    /// storage service knows them, and the app then asks again only an hour
    /// later, or at its next opening
    pub fn reaches_boxes(&mut self) {
        let began = std::time::Instant::now();
        loop {
            let from = self.said().len();
            self.reopen();
            // the opening's own look at the boxes, behind Home
            crate::until(&format!("the {} synced after its unlock", self.name), Duration::from_secs(20), || {
                self.said()[from..].contains("unlock, behind Home").then_some(())
            });
            if !self.said()[from..].contains("the reach book, not") {
                return;
            }
            assert!(began.elapsed() < Duration::from_secs(150), "not within 150 s: the {} hears where the boxes answer", self.name);
            // an opening spends the minute's 20 relay requests: another
            // before the minute is over is only refused
            std::thread::sleep(Duration::from_secs(62));
        }
    }

    /// What the app has written to its log
    fn said(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }

    /// The app opened and unlocked, if it is shut
    pub fn open(&mut self) {
        if self.running.is_none() {
            self.reopen();
        }
    }

    /// The app closed and opened again, and unlocked
    pub fn reopen(&mut self) {
        if self.running.is_some() {
            self.quit();
        }
        self.start();
        self.does(json!({ "do": "unlock" }));
    }

    pub fn quit(&mut self) {
        self.does(json!({ "do": "quit" }));
        if let Some(mut r) = self.running.take() {
            let _ = r.child.wait();
        }
    }
}

impl Drop for Person {
    fn drop(&mut self) {
        if let Some(mut r) = self.running.take() {
            let _ = r.child.kill();
            let _ = r.child.wait();
        }
    }
}

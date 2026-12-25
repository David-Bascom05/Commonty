//! A stand-in app for the browser extension's tests (tests/extension/fill.mjs):
//! made-up logins behind the app's real door and its real rule for which
//! login fits a site. `passwords_stand_in <socket> <commonty-cli>`; "lock",
//! "unlock", "allow", "deny", "wait", "close" and "open" on its input, what a person
//! would see on its output. No account, no key, no real login
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Request, Risk, PASSWORDS_CLOSED};
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_passwords::fit::{self, Site};
use commonty_passwords::rush::{self, Many, Rush};
use serde_json::{json, Value};
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::time::Instant;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

struct StandIn {
    unlocked: AtomicBool,
    epoch: AtomicU64,
    allow: AtomicBool,
    wait: AtomicBool,
    open: AtomicBool,
    items: Vec<Value>,
    rush: Mutex<Rush>,
}

impl Backend for StandIn {
    fn session(&self) -> Option<u64> {
        self.unlocked.load(SeqCst).then(|| self.epoch.load(SeqCst))
    }
    fn show_unlock(&self) {
        println!("unlock window");
    }
    fn ask(&self, q: &Question) -> bool {
        println!("asked {}", json!({ "path": q.program().path, "words": q.words() }));
        if self.wait.load(SeqCst) {
            println!("waiting");
            while self.wait.load(SeqCst) {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
        }
        self.allow.load(SeqCst)
    }
    fn serve(&self, req: Request, _: Option<&Path>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        if req == Request::PasswordsOpen {
            println!("passwords window");
            return Ok(Reply::Json(Value::Null));
        }
        if !self.open.load(SeqCst) {
            return Err(PASSWORDS_CLOSED.into());
        }
        // the app's own way: its counts, its questions, its rule for a site
        let action = match req {
            Request::PasswordsFits { origin } => json!({ "do": "fits", "origin": origin }),
            Request::PasswordsFill { origin, id, near } => json!({ "do": "fill", "origin": origin, "id": id, "near": near }),
            _ => return Err("not in this stand-in".into()),
        };
        println!("{}", ["do", "origin", "id"].iter().filter_map(|k| action[k].as_str()).collect::<Vec<_>>().join(" "));
        commonty_agent::browser::asking(&action, &mut |a| self.screen(a), confirm).map(Reply::Json)
    }
}

impl StandIn {
    fn screen(&self, a: &Value) -> Result<Value, String> {
        let page = Site::origin(a["origin"].as_str().unwrap_or_default()).ok_or("not a site")?;
        let (id, now) = (a["id"].as_str().unwrap_or_default(), Instant::now());
        let mut asked = self.rush.lock().map_err(|_| "broken")?;
        match a["do"].as_str() {
            Some("fits") => match asked.site(now, &page.host) {
                Err(h) => rush::say(h),
                Ok(()) => Ok(json!({ "logins": fit::list(self.items.iter(), &page) })),
            },
            Some("fill") => {
                let r = self.items.iter().find(|r| r["id"] == id).ok_or("no such login")?;
                let sure = a["near"] == true;
                fit::may(r, &page, sure)?;
                if let Err(h) = asked.login(now, id) {
                    return rush::say(h);
                }
                let proved = asked.take(now, id, &page.host);
                if fit::asks(r) && !proved {
                    return Ok(json!({ "ask": { "what": "pin", "name": r["name"], "site": page.host } }));
                }
                fit::values(r, &page, sure, proved)
            }
            _ => {
                let yes = a["yes"] == true;
                match a["what"].as_str() {
                    Some("sites") => asked.answered(now, Many::Sites, yes),
                    Some("logins") => asked.answered(now, Many::Logins, yes),
                    _ if yes => asked.given(now, id, &page.host),
                    _ => {}
                }
                Ok(Value::Null)
            }
        }
    }
}

fn login(id: &str, name: &str, user: &str, uri: &str) -> Value {
    json!({ "id": id, "type": 1, "name": name, "deletedDate": null, "login": { "username": user, "password": format!("made-up-{id}"), "uris": [{ "uri": uri }] } })
}

fn main() -> io::Result<()> {
    let args: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    let [socket, command] = &args[..] else { return Err(io::Error::other("passwords_stand_in <socket> <commonty-cli>")) };
    peer::init_known(Known::system().with([command.clone()]));
    let mut safe = login("safe", "Safe", "sam", "https://safe.test");
    safe["reprompt"] = 1.into();
    let b = Arc::new(StandIn {
        unlocked: AtomicBool::new(false),
        epoch: AtomicU64::new(1),
        allow: AtomicBool::new(true),
        wait: AtomicBool::new(false),
        open: AtomicBool::new(true),
        rush: Mutex::default(),
        items: vec![
            login("ana", "Library, Ana", "ana.moreno", "https://library.test"),
            login("family", "Library, family", "family@moreno.test", "https://www.library.test/login"),
            login("bank", "Bank", "4471", "https://bank.test"),
            login("plain", "Plain", "pia", "http://plain.test"),
            safe,
        ],
    });
    let server = Server::start(b.clone(), Listener::bind(socket)?, &socket.with_extension("tmp"));
    println!("ready");
    for line in io::stdin().lock().lines() {
        match line?.as_str() {
            "lock" => {
                b.unlocked.store(false, SeqCst);
                server.locked();
            }
            "unlock" => {
                b.epoch.fetch_add(1, SeqCst);
                b.unlocked.store(true, SeqCst);
            }
            "allow" => {
                b.allow.store(true, SeqCst);
                b.wait.store(false, SeqCst);
            }
            // a person who takes their time: until "allow"
            "wait" => b.wait.store(true, SeqCst),
            "deny" => b.allow.store(false, SeqCst),
            "open" => b.open.store(true, SeqCst),
            "close" => b.open.store(false, SeqCst),
            _ => break,
        }
        println!("done");
    }
    server.stop();
    Ok(())
}

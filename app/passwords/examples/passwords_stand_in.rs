//! A stand-in app for the browser extension's tests (tests/extension/fill.mjs):
//! made-up logins behind the app's real door and its real rule for which
//! login fits a site. `passwords_stand_in <socket> <commonty-cli>`; "lock",
//! "unlock", "allow", "deny", "close" and "open" on its input, what a person
//! would see on its output. No account, no key, no real login
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Request, Risk, PASSWORDS_CLOSED};
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_passwords::fit::{self, Site};
use serde_json::{json, Value};
use std::io::{self, BufRead};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

struct StandIn {
    unlocked: AtomicBool,
    epoch: AtomicU64,
    allow: AtomicBool,
    open: AtomicBool,
    items: Mutex<Vec<Value>>,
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
        self.allow.load(SeqCst)
    }
    fn serve(&self, req: Request, _: Option<&Path>, _: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Reply, String> {
        if req == Request::PasswordsOpen {
            println!("passwords window");
            return Ok(Reply::Json(Value::Null));
        }
        if !self.open.load(SeqCst) {
            return Err(PASSWORDS_CLOSED.into());
        }
        let mut items = self.items.lock().map_err(|_| "broken")?;
        match req {
            Request::PasswordsFits { origin } => {
                println!("fits {origin}");
                let page = Site::origin(&origin).ok_or("not a site")?;
                Ok(Reply::Json(json!({ "logins": fit::list(items.iter(), &page) })))
            }
            Request::PasswordsFill { origin, id, near } => {
                println!("fill {origin} {id}");
                let page = Site::origin(&origin).ok_or("not a site")?;
                let r = items.iter().find(|r| r["id"] == id.as_str()).ok_or("no such login")?;
                fit::values(r, &page, near).map(Reply::Json)
            }
            Request::PasswordsCode { origin, id, near } => {
                println!("code {origin} {id}");
                let page = Site::origin(&origin).ok_or("not a site")?;
                let r = items.iter().find(|r| r["id"] == id.as_str()).ok_or("no such login")?;
                fit::code(r, &page, near, 59).map(Reply::Json)
            }
            Request::PasswordsMake { length, symbols } => {
                println!("make {length} {symbols}");
                Ok(Reply::Json(json!({ "password": commonty_passwords::made::password(length as usize, symbols) })))
            }
            Request::PasswordsKnown { origin, user, password } => {
                println!("known {origin} {user}");
                let page = Site::origin(&origin).ok_or("not a site")?;
                Ok(Reply::Json(fit::known(items.iter(), &page, &user, &password)))
            }
            Request::PasswordsKeep { origin, user, password, name, id } => {
                println!("keep {origin} {user} {password} {name:?} {id:?}");
                let page = Site::origin(&origin).ok_or("not a site")?;
                match id {
                    Some(id) => {
                        let r = items.iter_mut().find(|r| r["id"] == id.as_str()).ok_or("no such login")?;
                        *r = fit::changed(r, &page, &user, &password, "now")?;
                    }
                    None => {
                        let mut r = fit::fresh(&page, &name, &user, &password);
                        r["id"] = format!("new{}", items.len()).into();
                        items.push(r);
                    }
                }
                Ok(Reply::Json(Value::Null))
            }
            _ => Err("not in this stand-in".into()),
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
    // the standard's own example secret (RFC 6238), whose code at 59 s is 287082
    let mut ana = login("ana", "Library, Ana", "ana.moreno", "https://library.test");
    ana["login"]["totp"] = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    let b = Arc::new(StandIn {
        unlocked: AtomicBool::new(false),
        epoch: AtomicU64::new(1),
        allow: AtomicBool::new(true),
        open: AtomicBool::new(true),
        items: Mutex::new(vec![
            ana,
            login("family", "Library, family", "family@moreno.test", "https://www.library.test/login"),
            login("bank", "Bank", "4471", "https://bank.test"),
        ]),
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
            "allow" => b.allow.store(true, SeqCst),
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

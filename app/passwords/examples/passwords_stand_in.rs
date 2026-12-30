//! A stand-in app for the browser extension's tests (tests/extension/fill.mjs):
//! made-up logins behind the app's real door and its real rule for which
//! login fits a site. `passwords_stand_in <socket> <commonty-cli>`; "lock",
//! "unlock", "codes gone" (those added), "allow", "deny", "wait", "close", "open" and "behind" (a desktop that
//! lets only the window in front copy) on its input, what a person
//! would see on its output. No account, no key, no real login
use commonty_agent::ipc::Listener;
use commonty_agent::peer::{self, Known};
use commonty_agent::proto::{Request, Risk, COPY_IN_FRONT, PASSWORDS_CLOSED};
use commonty_agent::server::{Backend, Question, Reply, Server};
use commonty_passwords::fit::{self, Site};
use commonty_passwords::details;
use commonty_passwords::passkey;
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
    behind: AtomicBool,
    items: Mutex<Vec<Value>>,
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
        let mut copy = None;
        let action = match req {
            Request::PasswordsFits { origin } => json!({ "do": "fits", "origin": origin }),
            Request::PasswordsFolders { origin } => json!({ "do": "folders", "origin": origin }),
            Request::PasswordsFind { text, origin } => json!({ "do": "find", "text": text, "origin": origin }),
            Request::PasswordsFill { origin, id, near } => json!({ "do": "fill", "origin": origin, "id": id, "near": near }),
            Request::PasswordsCode { origin, id, near } => json!({ "do": "code", "origin": origin, "id": id, "near": near }),
            Request::PasswordsElsewhere { origin, password } => json!({ "do": "elsewhere", "origin": origin, "password": password }),
            Request::PasswordsKnown { origin, user, password } => json!({ "do": "known", "origin": origin, "user": user, "password": password }),
            Request::PasswordsKeep { origin, user, password, name, id, folder } => json!({ "do": "keep", "origin": origin, "user": user, "password": password, "name": name, "id": id, "folder": folder }),
            Request::PasswordsDetails { origin, kind } => json!({ "do": "details", "origin": origin, "kind": kind }),
            Request::PasswordsDetail { origin, id, parts, inside } => json!({ "do": "detail", "inside": inside, "origin": origin, "id": id, "parts": parts }),
            Request::PasswordsPasskeys { origin, rp, allow } => json!({ "do": "passkeys", "origin": origin, "rp": rp, "allow": allow }),
            Request::PasswordsNewPasskey { origin, rp, user, have } => json!({ "do": "newPasskey", "origin": origin, "rp": rp, "user": user, "have": have }),
            Request::PasswordsMakePasskey { origin, rp, user, display, handle, have, challenge, id, verify } => json!({ "do": "makePasskey", "origin": origin, "rp": rp, "user": user, "display": display, "handle": handle,
                "have": have, "challenge": challenge, "id": id, "verify": verify }),
            Request::PasswordsPasskey { origin, rp, allow, challenge, id, passkey, verify } => json!({ "do": "passkey", "origin": origin, "rp": rp, "allow": allow, "challenge": challenge, "id": id, "passkey": passkey, "verify": verify }),
            // as the app's own (app/tauri/src/agent.rs)
            Request::PasswordsCopy { origin, id, what } => {
                copy = Some(what.word().1);
                json!({ "do": what.word().0, "origin": origin, "id": id, "near": true })
            }
            Request::PasswordsPicture { origin, id, wide, high, dots, keep } => json!({ "do": "picture", "origin": origin, "id": id, "wide": wide, "high": high, "dots": dots, "keep": keep }),
            Request::PasswordsMore { origin, id } => json!({ "do": "more", "origin": origin, "id": id }),
            Request::PasswordsCopyField { origin, id, at } => {
                copy = Some("value");
                json!({ "do": "field", "origin": origin, "id": id, "at": at })
            }
            // nothing of the vault, and nothing to ask
            Request::PasswordsMake { length, symbols, digits, words } => {
                println!("make {length} {symbols} {digits} {}", words.unwrap_or(0));
                let password = match words {
                    Some(n) => commonty_passwords::made::words(n as usize, digits),
                    None => commonty_passwords::made::password(length as usize, digits, symbols),
                };
                return Ok(Reply::Json(json!({ "password": password, "words": true })));
            }
            Request::PasswordsUsed { password, copy } => {
                println!("used {password}");
                if copy {
                    self.copied(&password)?;
                }
                return Ok(Reply::Json(Value::Null));
            }
            _ => return Err("not in this stand-in".into()),
        };
        let said = |k: &str| action[k].as_str().map(str::to_string);
        match action["do"].as_str() {
            Some("known") => println!("known {} {}", said("origin").unwrap_or_default(), said("user").unwrap_or_default()),
            Some("keep") => println!("keep {} {} {} {:?} {:?}", said("origin").unwrap_or_default(), said("user").unwrap_or_default(), said("password").unwrap_or_default(), said("name").unwrap_or_default(), said("id")),
            _ => println!("{}", ["do", "origin", "id", "text"].iter().filter_map(|k| said(k)).collect::<Vec<_>>().join(" ")),
        }
        let v = commonty_agent::browser::asking(&action, &mut |a| self.screen(a), confirm)?;
        if let Some(what) = copy {
            self.copied(v[what].as_str().ok_or("nothing to copy")?)?;
            return Ok(Reply::Json(Value::Null));
        }
        Ok(Reply::Json(v))
    }
}

fn folders() -> Value {
    json!([{ "id": "f1", "name": "Family" }, { "id": "f2", "name": "House" }])
}

impl StandIn {
    // the clipboard is this program's output
    fn copied(&self, text: &str) -> Result<(), String> {
        if self.behind.load(SeqCst) {
            return Err(COPY_IN_FRONT.into());
        }
        println!("copied {text}");
        Ok(())
    }
    fn screen(&self, a: &Value) -> Result<Value, String> {
        let page = a["origin"].as_str().map(|s| Site::origin(s).ok_or("not a site")).transpose()?;
        let (id, now) = (a["id"].as_str().unwrap_or_default(), Instant::now());
        let mut items = self.items.lock().map_err(|_| "broken")?;
        let mut asked = self.rush.lock().map_err(|_| "broken")?;
        if a["do"] == "find" {
            if let Some(h) = page.as_ref().and_then(|p| asked.site(now, &p.host).err()) {
                return rush::say(h);
            }
            let logins = fit::find(items.iter(), page.as_ref(), a["text"].as_str().unwrap_or_default());
            return asked.found(now, fit::others(&logins)).map_or_else(rush::say, |()| Ok(json!({ "logins": logins })));
        }
        if a["what"] == "found" {
            asked.answered(now, Many::Found, a["yes"] == true);
            return Ok(Value::Null);
        }
        let page = page.ok_or("not a site")?;
        match a["do"].as_str() {
            Some("fits") => match asked.site(now, &page.host) {
                Err(h) => rush::say(h),
                Ok(()) => Ok(json!({ "logins": fit::list(items.iter(), &page) })),
            },
            Some("picture") => {
                let at = items.iter().position(|r| r["id"] == id).ok_or("no such login")?;
                let Some(set_up) = commonty_passwords::codes::SetUp::seen(a["wide"].as_u64().unwrap_or(0), a["high"].as_u64().unwrap_or(0), a["dots"].as_str().unwrap_or_default()) else { return Ok(json!({ "read": false })) };
                let with = fit::with_codes(&items[at], &page, &set_up.keep)?;
                if a["keep"] != true {
                    return Ok(json!({ "read": true, "site": set_up.site, "account": set_up.account }));
                }
                println!("codes kept {}", set_up.keep.as_str());
                items[at] = with;
                Ok(json!({ "id": id }))
            }
            Some(what @ ("more" | "field")) => {
                let r = items.iter().find(|r| r["id"] == id).ok_or("no such login")?;
                let v = match what {
                    "more" => fit::more(r, &page)?,
                    _ => fit::own_field(r, &page, a["at"].as_u64().ok_or("which field")? as usize)?,
                };
                asked.login(now, id).map_or_else(rush::say, |()| Ok(v))
            }
            Some(what @ ("fill" | "code")) => {
                let r = items.iter().find(|r| r["id"] == id).ok_or("no such login")?;
                let sure = a["near"] == true;
                match what {
                    "code" => fit::has_code(r, &page, sure)?,
                    _ => fit::may(r, &page, sure)?,
                }
                if let Err(h) = asked.login(now, id) {
                    return rush::say(h);
                }
                let proved = asked.take(now, id, &page.host, what);
                if fit::asks(r) && !proved {
                    return Ok(json!({ "ask": { "what": "pin", "name": r["name"], "site": page.host } }));
                }
                match what {
                    "code" => fit::code(r, &page, sure, proved, 59),
                    _ => fit::values(r, &page, sure, proved),
                }
            }
            Some("details") => {
                let kind = details::Kind::read(a["kind"].as_str().unwrap_or_default()).ok_or("no such kind")?;
                asked.site(now, &page.host).map_or_else(rush::say, |()| Ok(json!({ "details": details::list(items.iter(), &page, kind) })))
            }
            Some("detail") => {
                let r = items.iter().find(|r| r["id"] == id).ok_or("no such entry")?;
                let form = details::Form::read(a)?;
                let question = details::question(r, &form)?;
                if let Err(h) = asked.login(now, id) {
                    return rush::say(h);
                }
                if !asked.take(now, id, &form.once(), "detail") {
                    form.hosts().try_for_each(|h| asked.may_ask(now, h))?;
                    return Ok(question);
                }
                let v = details::values(r, &form.parts.iter().map(String::as_str).collect::<Vec<_>>())?;
                println!("gave {} {}", page.host, v.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>().join(",")).unwrap_or_default());
                Ok(v)
            }
            Some(what @ ("newPasskey" | "makePasskey")) => {
                let word = |k: &str| a[k].as_str().unwrap_or_default();
                let have = passkey::ids(&a["have"]);
                let want = passkey::Wanted { site: &page, rp: word("rp"), challenge: word("challenge"), handle: word("handle"), user: word("user"), display: word("display"), have: &have };
                if let Err(h) = asked.site(now, &page.host) {
                    return rush::say(h);
                }
                let into = passkey::place(items.iter(), &want)?.cloned();
                if what == "newPasskey" {
                    return Ok(json!({ "into": into.map(|r| json!({ "id": r["id"], "name": r["name"], "asks": fit::asks(&r) })) }));
                }
                let into = into.unwrap_or_else(|| fit::fresh(&page, "", want.user, ""));
                let proved = asked.take(now, id, &passkey::once("newPasskey", &page.host, want.challenge), what);
                if (a["verify"] == true || fit::asks(&into)) && !proved {
                    return Ok(json!({ "ask": { "what": "newPasskey", "name": into["name"], "site": want.rp } }));
                }
                let (mut r, answer) = passkey::make(into, &want, proved, "2026-12-26T00:00:00.000Z")?;
                match items.iter().position(|x| x["id"] == id) {
                    Some(at) => items[at] = r,
                    None => {
                        r["id"] = format!("new{}", items.len()).into();
                        items.push(r);
                    }
                }
                println!("made a passkey {} {id}", want.rp);
                Ok(answer)
            }
            Some(what @ ("passkeys" | "passkey")) => {
                let (allow, challenge) = (passkey::ids(&a["allow"]), a["challenge"].as_str().unwrap_or_default());
                let want = passkey::Asked { site: &page, rp: a["rp"].as_str().unwrap_or_default(), challenge, allow: &allow };
                if what == "passkeys" {
                    return asked.site(now, &page.host).map_or_else(rush::say, |()| Ok(json!({ "logins": passkey::list(items.iter(), &want) })));
                }
                let r = items.iter().find(|r| r["id"] == id).ok_or("no such login")?;
                if let Err(h) = asked.login(now, id) {
                    return rush::say(h);
                }
                let proved = asked.take(now, id, &passkey::once("passkey", &page.host, challenge), what);
                if (a["verify"] == true || fit::asks(r)) && !proved {
                    return Ok(json!({ "ask": { "what": "passkey", "name": r["name"], "site": page.host } }));
                }
                let v = passkey::sign(r, a["passkey"].as_str().unwrap_or_default(), &want, proved)?.0;
                println!("signed {}", page.host);
                Ok(v)
            }
            Some("elsewhere") => match asked.site(now, &page.host).and_then(|()| asked.paste(now)) {
                Err(h) => rush::say(h),
                Ok(()) => Ok(json!({ "of": fit::elsewhere(items.iter(), &page, a["password"].as_str().unwrap_or_default()) })),
            },
            Some("folders") => match asked.site(now, &page.host) {
                Err(h) => rush::say(h),
                Ok(()) => Ok(json!({ "folders": folders() })),
            },
            Some("known") => match asked.site(now, &page.host).and_then(|()| asked.compare(now, &page.host)) {
                Err(h) => rush::say(h),
                Ok(()) => {
                    println!("compared");
                    let mut v = fit::known(items.iter(), &page, a["user"].as_str().unwrap_or_default(), a["password"].as_str().unwrap_or_default());
                    if v["state"] == "new" {
                        v["folders"] = folders();
                    }
                    Ok(v)
                }
            },
            Some("keep") => {
                let (user, password) = (a["user"].as_str().unwrap_or_default(), a["password"].as_str().unwrap_or_default());
                match a["id"].as_str() {
                    Some(id) => {
                        let r = items.iter_mut().find(|r| r["id"] == id).ok_or("no such login")?;
                        *r = fit::changed(r, &page, user, password, "now")?;
                    }
                    None => {
                        let mut r = fit::fresh(&page, a["name"].as_str().unwrap_or_default(), user, password);
                        r["id"] = format!("new{}", items.len()).into();
                        r["folderId"] = a["folder"].clone();
                        println!("in folder {}", a["folder"]);
                        items.push(r);
                    }
                }
                Ok(Value::Null)
            }
            _ => {
                let yes = a["yes"] == true;
                match a["what"].as_str() {
                    Some("sites") => asked.answered(now, Many::Sites, yes),
                    Some("logins") => asked.answered(now, Many::Logins, yes),
                    Some("details") if yes => asked.given(now, id, &details::Form::read(a)?.once()),
                    Some("details") => details::Form::read(a)?.hosts().for_each(|h| asked.refuse(now, h)),
                    _ if yes => {
                        let at = a["challenge"].as_str().map_or(page.host.clone(), |c| passkey::once(a["what"].as_str().unwrap_or_default(), &page.host, c));
                        asked.given(now, id, &at);
                    }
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
    // the standard's own example secret (RFC 6238), whose code at 59 s is 287082
    let mut ana = login("ana", "Library, Ana", "ana.moreno", "https://library.test");
    ana["login"]["totp"] = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    ana["notes"] = "Card at the desk\n<b>second floor</b>".into();
    ana["fields"] = json!([{ "name": "Member", "value": "L-2041", "type": 0 }, { "name": "Desk PIN", "value": "made-up-desk", "type": 1 }, { "name": "Empty", "value": "", "type": 0 }]);
    let mut safe = login("safe", "Safe", "sam", "https://safe.test");
    safe["reprompt"] = 1.into();
    safe["notes"] = "made-up-note".into();
    safe["login"]["totp"] = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    let mut slow = login("slow", "Slow", "sol", "https://slow.test/slow");
    slow["login"]["totp"] = "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".into();
    // the test's own made-up key (fill.mjs), as an import keeps one
    let key = |id: &str, n: u8, user: &str| json!([{ "credentialId": id, "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256", "keyValue": std::env::var("PASSKEY").unwrap_or_default(),
        "rpId": "library.test", "userHandle": format!("dXNlc{n}"), "userName": user, "counter": "0", "discoverable": "true" }]);
    ana["login"]["fido2Credentials"] = key("0f0e0d0c-0b0a-4908-8706-050403020100", 0, "ana@library.test");
    let mut family = login("family", "Library, family", "family@moreno.test", "https://www.library.test/login");
    family["login"]["fido2Credentials"] = key("1f0e0d0c-0b0a-4908-8706-050403020101", 1, "family");
    let b = Arc::new(StandIn {
        unlocked: AtomicBool::new(false),
        epoch: AtomicU64::new(1),
        allow: AtomicBool::new(true),
        wait: AtomicBool::new(false),
        open: AtomicBool::new(true),
        behind: AtomicBool::new(false),
        rush: Mutex::default(),
        items: Mutex::new(vec![
            ana,
            family,
            login("bank", "Bank", "4471", "https://bank.test"),
            login("plain", "Plain", "pia", "http://plain.test"),
            // made up: the card networks' own number for tests
            json!({ "id": "visa", "type": 3, "name": "Everyday", "favorite": true, "deletedDate": null, "card": { "cardholderName": "Ana Moreno", "number": "4111 1111 1111 1111", "expMonth": "8", "expYear": "2030", "code": "123" } }),
            json!({ "id": "master", "type": 3, "name": "Business", "reprompt": 1, "deletedDate": null, "card": { "cardholderName": "Ana Moreno", "number": "5555555555554444", "expMonth": "11", "expYear": "2031", "code": "456" } }),
            json!({ "id": "home", "type": 4, "name": "Home", "deletedDate": null, "identity": { "firstName": "Ana", "lastName": "Moreno", "address1": "Calle Mayor 1", "address2": "3 B", "postalCode": "28013", "city": "Madrid", "country": "Spain", "phone": "+34 600 000 000", "email": "ana@library.test", "ssn": "made-up-ssn" } }),
            safe,
            slow,
            login("moved", "Moved", "mo", "https://moved.test/away"),
        ]),
    });
    let server = Server::start(b.clone(), Listener::bind(socket)?, &socket.with_extension("tmp"));
    println!("ready");
    for line in io::stdin().lock().lines() {
        match line?.as_str() {
            "codes gone" => {
                if let Ok(mut items) = b.items.lock() {
                    items.iter_mut().filter(|r| r["id"] == "family").for_each(|r| r["login"]["totp"] = Value::Null);
                }
            }
            "lock" => {
                b.unlocked.store(false, SeqCst);
                server.locked();
            }
            "unlock" => {
                b.epoch.fetch_add(1, SeqCst);
                // counted from each opening, as in the app
                if let Ok(mut r) = b.rush.lock() {
                    *r = Rush::default();
                }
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
            "behind" => b.behind.store(true, SeqCst),
            "in front" => b.behind.store(false, SeqCst),
            _ => break,
        }
        println!("done");
    }
    server.stop();
    Ok(())
}

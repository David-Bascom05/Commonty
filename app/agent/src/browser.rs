//! The browser's side of the door (docs/design/extension.md, Where the keys
//! are): a browser starts `commonty-cli` as the native messaging host of
//! Commonty's own extension, which carries one message at a time to the
//! app and keeps nothing. Only the passwords requests pass
use crate::client::{self, Client};
use crate::proto::{self, Risk, Service};
use crate::server::LOCKED;
use serde_json::{json, Value};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The host's name, as the extension asks for it
pub const HOST: &str = "org.commonty.passwords";
/// The extension as Chromium's browsers name it: its key in
/// app/extension/manifest.json, hashed
pub const CHROMIUM_ID: &str = "hgcggejpbllobejdfkcnmkbdlcneoaik";
/// The most one message from the browser may be: ours are a few hundred bytes
const MOST: usize = 64 << 10;

/// Whether a browser started this command for Commonty's extension, by what
/// browsers hand a host: Chromium's the extension's origin. Some(false):
/// for another extension
pub fn asked(args: &[String]) -> Option<bool> {
    let first = args.first()?;
    let id = first.strip_prefix("chrome-extension://")?;
    Some(id.trim_end_matches('/') == CHROMIUM_ID)
}

/// One request of the extension's carried out in the app: `serve` answers it,
/// or says what the person is asked first (`ask`, commonty_passwords::rush);
/// asked, it hears the answer and the request comes again
pub fn asking(action: &Value, serve: &mut dyn FnMut(&Value) -> Result<Value, String>, confirm: &mut dyn FnMut(Risk) -> Result<bool, String>) -> Result<Value, String> {
    // too many logins, then the PIN of one: no request has more to ask
    for _ in 0..3 {
        let v = serve(action)?;
        let ask = &v["ask"];
        if ask.is_null() {
            return Ok(v);
        }
        let word = |k: &str| ask[k].as_str().unwrap_or_default().chars().filter(|c| !c.is_control() && !proto::hidden(*c)).take(80).collect::<String>();
        // of a site's name every letter is shown: its end says whose it is. In
        // ASCII, as browsers hand it, so another script's is `xn--…`
        let site = || proto::site_name(ask["site"].as_str().unwrap_or_default()).ok_or("not a site");
        let most = ask["most"].as_u64().unwrap_or(0);
        let risk = match ask["what"].as_str() {
            Some("sites") => Risk::ManySites { most },
            Some("logins") => Risk::ManyLogins { most },
            Some("found") => Risk::ManyFound { most },
            Some("details") => Risk::GiveDetails { name: word("name"), site: site()?, card: ask["card"] == true, pin: ask["pin"] == true,
                inside: ask["inside"].as_str().map(|s| proto::site_name(s).ok_or("not a site")).transpose()?,
                gives: ask["gives"].as_array().into_iter().flatten().filter_map(Value::as_str).filter(|g| !g.is_empty() && g.len() <= 20 && g.bytes().all(|b| b.is_ascii_lowercase() || b" -".contains(&b))).map(String::from).collect() },
            Some("passkey") => Risk::PinPasskey { login: word("name"), site: site()? },
            Some("newPasskey") => Risk::PinNewPasskey { login: word("name"), site: site()? },
            Some("pin") => Risk::PinLogin { login: word("name"), site: site()? },
            _ => return Err("not a question".into()),
        };
        let yes = confirm(risk)?;
        let mut answered = json!({ "do": "answered", "what": ask["what"], "yes": yes, "origin": action["origin"], "id": action["id"] });
        // a passkey's PIN is for that one request
        if !action["challenge"].is_null() {
            answered["challenge"] = action["challenge"].clone();
        }
        // a card's yes for the parts that were named
        if !action["parts"].is_null() {
            answered["parts"] = action["parts"].clone();
            answered["inside"] = action["inside"].clone();
        }
        serve(&answered)?;
        if !yes {
            return Err("not done: you said no in the Commonty app".into());
        }
    }
    Err("asked too often".into())
}

fn message(r: &mut dyn Read) -> Option<Value> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n).ok()?;
    let n = u32::from_ne_bytes(n) as usize;
    if n > MOST {
        return None;
    }
    let mut b = vec![0u8; n];
    r.read_exact(&mut b).ok()?;
    serde_json::from_slice(&b).ok()
}

/// The browser's messages answered until it closes its end: `{n, person,
/// ask}` with `ask` one of the passwords requests, and `person` when someone
/// pressed (the app then comes forward to be unlocked)
pub fn host(r: &mut dyn Read, w: &mut dyn Write, address: &Path) -> io::Result<()> {
    let mut client: Option<Client> = None;
    while let Some(m) = message(r) {
        let done = proto::parse(m["ask"].to_string().as_bytes()).and_then(|req| {
            if req.service() != Service::Passwords {
                return Err(proto::IN_THE_APP.to_string());
            }
            // a connection the app ended (it locked, or started again) is
            // made again; an answer, a no too, is an answer
            if let Some(c) = client.as_mut() {
                match c.call(&req) {
                    Err(_) if c.ended() => client = None,
                    v => return v,
                }
            }
            let (mut c, _) = Client::connect_at(address, Service::Passwords, m["person"] == true)?;
            let v = c.call(&req);
            client = Some(c);
            v
        });
        let v = match done {
            Ok(v) => json!({ "n": m["n"], "ok": v }),
            // what the extension draws differently, by a word of its own
            Err(e) => {
                let why = if e == LOCKED { "locked" } else if e == client::NOT_RUNNING { "away" } else if e == proto::PASSWORDS_CLOSED { "closed" } else if e == proto::COPY_IN_FRONT { "front" } else { "no" };
                json!({ "n": m["n"], "error": e, "why": why })
            }
        };
        let b = serde_json::to_vec(&v)?;
        w.write_all(&(b.len() as u32).to_ne_bytes())?;
        w.write_all(&b)?;
        w.flush()?;
    }
    Ok(())
}

// where each Chromium browser reads a user's hosts, under a folder that is
// there only if the browser is
#[cfg(target_os = "linux")]
const PLACES: &[&str] = &[".config/google-chrome", ".config/chromium", ".config/microsoft-edge", ".config/BraveSoftware/Brave-Browser"];
#[cfg(target_os = "macos")]
const PLACES: &[&str] = &[
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/BraveSoftware/Brave-Browser",
];
// Windows' browsers read the registry, and may start a host through a shell:
// not until that is tried there
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const PLACES: &[&str] = &[];

fn files(home: &Path) -> impl Iterator<Item = PathBuf> + '_ {
    PLACES.iter().map(|p| home.join(p)).filter(|p| p.is_dir()).map(|p| p.join("NativeMessagingHosts").join(format!("{HOST}.json")))
}

/// Told to every browser this user has: `command`, the app's own on PATH,
/// is the host of our extension alone. How many browsers were told
pub fn tell(home: &Path, command: &Path) -> io::Result<usize> {
    let text = serde_json::to_vec_pretty(&json!({
        "name": HOST, "description": "Commonty Passwords", "path": command, "type": "stdio",
        "allowed_origins": [format!("chrome-extension://{CHROMIUM_ID}/")],
    }))?;
    let mut n = 0;
    for f in files(home) {
        let dir = f.parent().ok_or_else(|| io::Error::other("no folder"))?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{HOST}.new"));
        std::fs::write(&tmp, &text)?;
        std::fs::rename(&tmp, &f)?;
        n += 1;
    }
    Ok(n)
}

/// The same taken away
pub fn untell(home: &Path) {
    for f in files(home) {
        let _ = std::fs::remove_file(f);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_our_extension_is_answered() {
        let a = |s: &str| asked(&[s.to_string()]);
        assert_eq!(a(&format!("chrome-extension://{CHROMIUM_ID}/")), Some(true));
        assert_eq!(a(&format!("chrome-extension://{}/", "a".repeat(32))), Some(false));
        assert_eq!(a("files"), None);
        assert_eq!(asked(&[]), None);
    }

    #[test]
    fn what_is_held_back_is_asked_and_then_asked_for_again() {
        let fill = json!({ "do": "fill", "origin": "https://bank.example", "id": "a" });
        for yes in [true, false] {
            let (mut heard, mut asked) = (Vec::new(), Vec::new());
            let r = asking(&fill, &mut |a| {
                heard.push(a.clone());
                Ok(if heard.len() == 1 { json!({ "ask": { "what": "pin", "name": "Bank\u{202e}\n", "site": "bank.example" } }) } else { json!({ "password": "p" }) })
            }, &mut |risk| {
                asked.push(risk);
                Ok(yes)
            });
            assert_eq!(asked, [Risk::PinLogin { login: "Bank".into(), site: "bank.example".into() }]);
            assert_eq!(heard[1], json!({ "do": "answered", "what": "pin", "yes": yes, "origin": "https://bank.example", "id": "a" }));
            assert_eq!((r.is_ok(), heard.len()), (yes, if yes { 3 } else { 2 }));
        }
        // a card: always asked, with the PIN only for one that asks for it
        for pin in [true, false] {
            let mut n = 0;
            let give = json!({ "do": "detail", "origin": "https://shop.example", "id": "c", "parts": ["cardNumber"] });
            let r = asking(&give, &mut |_| {
                n += 1;
                Ok(if n == 1 { json!({ "ask": { "what": "details", "name": "Visa", "site": "shop.example", "card": true, "pin": pin, "gives": ["number", "expiry date", "security code"] } }) } else { json!({}) })
            }, &mut |risk| {
                assert_eq!((risk.always(), risk.proof(), risk.words()), (true, pin, "give shop.example your card \u{201c}Visa\u{201d}: number, expiry date and security code".into()));
                Ok(true)
            });
            assert!(r.is_ok());
        }
        // a passkey's: for the request it was given for
        let (sign, mut heard) = (json!({ "do": "passkey", "origin": "https://bank.example", "id": "a", "challenge": "c1" }), Vec::new());
        let r = asking(&sign, &mut |a| {
            heard.push(a.clone());
            Ok(if heard.len() == 1 { json!({ "ask": { "what": "passkey", "name": "Bank", "site": "bank.example" } }) } else { json!({}) })
        }, &mut |risk| Ok(risk == Risk::PinPasskey { login: "Bank".into(), site: "bank.example".into() }));
        assert!(r.is_ok());
        assert_eq!(heard[1]["challenge"], "c1");
        // a long name is asked about whole; one that is no name, not at all
        let long = format!("www.known-shop.com.{}xn--pypal-4ve.example", "a.".repeat(100));
        let ask = |site: &str, risks: &mut Vec<Risk>| {
            let site = site.to_string();
            asking(&fill, &mut |_| Ok(json!({ "ask": { "what": "details", "name": "Visa", "site": site, "card": true, "gives": ["number"] } })), &mut |r| {
                risks.push(r);
                Ok(false)
            })
        };
        let mut risks = Vec::new();
        assert!(ask(&long, &mut risks).is_err());
        assert_eq!(risks[0].words(), format!("give {long} your card \u{201c}Visa\u{201d}: number"));
        assert_eq!(risks[0].site(), Some(("www.known-shop.com.".to_string() + &"a.".repeat(100), "xn--pypal-4ve.example".to_string())));
        for bad in ["", "p\u{430}ypal.example", "shop.example evil", "a..b", &format!("{long}{}", ".a".repeat(40))] {
            assert_eq!((ask(bad, &mut risks), risks.len()), (Err("not a site".into()), 1), "{bad}");
        }
        // a frame's: the site that gets it first, then the one it is shown on
        let framed = json!({ "do": "detail", "origin": "https://pay.example", "inside": "https://shop.example", "id": "c", "parts": ["cardNumber"] });
        let mut heard = Vec::new();
        let _ = asking(&framed, &mut |a| {
            heard.push(a.clone());
            Ok(if heard.len() == 1 { json!({ "ask": { "what": "details", "name": "Visa", "site": "pay.example", "inside": "shop.example", "card": true, "gives": ["number"] } }) } else { json!({}) })
        }, &mut |r| {
            assert_eq!((r.words(), r.site().unwrap().1), ("give pay.example, shown on shop.example, your card \u{201c}Visa\u{201d}: number".into(), "pay.example".into()));
            Ok(true)
        });
        assert_eq!(heard[1]["inside"], "https://shop.example");
        // one that asks for ever is given up, never served
        assert!(asking(&fill, &mut |_| Ok(json!({ "ask": { "what": "sites", "most": 30 } })), &mut |_| Ok(true)).is_err());
    }

    fn answers(messages: &[Value]) -> Vec<Value> {
        let mut sent = Vec::new();
        for m in messages {
            let b = m.to_string();
            sent.extend((b.len() as u32).to_ne_bytes());
            sent.extend(b.as_bytes());
        }
        let mut got = Vec::new();
        host(&mut &sent[..], &mut got, Path::new("/nonexistent/agent.sock")).unwrap();
        let (mut out, mut r) = (Vec::new(), &got[..]);
        while let Some(v) = message(&mut r) {
            out.push(v);
        }
        out
    }

    #[test]
    fn only_passwords_requests_pass_and_an_app_away_is_said() {
        let got = answers(&[
            json!({ "n": 1, "ask": { "do": "files.list" } }),
            json!({ "n": 2, "ask": { "do": "passwords.everything" } }),
            json!({ "n": 3, "ask": { "do": "passwords.fits", "origin": "https://example.com" } }),
        ]);
        assert_eq!(got.iter().map(|v| (v["n"].as_i64().unwrap(), v["why"].as_str().unwrap())).collect::<Vec<_>>(), [(1, "no"), (2, "no"), (3, "away")]);
        // longer than any of ours: no answer, the end
        let mut long = ((MOST + 1) as u32).to_ne_bytes().to_vec();
        long.resize(MOST + 5, b' ');
        let mut out = Vec::new();
        host(&mut &long[..], &mut out, Path::new("/nonexistent")).unwrap();
        assert!(out.is_empty());
    }

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn only_browsers_that_are_there_are_told() {
        let home = tempfile::tempdir().unwrap();
        assert_eq!(tell(home.path(), Path::new("/x/commonty")).unwrap(), 0);
        std::fs::create_dir_all(home.path().join(PLACES[0])).unwrap();
        assert_eq!(tell(home.path(), Path::new("/x/commonty")).unwrap(), 1);
        let f = home.path().join(PLACES[0]).join(format!("NativeMessagingHosts/{HOST}.json"));
        let v: Value = serde_json::from_slice(&std::fs::read(&f).unwrap()).unwrap();
        assert_eq!((v["path"].as_str(), v["allowed_origins"].as_array().unwrap().len()), (Some("/x/commonty"), 1));
        assert!(!home.path().join(PLACES[1]).exists());
        untell(home.path());
        assert!(!f.exists());
    }
}

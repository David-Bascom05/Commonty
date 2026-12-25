//! The browser's side of the door (docs/design/extension.md, Where the keys
//! are): a browser starts `commonty-cli` as the native messaging host of
//! Commonty's own extension, which carries one message at a time to the
//! app and keeps nothing. Only the passwords requests pass
use crate::client::{self, Client};
use crate::proto::{self, Service};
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
                let why = if e == LOCKED { "locked" } else if e == client::NOT_RUNNING { "away" } else if e == proto::PASSWORDS_CLOSED { "closed" } else { "no" };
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
        if !std::fs::read(&f).is_ok_and(|b| b == text) {
            let dir = f.parent().ok_or_else(|| io::Error::other("no folder"))?;
            std::fs::create_dir_all(dir)?;
            let tmp = dir.join(format!(".{HOST}.new"));
            std::fs::write(&tmp, &text)?;
            std::fs::rename(&tmp, &f)?;
        }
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

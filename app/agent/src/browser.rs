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
/// The same extension as Firefox names it, in that manifest too
pub const FIREFOX_ID: &str = "passwords@commonty.org";
/// The most one message from the browser may be: ours are a few hundred bytes
const MOST: usize = 64 << 10;

/// Whether a browser started this command for Commonty's extension, by what
/// browsers hand a host: Chromium's the extension's origin, Firefox the
/// host's own file and the extension's id. Some(false): for another extension
pub fn asked(args: &[String]) -> Option<bool> {
    let first = args.first()?;
    if let [file, id] = args {
        if Path::new(file).is_absolute() && Path::new(file).file_name().is_some_and(|f| f == format!("{HOST}.json").as_str()) {
            return Some(id == FIREFOX_ID);
        }
    }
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
        let said = confirm(risk);
        // nobody answered: a no to the passwords, and said as what it was
        let nobody = said.as_ref().is_err_and(|e| e == crate::server::UNANSWERED);
        let yes = !nobody && said?;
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
        if nobody {
            return Err(crate::server::UNANSWERED.into());
        }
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

// where each browser reads a user's hosts, under a folder that is there only if
// the browser is: Chromium's first, then Firefox's
#[cfg(target_os = "linux")]
const PLACES: &[&str] = &[".config/google-chrome", ".config/chromium", ".config/microsoft-edge", ".config/BraveSoftware/Brave-Browser", ".mozilla"];
#[cfg(target_os = "macos")]
const PLACES: &[&str] = &[
    "Library/Application Support/Google/Chrome",
    "Library/Application Support/Chromium",
    "Library/Application Support/Microsoft Edge",
    "Library/Application Support/BraveSoftware/Brave-Browser",
    "Library/Application Support/Mozilla",
];
#[cfg(not(any(target_os = "linux", target_os = "macos")))]
const PLACES: &[&str] = &[];

/// Windows' browsers find a host's file by this user's registry, under a key of
/// their own that is there only if the browser is. Brave reads Chrome's
#[cfg(windows)]
mod registry {
    use super::HOST;
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::{RegCloseKey, RegDeleteTreeW, RegOpenKeyExW, RegSetKeyValueW, HKEY, HKEY_CURRENT_USER, KEY_READ, REG_SZ};

    /// Each browser's key, and whether it is Firefox
    const KEYS: &[(&str, &str, bool)] = &[
        (r"Software\Google\Chrome", r"Software\Google\Chrome", false),
        (r"Software\BraveSoftware\Brave-Browser", r"Software\Google\Chrome", false),
        (r"Software\Chromium", r"Software\Chromium", false),
        (r"Software\Microsoft\Edge", r"Software\Microsoft\Edge", false),
        (r"Software\Mozilla", r"Software\Mozilla", true),
    ];

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(Some(0)).collect()
    }
    fn is_there(key: &str) -> bool {
        let (key, mut open) = (wide(key), HKEY::default());
        // SAFETY: the name lives through the call; the key opened is closed
        unsafe {
            let there = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), None, KEY_READ, &mut open).is_ok();
            if there {
                let _ = RegCloseKey(open);
            }
            there
        }
    }
    fn of(root: &str, host: &str) -> String {
        format!(r"{root}\NativeMessagingHosts\{host}")
    }

    /// Every browser here told of its file: `file(is it Firefox)`
    pub fn tell(file: &dyn Fn(bool) -> std::path::PathBuf) -> io::Result<usize> {
        tell_as(HOST, KEYS, file)
    }
    pub(super) fn tell_as(host: &str, keys: &[(&str, &str, bool)], file: &dyn Fn(bool) -> std::path::PathBuf) -> io::Result<usize> {
        let mut n = 0;
        for (_, root, fox) in keys.iter().filter(|(there, ..)| is_there(there)) {
            put(&of(root, host), &file(*fox))?;
            n += 1;
        }
        Ok(n)
    }
    fn put(key: &str, file: &Path) -> io::Result<()> {
        let key = wide(key);
        let value: Vec<u16> = file.as_os_str().encode_wide().chain(Some(0)).collect();
        // SAFETY: both live through the call, and the size is the value's own
        let r = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()), PCWSTR::null(), REG_SZ.0, Some(value.as_ptr().cast()), (value.len() * 2) as u32) };
        r.ok().map_err(|e| io::Error::other(e.message()))
    }
    pub fn untell() {
        untell_as(HOST, KEYS);
    }
    pub(super) fn untell_as(host: &str, keys: &[(&str, &str, bool)]) {
        for (_, root, _) in keys {
            let key = wide(&of(root, host));
            // SAFETY: the name, ours alone, lives through the call
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(key.as_ptr()));
            }
        }
    }
}

// the two files Windows' registry names, beside the command's own folder
#[cfg(windows)]
fn kept_at(command: &Path, fox: bool) -> PathBuf {
    let dir = command.parent().and_then(Path::parent).unwrap_or(Path::new("")).join("browsers");
    dir.join(if fox { "firefox" } else { "chromium" }).join(format!("{HOST}.json"))
}

// each file, and whether it is Firefox's
fn files(home: &Path) -> impl Iterator<Item = (PathBuf, bool)> + '_ {
    PLACES.iter().map(|p| (home.join(p), p.to_lowercase().ends_with("mozilla"))).filter(|(p, _)| p.is_dir()).map(|(p, fox)| {
        // Linux's Firefox alone writes the folder's name its own way
        let hosts = if fox && cfg!(target_os = "linux") { "native-messaging-hosts" } else { "NativeMessagingHosts" };
        (p.join(hosts).join(format!("{HOST}.json")), fox)
    })
}

// what a browser is told: the command, and that our extension alone may start it
fn told(command: &Path, fox: bool) -> io::Result<Vec<u8>> {
    let mut v = json!({ "name": HOST, "description": "Commonty Passwords", "path": command, "type": "stdio" });
    match fox {
        true => v["allowed_extensions"] = json!([FIREFOX_ID]),
        false => v["allowed_origins"] = json!([format!("chrome-extension://{CHROMIUM_ID}/")]),
    }
    Ok(serde_json::to_vec_pretty(&v)?)
}

/// Told to every browser this user has: `command`, the app's own on PATH,
/// is the host of our extension alone. How many browsers were told
#[cfg(windows)]
pub fn tell(_home: &Path, command: &Path) -> io::Result<usize> {
    for fox in [false, true] {
        let f = kept_at(command, fox);
        std::fs::create_dir_all(f.parent().ok_or_else(|| io::Error::other("no folder"))?)?;
        std::fs::write(&f, told(command, fox)?)?;
    }
    registry::tell(&|fox| kept_at(command, fox))
}

/// The same, where each browser has a folder for it
#[cfg(not(windows))]
pub fn tell(home: &Path, command: &Path) -> io::Result<usize> {
    let mut n = 0;
    for (f, fox) in files(home) {
        let dir = f.parent().ok_or_else(|| io::Error::other("no folder"))?;
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join(format!(".{HOST}.new"));
        std::fs::write(&tmp, told(command, fox)?)?;
        std::fs::rename(&tmp, &f)?;
        n += 1;
    }
    Ok(n)
}

/// The same taken away
pub fn untell(home: &Path) {
    #[cfg(windows)]
    registry::untell();
    for (f, _) in files(home) {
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
        let fox = |file: &str, id: &str| asked(&[file.to_string(), id.to_string()]);
        // a whole path, as each system writes one
        let file = format!("{}/browsers/firefox/{HOST}.json", if cfg!(windows) { "C:/Users/ana" } else { "/home/ana" });
        assert_eq!(fox(&file, FIREFOX_ID), Some(true));
        assert_eq!(fox(&file, "other@example.org"), Some(false));
        assert_eq!(fox("files", "list"), None);
        // the ids are those of the extension as it is
        let m: Value = serde_json::from_str(include_str!("../../extension/manifest.json")).unwrap();
        assert_eq!(m["browser_specific_settings"]["gecko"]["id"], FIREFOX_ID);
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
        // nobody there: the passwords hear a no, the browser what it was
        let mut heard = Vec::new();
        let r = asking(&fill, &mut |a| {
            heard.push(a.clone());
            Ok(json!({ "ask": { "what": "pin", "name": "Bank", "site": "bank.example" } }))
        }, &mut |_| Err(crate::server::UNANSWERED.into()));
        assert_eq!((r, heard.len(), heard[1]["yes"].as_bool()), (Err(crate::server::UNANSWERED.into()), 2, Some(false)));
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
        // Firefox: its own folder, and our extension by its name there
        let fox = PLACES[PLACES.len() - 1];
        std::fs::create_dir_all(home.path().join(fox)).unwrap();
        assert_eq!(tell(home.path(), Path::new("/x/commonty")).unwrap(), 2);
        let (g, _) = files(home.path()).find(|(_, fox)| *fox).unwrap();
        let v: Value = serde_json::from_slice(&std::fs::read(&g).unwrap()).unwrap();
        assert_eq!((&v["allowed_extensions"], &v["allowed_origins"]), (&json!([FIREFOX_ID]), &Value::Null));
        untell(home.path());
        assert!(!f.exists() && !g.exists());
    }

    // Windows: under a key of the test's own, so that no browser here hears of it
    #[cfg(windows)]
    #[test]
    fn only_browsers_that_are_there_are_told_by_the_registry() {
        use windows::core::PCWSTR;
        use windows::Win32::System::Registry::{RegCloseKey, RegCreateKeyW, RegDeleteTreeW, RegGetValueW, HKEY, HKEY_CURRENT_USER, RRF_RT_REG_SZ};
        let wide = |s: &str| s.encode_utf16().chain(Some(0)).collect::<Vec<u16>>();
        let own = format!(r"Software\CommontyTest{}", std::process::id());
        let key = |k: &str| {
            let (k, mut open) = (wide(&format!(r"{own}\{k}")), HKEY::default());
            // SAFETY: the name lives through the call; the key made is closed
            unsafe {
                RegCreateKeyW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), &mut open).ok().unwrap();
                let _ = RegCloseKey(open);
            }
        };
        let read = |k: &str| {
            let (k, mut b, mut n) = (wide(&format!(r"{own}\{k}\NativeMessagingHosts\{HOST}")), [0u16; 300], 600u32);
            // SAFETY: at most `n` bytes are written, the size of `b`
            let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR::null(), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr().cast()), Some(&mut n)) };
            r.is_ok().then(|| String::from_utf16_lossy(&b[..n as usize / 2 - 1]))
        };
        let names = [("Chrome", "Chrome", false), ("Brave", "Chrome", false), ("Edge", "Edge", false), ("Mozilla", "Mozilla", true)].map(|(there, root, fox)| (format!(r"{own}\{there}"), format!(r"{own}\{root}"), fox));
        let keys: Vec<(&str, &str, bool)> = names.iter().map(|(t, r, f)| (t.as_str(), r.as_str(), *f)).collect();
        let command = Path::new(r"C:\Users\Zoë M\Commonty\bin\commonty.exe");
        let tell = || registry::tell_as(HOST, &keys, &|fox| kept_at(command, fox)).unwrap();
        assert_eq!((tell(), read("Chrome")), (0, None), "no browser, nothing written");
        // Brave alone is there: it reads Chrome's
        key("Brave");
        key("Mozilla");
        assert_eq!(tell(), 2);
        let at = |kind: &str| Some(format!(r"C:\Users\Zoë M\Commonty\browsers\{kind}\{HOST}.json"));
        assert_eq!((read("Chrome"), read("Edge"), read("Mozilla")), (at("chromium"), None, at("firefox")));
        registry::untell_as(HOST, &keys);
        assert_eq!((read("Chrome"), read("Mozilla")), (None, None));
        let k = wide(&own);
        // SAFETY: the test's own key
        unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())).ok().unwrap() };
    }
}

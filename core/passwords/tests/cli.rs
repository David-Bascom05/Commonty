//! Contract test: the real Bitwarden command line client, at the version
//! `clients.toml` pins, against this server (passwords.md, Keeping up with
//! Bitwarden): SSO sign-in with the PIN step answered by the test, then
//! items and folders made, changed, trashed, restored and listed.
//!
//! COMMONTY_BW names the `bw` to run (CI installs the pinned one and checks
//! its hash); COMMONTY_CLI_TEST=1, set in CI, makes its absence a failure
#![cfg(target_os = "linux")]

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_loopback::kept;
use commonty_passwords::api::Host;
use commonty_passwords::sends::{Given, Links, Stands};
use commonty_passwords::sso::App;
use commonty_passwords::vault::{MemoryStore, Store};
use commonty_passwords::Passwords;
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct FakeHost {
    store: Arc<MemoryStore>,
    asked: Mutex<Vec<String>>,
    links: Arc<FakeLinks>,
}

/// The links service's side: by Send, until when its link opens
#[derive(Default)]
struct FakeLinks(Mutex<BTreeMap<String, i64>>);

impl Links for FakeLinks {
    fn put(&self, send: &str, until: i64, _: Option<u32>, _: Option<&str>) -> Result<(), String> {
        self.0.lock().unwrap().insert(send.into(), until);
        Ok(())
    }
    fn end(&self, send: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(send);
        Ok(())
    }
    fn all(&self) -> Result<BTreeMap<String, Stands>, String> {
        Ok(self.0.lock().unwrap().iter().map(|(id, until)| (id.clone(), Stands { link: id.clone(), address: String::new(), until: *until, password: false })).collect())
    }
    fn made(&self, _: &str) {}
}

impl Host for FakeHost {
    fn store(&self) -> Option<Arc<dyn Store>> {
        Some(self.store.clone())
    }
    fn member(&self) -> Option<(String, String)> {
        Some(("ana".into(), "Ana".into()))
    }
    fn asked(&self, id: &str, _app: App) {
        self.asked.lock().unwrap().push(id.into());
    }
    fn code(&self, _code: &str) {}
    fn links(&self) -> Option<Arc<dyn Links>> {
        Some(self.links.clone())
    }
}

fn bw() -> Option<PathBuf> {
    let p = std::env::var_os("COMMONTY_BW").map(PathBuf::from)?;
    p.is_file().then_some(p)
}

struct Cli {
    bw: PathBuf,
    data: PathBuf,
    bin: PathBuf,
    ca: PathBuf,
}

impl Cli {
    fn cmd(&self, args: &[&str], session: Option<&str>) -> Command {
        let mut c = Command::new(&self.bw);
        c.args(args)
            .env("BITWARDENCLI_APPDATA_DIR", &self.data)
            .env("NODE_EXTRA_CA_CERTS", &self.ca)
            .env("PATH", format!("{}:{}", self.bin.display(), std::env::var("PATH").unwrap_or_default()))
            .env("HOME", &self.data)
            .env_remove("BW_SESSION")
            .stdin(Stdio::null());
        // bw does not honour NO_PROXY for 127.0.0.1: a proxy in the environment
        // would carry its loopback calls away and reset them
        for v in ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy", "ALL_PROXY", "all_proxy"] {
            c.env_remove(v);
        }
        if let Some(s) = session {
            c.env("BW_SESSION", s);
        }
        c
    }

    fn run(&self, args: &[&str], session: Option<&str>) -> String {
        let out = self.cmd(args, session).output().unwrap();
        assert!(out.status.success(), "bw {args:?}: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

fn https(port: u16, ca: &[u8], method: &str, path: &str, body: Option<&Value>) -> Value {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(ca.to_vec())).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth();
    let tcp = TcpStream::connect(("127.0.0.1", port)).unwrap();
    let conn = rustls::ClientConnection::new(Arc::new(cfg), ServerName::try_from("127.0.0.1").unwrap()).unwrap();
    let mut s = rustls::StreamOwned::new(conn, tcp);
    let b = body.map(|v| v.to_string()).unwrap_or_default();
    write!(s, "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{b}", b.len()).unwrap();
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    serde_json::from_str(out.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("")).unwrap_or(Value::Null)
}

fn wait_for(path: &Path, within: Duration) -> String {
    let t = Instant::now();
    loop {
        if let Ok(s) = std::fs::read_to_string(path) {
            if !s.trim().is_empty() {
                return s.trim().to_string();
            }
        }
        assert!(t.elapsed() < within, "{} never came", path.display());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn hash_param(url: &str, name: &str) -> String {
    let q = url.split_once("#/sso?").map(|x| x.1).unwrap_or("");
    q.split('&')
        .find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v.to_string()))
        .map(|v| commonty_loopback::http::decode(&v).unwrap())
        .unwrap_or_default()
}

#[test]
fn command_line_client() {
    let Some(bw) = bw() else {
        assert!(std::env::var("COMMONTY_CLI_TEST").is_err(), "COMMONTY_BW does not name the pinned bw");
        eprintln!("command_line_client: no COMMONTY_BW here; CI runs it");
        return;
    };
    let dir = tempfile::tempdir().unwrap();
    let cert = Arc::new(commonty_loopback::Certificate::new(dir.path(), None));
    let p = Passwords::new(dir.path(), cert.clone());
    let host = Arc::new(FakeHost::default());
    p.attach(host.clone());
    p.set_up().unwrap();
    p.unlocked();
    let service = kept::read_service(dir.path(), "passwords").unwrap();
    let ca = cert.get().unwrap().ca;

    // the browser the client opens is this test: it notes the address
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let opened = dir.path().join("opened");
    std::fs::write(bin.join("xdg-open"), format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", opened.display())).unwrap();
    let mut perm = std::fs::metadata(bin.join("xdg-open")).unwrap().permissions();
    std::os::unix::fs::PermissionsExt::set_mode(&mut perm, 0o755);
    std::fs::set_permissions(bin.join("xdg-open"), perm).unwrap();
    let ca_file = dir.path().join("ca.pem");
    std::fs::write(&ca_file, p.authority_pem().unwrap()).unwrap();
    let data = dir.path().join("bw");
    std::fs::create_dir_all(&data).unwrap();
    let cli = Cli { bw, data, bin, ca: ca_file };

    cli.run(&["config", "server", &service.address()], None);
    let login = cli.cmd(&["login", "--sso", "--raw"], None).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().unwrap();
    let url = wait_for(&opened, Duration::from_secs(60));
    assert!(url.starts_with(&format!("{}/#/sso?", service.address())), "{url}");
    assert_eq!(hash_param(&url, "clientId"), "cli");
    let redirect = hash_param(&url, "redirectUri");
    // the sign-in page's part: ask, the PIN step in the Commonty app, the code back
    let base = format!("/{}", service.secret);
    let asked = https(service.port, &ca, "POST", &format!("{base}/sso/ask"), Some(&json!({
        "clientId": "cli", "redirectUri": redirect, "state": hash_param(&url, "state"), "codeChallenge": hash_param(&url, "codeChallenge"),
    })));
    let id = asked["id"].as_str().unwrap_or_else(|| panic!("{asked}")).to_string();
    p.open(None, 60).unwrap();
    p.api().unwrap().approve(&id).unwrap();
    let w = https(service.port, &ca, "GET", &format!("{base}/sso/wait?id={}", id.replace('-', "%2D")), None);
    assert_eq!(w["state"], "approved", "{w}");
    let back = format!("{redirect}/?code={}&state={}", w["code"].as_str().unwrap(), w["returnState"].as_str().unwrap().replace(':', "%3A").replace('=', "%3D"));
    let hostport = redirect.trim_start_matches("http://").trim_end_matches('/');
    // bw listens on whatever "localhost" is first (::1 on some systems): try each address it gives
    // and wait, bounded, for its listener to be there: it is started by bw, not by us
    let t = std::time::Instant::now();
    let mut s = loop {
        match TcpStream::connect(hostport) {
            Ok(s) => break s,
            Err(e) => {
                assert!(t.elapsed() < Duration::from_secs(10), "bw's callback listener at {hostport} never came: {e}");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    let path = &back[back.find("/?").unwrap()..];
    write!(s, "GET {path} HTTP/1.1\r\nHost: {hostport}\r\nConnection: close\r\n\r\n").unwrap();
    let mut answer = String::new();
    let _ = s.read_to_string(&mut answer);
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
    let out = login.wait_with_output().unwrap();
    assert!(out.status.success(), "bw login: {}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    let session = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(!session.is_empty(), "signed in and unlocked by the key connector");
    let session = Some(session.as_str());

    // items and folders, as a person at a terminal makes them
    cli.run(&["sync"], session);
    let folder = B64.encode(json!({ "name": "Banks" }).to_string());
    let f: Value = serde_json::from_str(&cli.run(&["create", "folder", &folder], session)).unwrap();
    let item = json!({
        "type": 1, "name": "Bank", "notes": "from the command line", "favorite": false, "folderId": f["id"],
        "login": { "username": "ana", "password": "hunter2", "totp": "JBSWY3DPEHPK3PXP", "uris": [{ "uri": "https://bank.example", "match": null }] },
        "fields": [], "reprompt": 0,
    });
    let made: Value = serde_json::from_str(&cli.run(&["create", "item", &B64.encode(item.to_string())], session)).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    let got: Value = serde_json::from_str(&cli.run(&["get", "item", &id], session)).unwrap();
    assert_eq!((got["name"].as_str(), got["login"]["password"].as_str()), (Some("Bank"), Some("hunter2")));
    assert_eq!(got["folderId"], f["id"]);
    let totp = cli.run(&["get", "totp", &id], session);
    assert_eq!(totp.len(), 6, "TOTP codes, as premium accounts get them");
    let mut changed = got.clone();
    changed["login"]["password"] = "correct horse".into();
    cli.run(&["edit", "item", &id, &B64.encode(changed.to_string())], session);
    let stored = host.store.0.lock().unwrap().get(&format!("items/{id}.json")).cloned().unwrap();
    assert!(String::from_utf8(stored).unwrap().contains("correct horse"), "the record holds the change, plain");
    // an attachment, made and read back by the real client: it seals the file under its own key
    let file = dir.path().join("report.txt");
    std::fs::write(&file, b"attachment through the real client").unwrap();
    cli.run(&["create", "attachment", "--file", file.to_str().unwrap(), "--itemid", &id], session);
    cli.run(&["sync"], session);
    let with: Value = serde_json::from_str(&cli.run(&["get", "item", &id], session)).unwrap();
    assert_eq!(with["attachments"][0]["fileName"], "report.txt");
    let att = with["attachments"][0]["id"].as_str().unwrap().to_string();
    let kept = host.store.0.lock().unwrap().get(&format!("files/{id}/{att}")).cloned().unwrap();
    assert_eq!(kept, b"attachment through the real client", "stored plain");
    let out = dir.path().join("back.txt");
    cli.run(&["get", "attachment", &att, "--itemid", &id, "--output", out.to_str().unwrap()], session);
    assert_eq!(std::fs::read(&out).unwrap(), b"attachment through the real client");
    cli.run(&["delete", "attachment", &att, "--itemid", &id], session);
    // off the entry; its file waits for what other devices say of it
    let without: Value = serde_json::from_str(&cli.run(&["get", "item", &id], session)).unwrap();
    assert!(without["attachments"].as_array().is_none_or(|a| a.is_empty()));
    assert!(host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att}")));
    // a file over what was once the limit (50 MB), the same way: streamed up into the store and back
    let big: Vec<u8> = (0..70 * 1024 * 1024u64 + 3).map(|i| (i % 251) as u8).collect();
    let file = dir.path().join("big.bin");
    std::fs::write(&file, &big).unwrap();
    cli.run(&["create", "attachment", "--file", file.to_str().unwrap(), "--itemid", &id], session);
    cli.run(&["sync"], session);
    let with: Value = serde_json::from_str(&cli.run(&["get", "item", &id], session)).unwrap();
    let att = with["attachments"][0]["id"].as_str().unwrap().to_string();
    assert!(host.store.0.lock().unwrap().get(&format!("files/{id}/{att}")).is_some_and(|b| *b == big), "stored plain, whole");
    let out = dir.path().join("big-back.bin");
    cli.run(&["get", "attachment", &att, "--itemid", &id, "--output", out.to_str().unwrap()], session);
    assert!(std::fs::read(&out).unwrap() == big, "read back whole");
    cli.run(&["delete", "attachment", &att, "--itemid", &id], session);
    cli.run(&["delete", "item", &id], session);
    let trashed: Value = serde_json::from_str(&cli.run(&["list", "items", "--trash"], session)).unwrap();
    assert_eq!(trashed.as_array().unwrap().len(), 1);
    cli.run(&["restore", "item", &id], session);
    // a change on another device, then a sync here
    let other = commonty_passwords::keys::uuid();
    host.store.put(&format!("items/{other}.json"), json!({ "id": other, "type": 2, "name": "From the phone", "secureNote": { "type": 0 }, "notes": "hi" }).to_string().as_bytes()).unwrap();
    p.synced();
    cli.run(&["sync"], session);
    let all: Value = serde_json::from_str(&cli.run(&["list", "items"], session)).unwrap();
    let names: Vec<&str> = all.as_array().unwrap().iter().filter_map(|i| i["name"].as_str()).collect();
    assert!(names.contains(&"Bank") && names.contains(&"From the phone"), "{names:?}");
    // a Send, a text and a file: its link shows what the client sent, and none of its notes
    let send = |more: &Value| {
        let mut s: Value = serde_json::from_str(&cli.run(&["send", "template", "send.text"], session)).unwrap();
        s.as_object_mut().unwrap().extend(json!({ "name": "Wifi", "notes": "only for me", "maxAccessCount": 3, "text": { "text": "made-up", "hidden": true } }).as_object().cloned().unwrap());
        s.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        B64.encode(s.to_string())
    };
    let api = p.api().unwrap();
    let made: Value = serde_json::from_str(&cli.run(&["send", "create", &send(&json!({}))], session)).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    assert!(matches!(api.send_given(&id).unwrap(), Some((title, Given::Text(t, true))) if title == "Wifi" && t == "made-up"));
    assert!(host.links.0.lock().unwrap().contains_key(&id));
    let mut changed = made.clone();
    changed["text"]["text"] = "changed".into();
    cli.run(&["send", "edit", &B64.encode(changed.to_string())], session);
    assert!(matches!(api.send_given(&id).unwrap(), Some((_, Given::Text(t, _))) if t == "changed"));
    let file = dir.path().join("map.txt");
    std::fs::write(&file, b"a file through the real client").unwrap();
    // (2026.11.2 fails at a file before it sends a byte, whatever the server: its FormData is not a browser's. Then nothing of it is left)
    let sent = cli.cmd(&["send", "-f", file.to_str().unwrap(), "--fullObject"], session).output().unwrap();
    let of_file = if sent.status.success() {
        let made: Value = serde_json::from_slice(&sent.stdout).unwrap();
        assert!(matches!(api.send_given(made["id"].as_str().unwrap()).unwrap(), Some((_, Given::File(name, b))) if name == "map.txt" && *b == b"a file through the real client"));
        1
    } else {
        let words = String::from_utf8_lossy(&sent.stderr);
        assert!(words.contains("builder error") && !words.contains("roll back"), "{words}");
        0
    };
    // a password asked for there, or who may open it: the client shows why not, and none is made
    for no in [json!({ "password": "open sesame" }), json!({ "emails": ["bo@example.org"] })] {
        let said = cli.cmd(&["send", "create", &send(&no)], session).output().unwrap();
        let words = [said.stdout, said.stderr].map(|b| String::from_utf8_lossy(&b).into_owned()).concat();
        assert!(!said.status.success() && words.contains("Commonty"), "{no}: {words}");
    }
    assert_eq!(host.links.0.lock().unwrap().len(), 1 + of_file);
    cli.run(&["send", "delete", &id], session);
    assert!(!host.links.0.lock().unwrap().contains_key(&id) && api.send_given(&id).unwrap().is_none());
    // Passwords closing logs the client out at its next call
    p.close();
    let after = cli.cmd(&["sync"], session).output().unwrap();
    assert!(!after.status.success(), "refused once Passwords closed");
}

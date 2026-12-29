//! The Bitwarden server end to end over its real loopback HTTPS, as the
//! apps drive it: sign-in with the PIN step, the token, the key connector,
//! sync, items, the window ending (passwords.md, Threats)
#![cfg(target_os = "linux")]

use base64::{engine::general_purpose::STANDARD as B64, Engine};
use commonty_loopback::kept;
use commonty_passwords::api::Host;
use commonty_passwords::crypto::SymKey;
use commonty_passwords::sends::Given;
use commonty_passwords::sso::App;
use commonty_passwords::vault::{MemoryStore, Store};
use commonty_passwords::{cipher, Passwords};
use rustls::pki_types::{CertificateDer, ServerName};
use serde_json::{json, Value};
use sha2::Digest;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct FakeHost {
    store: Arc<MemoryStore>,
    asked: Mutex<Vec<(String, App)>>,
    codes: Mutex<Vec<String>>,
    closed: Mutex<usize>,
    icons: IconHost,
    links: Arc<FakeLinks>,
    shared: Arc<FakeShared>,
    /// folders are shared with the member only in the test that says so
    shared_on: std::sync::atomic::AtomicBool,
    emergency: Arc<FakeEmergency>,
    me: std::sync::OnceLock<std::sync::Weak<FakeHost>>,
}

/// The site's side of icons: what each address answers, what was asked
#[derive(Default)]
struct IconHost {
    off: std::sync::atomic::AtomicBool,
    asked: Mutex<Vec<String>>,
    dir: Mutex<Option<std::path::PathBuf>>,
}

/// Shared folders' side: a folder at Write from one account, one at Read from another
struct FakeShared(Mutex<Vec<commonty_passwords::sharing::Folder>>);

impl Default for FakeShared {
    fn default() -> Self {
        use commonty_passwords::sharing::{Folder, Rung};
        let item = |id: &str, name: &str| json!({ "id": id, "type": 1, "name": name, "login": { "username": "u", "password": "p" }, "creationDate": "2026-01-01T00:00:00.000Z", "deletedDate": null });
        FakeShared(Mutex::new(vec![
            Folder { id: "11111111-aaaa-4aaa-8aaa-111111111111".into(), name: "Family".into(), account: "ben".into(), account_name: "ben".into(), rung: Rung::Write, unread: 0, items: vec![item("aaaaaaaa-0000-4000-8000-000000000001", "Netflix")] },
            Folder { id: "22222222-bbbb-4bbb-8bbb-222222222222".into(), name: "Team".into(), account: "cat".into(), account_name: "cat".into(), rung: Rung::Read, unread: 0, items: vec![item("bbbbbbbb-0000-4000-8000-000000000002", "Wiki")] },
        ]))
    }
}

impl commonty_passwords::sharing::Shared for FakeShared {
    fn folders(&self) -> Vec<commonty_passwords::sharing::Folder> {
        self.0.lock().unwrap().clone()
    }
    fn put(&self, folder: &str, record: &Value, opened: Option<&Value>) -> Result<Value, String> {
        let mut m = self.0.lock().unwrap();
        let f = m.iter_mut().find(|f| f.id == folder).ok_or("no such folder")?;
        if f.rung != commonty_passwords::sharing::Rung::Write {
            return Err("the storage edge refuses a write below Write".into());
        }
        if record["notes"] == "refused" {
            return Err("too large".into());
        }
        let mut record = record.clone();
        if f.items.iter().any(|r| r["id"] == record["id"] && opened != Some(&r["revisionDate"])) {
            record["id"] = commonty_passwords::keys::uuid().into();
        }
        f.items.retain(|r| r["id"] != record["id"]);
        f.items.push(record.clone());
        Ok(record)
    }
    fn delete(&self, folder: &str, item: &str, opened: &Value) -> Result<(), String> {
        let mut m = self.0.lock().unwrap();
        let f = m.iter_mut().find(|f| f.id == folder).ok_or("no such folder")?;
        if f.items.iter().any(|r| r["id"] == item && r["revisionDate"] != *opened) {
            return Err("changed meanwhile".into());
        }
        f.items.retain(|r| r["id"] != item);
        Ok(())
    }
}

/// Emergency access's side: the two holders, the vault's key (new at each rotation), the grantee's devices
struct FakeEmergency {
    boxes: Arc<commonty_passwords::emergency::MemoryHolder>,
    worker: Arc<commonty_passwords::emergency::MemoryHolder>,
    key: Mutex<Vec<u8>>,
    rotations: Mutex<usize>,
    grantee: commonty_passwords::crypto::RsaKey,
}

impl Default for FakeEmergency {
    fn default() -> Self {
        FakeEmergency { boxes: Default::default(), worker: Default::default(), key: Mutex::new(vec![1; 32]), rotations: Mutex::new(0), grantee: commonty_passwords::crypto::RsaKey::new().unwrap() }
    }
}

impl commonty_passwords::emergency::Emergency for FakeEmergency {
    fn boxes(&self) -> Arc<dyn commonty_passwords::emergency::Holder> {
        self.boxes.clone()
    }
    fn worker(&self) -> Arc<dyn commonty_passwords::emergency::Holder> {
        self.worker.clone()
    }
    fn vault_key(&self) -> Result<Vec<u8>, String> {
        Ok(self.key.lock().unwrap().clone())
    }
    fn rotate_vault_key(&self) -> Result<(), String> {
        *self.key.lock().unwrap() = commonty_passwords::crypto::random::<32>().to_vec();
        *self.rotations.lock().unwrap() += 1;
        Ok(())
    }
    fn devices(&self, account: &str) -> Result<Vec<Vec<u8>>, String> {
        if account == "nobody" { Err("no such member".into()) } else { Ok(vec![self.grantee.public_spki()]) }
    }
    fn requests(&self) -> Vec<(String, String, i64)> {
        vec![]
    }
}

/// The links service's side: what each Send's link was last asked to be
#[derive(Default)]
struct FakeLinks(Mutex<std::collections::BTreeMap<String, Linked>>, Mutex<Vec<String>>, std::sync::atomic::AtomicBool);

/// (its end, its most opens, its password)
type Linked = (i64, Option<u32>, String);

impl commonty_passwords::sends::Links for FakeLinks {
    fn put(&self, id: &str, until: i64, opens: Option<u32>, password: Option<&str>) -> Result<(), String> {
        if self.2.load(std::sync::atomic::Ordering::SeqCst) {
            return Err("no room".into());
        }
        let mut all = self.0.lock().unwrap();
        let had = all.get(id).map(|l| l.2.clone()).unwrap_or_default();
        all.insert(id.into(), (until, opens, password.map_or(had, str::to_string)));
        Ok(())
    }
    fn end(&self, id: &str) -> Result<(), String> {
        self.0.lock().unwrap().remove(id);
        Ok(())
    }
    fn all(&self) -> Result<std::collections::BTreeMap<String, commonty_passwords::sends::Stands>, String> {
        Ok(self.0.lock().unwrap().iter().filter(|(_, l)| l.0 > commonty_passwords::vault::now_ms()).map(|(id, (until, _, p))| (id.clone(), commonty_passwords::sends::Stands { link: format!("link-{id}"), address: format!("https://links.example/#{id}"), until: *until, password: !p.is_empty() })).collect())
    }
    fn made(&self, id: &str) {
        self.1.lock().unwrap().push(id.into());
    }
}

struct FakeFetch(Arc<FakeHost>);

impl commonty_passwords::icons::Fetch for FakeFetch {
    fn get(&self, url: &str, _max: usize) -> Result<commonty_passwords::icons::Fetched, String> {
        use commonty_passwords::icons::Fetched;
        self.0.icons.asked.lock().unwrap().push(url.to_string());
        let png = vec![0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 1, 2, 3];
        match url {
            "https://shop.example.com/" => Ok(Fetched { status: 200, location: None, body: br#"<link rel="icon" href="/i.png">"#.to_vec() }),
            "https://shop.example.com/i.png" => Ok(Fetched { status: 200, location: None, body: png }),
            "https://evil.example.org/" => Ok(Fetched { status: 302, location: Some("https://127.0.0.1/secret".into()), body: vec![] }),
            "https://page.example.net/" => Ok(Fetched { status: 200, location: None, body: br#"<link rel="icon" href="/x.svg">"#.to_vec() }),
            "https://page.example.net/x.svg" => Ok(Fetched { status: 200, location: None, body: b"<svg onload=alert(1)/>".to_vec() }),
            _ => Ok(Fetched { status: 404, location: None, body: vec![] }),
        }
    }
}

impl Host for FakeHost {
    fn store(&self) -> Option<Arc<dyn Store>> {
        Some(self.store.clone())
    }
    fn member(&self) -> Option<(String, String)> {
        Some(("ana".into(), "Ana".into()))
    }
    fn asked(&self, id: &str, app: App) {
        self.asked.lock().unwrap().push((id.into(), app));
    }
    fn code(&self, code: &str) {
        self.codes.lock().unwrap().push(code.into());
    }
    fn closed(&self) {
        *self.closed.lock().unwrap() += 1;
    }
    fn icons_on(&self) -> bool {
        !self.icons.off.load(std::sync::atomic::Ordering::SeqCst)
    }
    fn icon_fetcher(&self) -> Option<Arc<dyn commonty_passwords::icons::Fetch>> {
        self.me.get()?.upgrade().map(|h| Arc::new(FakeFetch(h)) as Arc<dyn commonty_passwords::icons::Fetch>)
    }
    fn data_dir(&self) -> Option<std::path::PathBuf> {
        self.icons.dir.lock().unwrap().clone()
    }
    fn links(&self) -> Option<Arc<dyn commonty_passwords::sends::Links>> {
        Some(self.links.clone())
    }
    fn shared(&self) -> Option<Arc<dyn commonty_passwords::sharing::Shared>> {
        self.shared_on.load(std::sync::atomic::Ordering::SeqCst).then(|| self.shared.clone() as Arc<dyn commonty_passwords::sharing::Shared>)
    }
    fn emergency(&self) -> Option<Arc<dyn commonty_passwords::emergency::Emergency>> {
        Some(self.emergency.clone())
    }
}

struct Device {
    _dir: tempfile::TempDir,
    p: Passwords,
    host: Arc<FakeHost>,
    port: u16,
    base: String,
    tls: Arc<rustls::ClientConfig>,
    /// the key store's copy of the device's Bitwarden keys
    kept: Mutex<Option<Vec<u8>>>,
}

fn device() -> Device {
    let dir = tempfile::tempdir().unwrap();
    let cert = Arc::new(commonty_loopback::Certificate::new(dir.path(), None));
    let p = Passwords::new(dir.path(), cert.clone());
    let host = Arc::new(FakeHost::default());
    let _ = host.me.set(Arc::downgrade(&host));
    *host.icons.dir.lock().unwrap() = Some(dir.path().to_path_buf());
    p.attach(host.clone());
    p.set_up().unwrap();
    p.unlocked();
    let service = kept::read_service(dir.path(), "passwords").unwrap();
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(cert.get().unwrap().ca)).unwrap();
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let tls = Arc::new(rustls::ClientConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap().with_root_certificates(roots).with_no_client_auth());
    Device { port: service.port, base: format!("/{}", service.secret), _dir: dir, p, host, tls, kept: Mutex::new(None) }
}

fn connect(d: &Device) -> rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    let tcp = TcpStream::connect(("127.0.0.1", d.port)).unwrap();
    tcp.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    let conn = rustls::ClientConnection::new(d.tls.clone(), ServerName::try_from("127.0.0.1").unwrap()).unwrap();
    rustls::StreamOwned::new(conn, tcp)
}

/// One request: the status and the body's bytes
fn raw(d: &Device, method: &str, path: &str, token: Option<&str>, body: Option<(&str, Vec<u8>)>) -> (u16, Vec<u8>) {
    let mut s = connect(d);
    let mut head = format!("{method} {}{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n", d.base, d.port);
    if let Some(t) = token {
        head.push_str(&format!("Authorization: Bearer {t}\r\n"));
    }
    let bytes = body.as_ref().map(|(_, b)| b.clone()).unwrap_or_default();
    if let Some((ct, b)) = &body {
        head.push_str(&format!("Content-Type: {ct}\r\nContent-Length: {}\r\n", b.len()));
    }
    head.push_str("\r\n");
    s.write_all(head.as_bytes()).unwrap();
    // a server that refuses a body too large closes while it is still being sent
    let _ = s.write_all(&bytes);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    let at = out.windows(4).position(|w| w == b"\r\n\r\n").unwrap_or(out.len().saturating_sub(4));
    let head = String::from_utf8_lossy(&out[..at]).to_string();
    let status = head.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    (status, out.get(at + 4..).unwrap_or_default().to_vec())
}

/// One request: the status and the body as JSON (or a string)
fn call(d: &Device, method: &str, path: &str, token: Option<&str>, body: Option<(&str, Vec<u8>)>) -> (u16, Value) {
    let (status, b) = raw(d, method, path, token, body);
    let b = String::from_utf8_lossy(&b).to_string();
    (status, serde_json::from_str(&b).unwrap_or(Value::String(b)))
}

fn post_json(d: &Device, path: &str, token: Option<&str>, v: &Value) -> (u16, Value) {
    call(d, "POST", path, token, Some(("application/json", v.to_string().into_bytes())))
}

fn put_json(d: &Device, path: &str, token: &str, v: &Value) -> (u16, Value) {
    call(d, "PUT", path, Some(token), Some(("application/json", v.to_string().into_bytes())))
}

fn get(d: &Device, path: &str, token: Option<&str>) -> (u16, Value) {
    call(d, "GET", path, token, None)
}

fn enc(s: &str) -> String {
    s.bytes().map(|c| if c.is_ascii_alphanumeric() || b"-._~".contains(&c) { (c as char).to_string() } else { format!("%{c:02X}") }).collect()
}

const VERIFIER: &str = "verifier-verifier-verifier-verifier-verifier";

fn challenge() -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(sha2::Sha256::digest(VERIFIER.as_bytes()))
}

/// A sign-in as the command line client makes it, with the PIN step done
/// by `pin` (the Commonty app's part). Returns the token answer
fn sign_in(d: &Device, pin: impl FnOnce(&Device, &str)) -> (u16, Value) {
    let (s, asked) = post_json(d, "/sso/ask", None, &json!({ "clientId": "cli", "redirectUri": "http://localhost:8065", "state": "st", "codeChallenge": challenge() }));
    assert_eq!(s, 200, "{asked}");
    let id = asked["id"].as_str().unwrap().to_string();
    assert_eq!(d.host.asked.lock().unwrap().last().unwrap().0, id, "the Commonty app is asked for the PIN step");
    assert_eq!(get(d, &format!("/sso/wait?id={}", enc(&id)), None).1["state"], "waiting");
    pin(d, &id);
    let (_, w) = get(d, &format!("/sso/wait?id={}", enc(&id)), None);
    assert_eq!(w["state"], "approved", "{w}");
    assert_eq!(w["returnState"], "st_identifier=commonty");
    let form = format!(
        "grant_type=authorization_code&client_id=cli&code={}&code_verifier={VERIFIER}&redirect_uri={}&scope=api%20offline_access&deviceType=8&deviceIdentifier=dev-1&deviceName=linux",
        enc(w["code"].as_str().unwrap()),
        enc("http://localhost:8065")
    );
    call(d, "POST", "/identity/connect/token", None, Some(("application/x-www-form-urlencoded", form.into_bytes())))
}

// the Commonty app's part: the key store's check passes, the keys are kept
fn approve(d: &Device, id: &str) {
    d.p.approve(id, 60, || Ok(d.kept.lock().unwrap().clone()), |made| {
        *d.kept.lock().unwrap() = Some(made.to_vec());
        Ok(())
    })
    .unwrap();
}

// what an app does with the token answer: the master key from the key
// connector opens the user key
fn user_key(d: &Device, answer: &Value) -> SymKey {
    let token = answer["access_token"].as_str().unwrap();
    let (s, kc) = get(d, "/key-connector/user-keys", Some(token));
    assert_eq!(s, 200, "{kc}");
    let master: [u8; 32] = B64.decode(kc["key"].as_str().unwrap()).unwrap().try_into().unwrap();
    SymKey::stretch(&master).decrypt_key(answer["Key"].as_str().unwrap()).unwrap()
}

#[test]
fn sign_in_sync_and_items() {
    let d = device();
    // before the PIN step there is no code to spend
    let bad = "grant_type=authorization_code&client_id=cli&code=x&code_verifier=y&redirect_uri=z";
    assert_eq!(call(&d, "POST", "/identity/connect/token", None, Some(("application/x-www-form-urlencoded", bad.into()))).1["error"], "invalid_grant");
    let (s, answer) = sign_in(&d, approve);
    assert_eq!(s, 200, "{answer}");
    // the fields the pinned clients require of a Key Connector sign-in
    assert_eq!(answer["UserDecryptionOptions"]["HasMasterPassword"], false);
    assert!(answer["UserDecryptionOptions"]["KeyConnectorOption"]["KeyConnectorUrl"].as_str().unwrap().ends_with("/key-connector"));
    assert!(answer["AccountKeys"]["publicKeyEncryptionKeyPair"]["publicKey"].is_string());
    assert_eq!((answer["Kdf"].as_i64(), answer["token_type"].as_str()), (Some(0), Some("Bearer")));
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);

    let (s, sync) = get(&d, "/api/sync", Some(&token));
    assert_eq!(s, 200, "{sync}");
    assert_eq!(sync["profile"]["usesKeyConnector"], true);
    assert_eq!(sync["profile"]["email"], "ana@commonty.org");
    assert_eq!(sync["profile"]["premium"], true);
    // passwords.md, Threats: a Bitwarden app's own unlock skipping the PIN
    // step (`bitwarden_unlock_policies`, the server's part): no Bitwarden PIN,
    // and the apps log out at the member's time
    let types: Vec<i64> = sync["policies"].as_array().unwrap().iter().map(|p| p["type"].as_i64().unwrap()).collect();
    assert!(types.contains(&14), "remove unlock with PIN");
    let timeout = sync["policies"].as_array().unwrap().iter().find(|p| p["type"] == 9).unwrap();
    assert_eq!(timeout["data"], json!({ "type": "custom", "minutes": 60, "action": "logOut" }));
    assert_eq!(sync["profile"]["organizations"][0]["type"], 2, "a plain User, bound by the policies");

    // an item made as an app makes it
    let plain = json!({ "type": 1, "name": "Bank", "notes": null, "favorite": false, "login": { "username": "ana", "password": "hunter2", "uris": [{ "uri": "https://bank.example", "match": null }] } });
    let sent = cipher::seal(&plain, &user).unwrap();
    let (s, made) = post_json(&d, "/api/ciphers", Some(&token), &sent);
    assert_eq!(s, 200, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    let back = cipher::open(&made, &user).unwrap();
    assert_eq!(back["login"]["password"], "hunter2");
    // stored as Commonty's record: plain values, no Bitwarden ciphertext
    let stored = d.host.store.0.lock().unwrap().get(&format!("items/{id}.json")).cloned().unwrap();
    let text = String::from_utf8(stored).unwrap();
    assert!(text.contains("hunter2") && !text.contains("\"2."), "{text}");
    // a change from a stale copy is refused, a current one taken
    let mut changed = cipher::seal(&json!({ "type": 1, "name": "Bank 2", "login": { "password": "new" } }), &user).unwrap();
    changed["lastKnownRevisionDate"] = "2000-01-01T00:00:00.000Z".into();
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}"), &token, &changed).0, 400);
    changed["lastKnownRevisionDate"] = made["revisionDate"].clone();
    let (s, saved) = put_json(&d, &format!("/api/ciphers/{id}"), &token, &changed);
    assert_eq!(s, 200, "{saved}");
    assert_eq!(cipher::open(&saved, &user).unwrap()["name"], "Bank 2");
    // folders, trash, the revision date
    let (_, f) = post_json(&d, "/api/folders", Some(&token), &json!({ "name": user.encrypt_text("Banks") }));
    assert_eq!(user.decrypt_text(f["name"].as_str().unwrap()).unwrap().as_str(), "Banks");
    let (_, before) = get(&d, "/api/accounts/revision-date", Some(&token));
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}/delete"), &token, &json!({})).0, 200);
    let (_, after) = get(&d, "/api/accounts/revision-date", Some(&token));
    assert!(after.as_i64().unwrap() > before.as_i64().unwrap());
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    assert_eq!(sync["ciphers"].as_array().unwrap().len(), 1);
    assert!(sync["ciphers"][0]["deletedDate"].is_string());
    assert_eq!(sync["folders"].as_array().unwrap().len(), 1);
    assert_eq!(call(&d, "DELETE", &format!("/api/ciphers/{id}"), Some(&token), None).0, 200);
    assert!(d.host.store.0.lock().unwrap().get(&format!("items/{id}.json")).is_none());
    // user verification without a master password: a code shown in the Commonty app
    assert_eq!(call(&d, "POST", "/api/accounts/request-otp", Some(&token), None).0, 200);
    let code = d.host.codes.lock().unwrap().last().unwrap().clone();
    assert_eq!(post_json(&d, "/api/accounts/verify-otp", Some(&token), &json!({ "OTP": "000000x" })).0, 400);
    assert_eq!(call(&d, "POST", "/api/accounts/request-otp", Some(&token), None).0, 200);
    let code2 = d.host.codes.lock().unwrap().last().unwrap().clone();
    assert_ne!(code, "");
    assert_eq!(post_json(&d, "/api/accounts/verify-otp", Some(&token), &json!({ "OTP": code2 })).0, 200);
}

// passwords.md, Threats: someone at an unlocked computer (`window_ends`):
// when the time passes or Commonty locks, every token is refused, refresh
// is refused, and every connected app is told to log out
#[test]
fn window_ends() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let refresh = answer["refresh_token"].as_str().unwrap().to_string();
    assert_eq!(get(&d, "/api/sync", Some(&token)).0, 200);
    // a hub connection, as the extension keeps one
    let mut ws = hub(&d, &token);
    d.p.locked();
    assert_eq!(get(&d, "/api/sync", Some(&token)).0, 401);
    let form = format!("grant_type=refresh_token&client_id=cli&refresh_token={}", enc(&refresh));
    d.p.unlocked();
    let (s, r) = call(&d, "POST", "/identity/connect/token", None, Some(("application/x-www-form-urlencoded", form.into_bytes())));
    assert_eq!((s, r["error"].as_str()), (400, Some("invalid_grant")));
    assert_eq!(get(&d, "/api/sync", Some(&token)).0, 401, "not back after the unlock: the PIN step again");
    // the hub said LogOut (type 11) and closed
    let mut said = Vec::new();
    loop {
        match ws.read() {
            Ok(tungstenite::Message::Binary(b)) => said.extend_from_slice(&b),
            Ok(tungstenite::Message::Close(_)) | Err(_) => break,
            Ok(_) => {}
        }
    }
    assert!(said.windows(6).any(|w| w == [0xa4, b'T', b'y', b'p', b'e', 11]), "LogOut sent: {said:?}");
}

fn hub(d: &Device, token: &str) -> tungstenite::WebSocket<rustls::StreamOwned<rustls::ClientConnection, TcpStream>> {
    let s = connect(d);
    let url = format!("wss://127.0.0.1:{}{}/notifications/hub?access_token={}", d.port, d.base, token);
    let (mut ws, resp) = tungstenite::client::client(url, s).unwrap();
    assert_eq!(resp.status(), 101);
    ws.send(tungstenite::Message::text("{\"protocol\":\"messagepack\",\"version\":1}\u{1e}")).unwrap();
    match ws.read().unwrap() {
        tungstenite::Message::Text(t) => assert_eq!(t.as_str(), "{}\u{1e}"),
        m => panic!("{m:?}"),
    }
    ws
}

// passwords.md, Push and live changes: a change on another device (a sync)
// reaches a connected app as SyncVault (type 5)
#[test]
fn hub_tells_of_changes() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let mut ws = hub(&d, &token);
    let id = commonty_passwords::keys::uuid();
    d.host.store.put(&format!("items/{id}.json"), json!({ "id": id, "type": 2, "name": "from the phone", "secureNote": { "type": 0 } }).to_string().as_bytes()).unwrap();
    d.p.synced();
    loop {
        if let tungstenite::Message::Binary(b) = ws.read().unwrap() {
            if b.windows(6).any(|w| w == [0xa4, b'T', b'y', b'p', b'e', 5]) {
                break;
            }
        }
    }
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    assert_eq!(sync["ciphers"].as_array().unwrap().len(), 1);
}

// passwords.md, Threats: an unexpected Bitwarden app signing in
// (`new_client_needs_pin`): with Passwords already open, another app's
// sign-in still waits for the PIN step, and a refused one gets nothing
#[test]
fn new_client_needs_pin() {
    let d = device();
    let (s, _) = sign_in(&d, approve);
    assert_eq!(s, 200);
    let (_, asked) = post_json(&d, "/sso/ask", None, &json!({ "clientId": "cli", "redirectUri": "http://localhost:8066", "state": "s2", "codeChallenge": challenge() }));
    let id = asked["id"].as_str().unwrap();
    assert_eq!(get(&d, &format!("/sso/wait?id={}", enc(id)), None).1["state"], "waiting", "open is not approved");
    d.p.api().unwrap().refuse(id);
    assert_eq!(get(&d, &format!("/sso/wait?id={}", enc(id)), None).1["state"], "refused");
    // a sign-in this server does not take: a web page's redirect
    let (s, _) = post_json(&d, "/sso/ask", None, &json!({ "clientId": "browser", "redirectUri": "https://evil.example/sso-connector.html", "state": "s", "codeChallenge": challenge() }));
    assert_eq!(s, 400);
    assert_eq!(d.p.status().signed_in.len(), 1);
}

// passwords.md, Threats: a stolen device, locked (`locked_device_has_no_keys`):
// with Commonty locked the server answers nothing but 401, the sign-in
// pages included, and Passwords cannot be opened
#[test]
fn locked_device_has_no_keys() {
    let d = device();
    d.p.locked();
    let (s, _) = post_json(&d, "/sso/ask", None, &json!({ "clientId": "cli", "redirectUri": "http://localhost:8065", "state": "st", "codeChallenge": challenge() }));
    assert_eq!(s, 401);
    for path in ["/api/sync", "/key-connector/user-keys", "/api/accounts/profile"] {
        assert_eq!(get(&d, path, Some("anything")).0, 401, "{path}");
    }
    assert!(d.p.open(None, 60).is_err(), "locked: the keys are not opened");
}

// passwords.md, Threats: ETH Zurich's malicious-server attacks
// (`keys_never_from_storage`): key material and KDF answers come only from
// the device's own key file; a stored record naming key fields is refused
// at load, and an app's item carrying them is refused
#[test]
fn keys_never_from_storage() {
    let d = device();
    let evil = commonty_passwords::keys::uuid();
    d.host.store.put(&format!("items/{evil}.json"), json!({ "id": evil, "type": 1, "name": "x", "key": "2.AAAA", "kdfIterations": 1 }).to_string().as_bytes()).unwrap();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    assert!(sync["ciphers"].as_array().unwrap().is_empty(), "a record with key fields is never shown");
    // the KDF answer is fixed here, never read from storage
    let (_, pre) = post_json(&d, "/identity/accounts/prelogin", None, &json!({ "email": "ana@commonty.org" }));
    assert_eq!(pre["kdfIterations"], 600000);
    let user = user_key(&d, &answer);
    let mut sent = cipher::seal(&json!({ "type": 1, "name": "x", "masterKey": "AAAA" }), &user).unwrap();
    sent["masterKey"] = "AAAA".into();
    assert_eq!(post_json(&d, "/api/ciphers", Some(&token), &sent).0, 400);
}

// the pages a sign-in shows answer before and after the lock, and refuse
// web pages' framing and scripts from elsewhere
#[test]
fn pages() {
    let d = device();
    for path in ["/", "/sso-connector.html", "/identity/connect/authorize?client_id=mobile"] {
        let mut s = connect(&d);
        s.write_all(format!("GET {}{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n", d.base, d.port).as_bytes()).unwrap();
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        assert!(out.starts_with("HTTP/1.1 200"), "{path}: {out}");
        assert!(out.contains("frame-ancestors 'none'") && out.contains("<html"), "{path}");
    }
    let (_, config) = get(&d, "/api/config", None);
    assert!(config["environment"].get("cloudRegion").is_none(), "no region switch");
    assert!(config.get("communication").is_none());
}

// security review, 2026-12-20: a new sign-in approved while Passwords is
// already open still runs the key store's check; a failed check approves
// nothing, and the keys made once are the ones read back afterwards
#[test]
fn approve_always_checks() {
    let d = device();
    let (s, _) = sign_in(&d, approve);
    assert_eq!(s, 200);
    assert!(d.p.status().open);
    let made = d.kept.lock().unwrap().clone();
    assert!(made.is_some(), "the keys made at the first PIN step were kept");
    let (_, asked) = post_json(&d, "/sso/ask", None, &json!({ "clientId": "cli", "redirectUri": "http://localhost:8067", "state": "s3", "codeChallenge": challenge() }));
    let id = asked["id"].as_str().unwrap().to_string();
    let checks = Mutex::new(0);
    let r = d.p.approve(&id, 60, || { *checks.lock().unwrap() += 1; Err("wrong PIN".into()) }, |_| Ok(()));
    assert!(r.is_err());
    assert_eq!(*checks.lock().unwrap(), 1, "checked though Passwords is open");
    assert_eq!(get(&d, &format!("/sso/wait?id={}", enc(&id)), None).1["state"], "waiting", "a failed check approves nothing");
    d.p.approve(&id, 60, || { *checks.lock().unwrap() += 1; Ok(made.clone()) }, |_| panic!("no new keys while open")).unwrap();
    assert_eq!(*checks.lock().unwrap(), 2);
    assert_eq!(get(&d, &format!("/sso/wait?id={}", enc(&id)), None).1["state"], "approved");
}

// security review, 2026-12-20: the window ends at its time with no request
// coming: a timer closes Passwords and tells the app
#[test]
fn window_closes_on_its_timer() {
    let d = device();
    let keys = commonty_passwords::keys::DeviceKeys::new().unwrap();
    let api = d.p.api().unwrap().clone();
    api.open(keys, Some(std::time::Instant::now() + Duration::from_millis(300))).unwrap();
    assert!(api.open_now());
    let t = std::time::Instant::now();
    while api.open_now() {
        assert!(t.elapsed() < Duration::from_secs(5), "never closed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(*d.host.closed.lock().unwrap(), 1, "the app was told");
    // a close and a new open cancel the old timer
    let keys = commonty_passwords::keys::DeviceKeys::new().unwrap();
    api.open(keys, Some(std::time::Instant::now() + Duration::from_millis(200))).unwrap();
    api.close();
    let keys = commonty_passwords::keys::DeviceKeys::new().unwrap();
    api.open(keys, None).unwrap();
    std::thread::sleep(Duration::from_millis(600));
    assert!(api.open_now(), "the old timer did not close the new opening");
}

// the Passwords screen's reads and writes: the same records, only while
// open, and a change made there reaches a connected app as SyncVault
#[test]
fn screen_reads_and_writes() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    assert!(api.screen(&json!({ "do": "items" })).is_err(), "closed: nothing");
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let mut ws = hub(&d, &token);
    let made = api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "Bank", "login": { "username": "ana", "password": "p" } } })).unwrap();
    let id = made["id"].as_str().unwrap().to_string();
    loop {
        if let tungstenite::Message::Binary(b) = ws.read().unwrap() {
            if b.windows(6).any(|w| w == [0xa4, b'T', b'y', b'p', b'e', 5]) {
                break;
            }
        }
    }
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(list["items"][0]["login"]["password"], "p");
    assert_eq!(list["items"][0]["editable"], true);
    let mut changed = made.clone();
    changed["name"] = "Bank 2".into();
    api.screen(&json!({ "do": "save", "item": changed, "revisionDate": made["revisionDate"] })).unwrap();
    let f = api.screen(&json!({ "do": "folder", "name": "Money" })).unwrap();
    assert_eq!(f["name"], "Money");
    api.screen(&json!({ "do": "trash", "id": id, "on": true })).unwrap();
    api.screen(&json!({ "do": "purge", "id": id })).unwrap();
    assert!(api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().is_empty());
    assert!(api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "x", "key": "2.AAAA" } })).is_err(), "never keys");
}

// the browser extension's two reads (extension.md): titles without a secret
// for the browser's site, one login's values after a press, and a browser
// that asks for one after another is stopped (a_rush_is_stopped)
#[test]
fn a_browser_gets_one_sites_login_and_a_rush_is_stopped() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let fits = |o: &str| api.screen(&json!({ "do": "fits", "origin": o }));
    assert!(fits("https://a.example").is_err(), "closed: nothing");
    sign_in(&d, approve);
    let ids: Vec<String> = (0..12).map(|i| {
        let item = json!({ "type": 1, "name": format!("Shop {i}"), "login": { "username": "ana", "password": format!("p{i}"), "uris": [{ "uri": "https://shop.example" }] } });
        api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string()
    }).collect();
    let v = fits("https://shop.example").unwrap();
    assert_eq!(v["logins"].as_array().unwrap().len(), 12);
    assert!(!v.to_string().contains("\"p3\"") && !v.to_string().contains("password"));
    assert_eq!(fits("https://other.example").unwrap()["logins"], json!([]));
    let fill = |o: &str, id: &str| api.screen(&json!({ "do": "fill", "origin": o, "id": id }));
    assert!(fill("https://other.example", &ids[0]).is_err());
    for (i, id) in ids.iter().take(10).enumerate() {
        assert_eq!(fill("https://shop.example", id).unwrap()["password"], format!("p{i}"));
    }
    assert!(fill("https://shop.example", &ids[10]).unwrap_err().contains("wait"));
    assert!(fill("https://shop.example", &ids[2]).is_ok(), "one filled already goes on");
    // different sites: thirty a minute, then the person is asked, and a no holds
    for i in 0..28 {
        assert!(fits(&format!("https://{i}.example")).unwrap()["logins"].is_array(), "{i}");
    }
    assert_eq!(fits("https://more.example").unwrap(), json!({ "ask": { "what": "sites", "most": 30 } }));
    assert!(fits("https://shop.example").unwrap()["logins"].is_array(), "one asked about already goes on");
    let answered = |v: Value| api.screen(&v).unwrap();
    answered(json!({ "do": "answered", "what": "sites", "yes": true }));
    assert!(fits("https://more.example").unwrap()["logins"].is_array());
}

// a site's QR picture (extension.md): whose codes it sets up is told, the key
// never, and a login keeps them after the second press alone, once
#[test]
fn a_picture_adds_codes_to_a_login_without() {
    use base64::Engine;
    let picture = |words: &str| {
        let q = qrcode::QrCode::new(words).unwrap();
        let (n, c) = (q.width(), q.to_colors());
        let bits: Vec<u8> = c.chunks(n).flat_map(|row| row.chunks(8).map(|b| b.iter().enumerate().fold(0, |v, (i, m)| v | if *m == qrcode::Color::Dark { 128 >> i } else { 0 })).collect::<Vec<u8>>()).collect();
        (n, base64::engine::general_purpose::STANDARD.encode(bits))
    };
    let d = device();
    let api = d.p.api().unwrap().clone();
    let key = "otpauth://totp/Shop:ana?secret=GEZDGNBVGY3TQOJQ&issuer=Shop";
    let ask = |id: &str, words: &str, keep: bool| {
        let (n, dots) = picture(words);
        api.screen(&json!({ "do": "picture", "origin": "https://shop.example", "id": id, "wide": n, "high": n, "dots": dots, "keep": keep }))
    };
    assert!(ask("a", key, true).is_err(), "closed: nothing");
    sign_in(&d, approve);
    let item = json!({ "type": 1, "name": "Shop", "login": { "username": "ana", "password": "p", "uris": [{ "uri": "https://shop.example" }] } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string();
    let kept = || api.screen(&json!({ "do": "items" })).unwrap()["items"][0]["login"].clone();
    for keep in [false, true] {
        assert_eq!(ask(&id, "https://shop.example/a?secret=GEZDGNBV", keep).unwrap(), json!({ "read": false }), "no other words are told");
    }
    assert_eq!(ask(&id, key, false).unwrap(), json!({ "read": true, "site": "Shop", "account": "ana" }));
    assert!(kept()["totp"].as_str().unwrap_or_default().is_empty(), "looked at, not kept");
    assert_eq!(ask(&id, key, true).unwrap(), json!({ "id": id }));
    assert_eq!((kept()["totp"].as_str(), kept()["password"].as_str()), (Some(key), Some("p")));
    // another picture never takes the place of what is there
    assert!(ask(&id, "otpauth://totp/x?secret=MFRGGZDF", true).unwrap_err().contains("already"));
    assert_eq!(kept()["totp"], key);
}

// a login that asks for the PIN each time (extension.md): listed and marked,
// given once after the PIN, to the site it was given for
#[test]
fn a_pin_login_is_given_once_after_the_pin() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let item = json!({ "type": 1, "name": "Bank", "reprompt": 1, "login": { "username": "ana", "password": "p", "uris": [{ "uri": "https://bank.example" }] } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string();
    let fill = |o: &str| api.screen(&json!({ "do": "fill", "origin": o, "id": id }));
    let pin = |o: &str, yes: bool| api.screen(&json!({ "do": "answered", "what": "pin", "yes": yes, "origin": o, "id": id })).unwrap();
    let asked = json!({ "ask": { "what": "pin", "name": "Bank", "site": "bank.example" } });
    assert!(fill("https://evil.example").is_err(), "another site is not even asked about");
    assert_eq!(fill("https://bank.example").unwrap(), asked);
    pin("https://bank.example", false);
    assert_eq!(fill("https://bank.example").unwrap(), asked, "a no gives nothing");
    pin("https://bank.example", true);
    assert_eq!(fill("https://bank.example").unwrap()["password"], "p");
    assert_eq!(fill("https://bank.example").unwrap(), asked, "asked again the next time");
}

// a card (extension.md): for any site, so the person is asked every time, and
// only the parts the form shows are given
#[test]
fn a_card_is_given_after_a_yes_each_time() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let item = json!({ "type": 3, "name": "Visa", "reprompt": 1, "card": { "cardholderName": "Ana", "number": "4111111111111111", "expMonth": "8", "expYear": "2030", "code": "123" } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string();
    let list = |o: &str, kind: &str| api.screen(&json!({ "do": "details", "origin": o, "kind": kind }));
    let give = |o: &str| api.screen(&json!({ "do": "detail", "origin": o, "id": id, "parts": ["cardNumber", "expiry"] }));
    let answer = |what: &str, o: &str, yes: bool| api.screen(&json!({ "do": "answered", "what": what, "yes": yes, "origin": o, "id": id, "parts": ["cardNumber", "expiry"] })).unwrap();
    let shop = "https://shop.example";
    assert_eq!(list(shop, "card").unwrap()["details"][0], json!({ "id": id, "name": "Visa", "about": "\u{2022}\u{2022}\u{2022}\u{2022} 1111", "asks": true }));
    assert_eq!(list(shop, "address").unwrap(), json!({ "details": [] }));
    assert!(list(shop, "login").is_err());
    assert_eq!(list("http://shop.example", "card").unwrap(), json!({ "details": [] }));
    assert!(give("http://shop.example").is_err());
    let asked = json!({ "ask": { "what": "details", "gives": ["number", "expiry date"], "name": "Visa", "site": "shop.example", "inside": null, "card": true, "pin": true } });
    assert_eq!(give(shop).unwrap(), asked);
    answer("details", "https://other.example", true);
    assert_eq!(give(shop).unwrap(), asked, "a yes for another site is none");
    answer("details", shop, true);
    assert_eq!(give(shop).unwrap(), json!({ "cardNumber": "4111111111111111", "month": "08", "year": "2030" }));
    assert_eq!(give(shop).unwrap(), asked, "asked again the next time");
    // a yes to two parts is none to three, nor for another port of the site
    answer("details", shop, true);
    assert_eq!(api.screen(&json!({ "do": "detail", "origin": shop, "id": id, "parts": ["cardNumber", "expiry", "cardCode"] })).unwrap()["ask"]["gives"], json!(["number", "expiry date", "security code"]));
    answer("details", "https://shop.example:8443", true);
    assert_eq!(give(shop).unwrap(), asked);
    // a no: nothing given, and not asked again for a while; another site is
    answer("details", shop, false);
    assert!(give(shop).unwrap_err().contains("wait a minute"));
    assert!(give("https://other.example").unwrap()["ask"].is_object());
    // and never as a login
    assert!(api.screen(&json!({ "do": "fill", "origin": shop, "id": id, "near": true })).is_err());
}

// a passkey made for a site (extension.md): in the vault before the site gets
// its answer, in that person's login or a new one, and after the PIN where the
// site wants the person proven
#[test]
fn a_passkey_made_is_kept_first() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let item = json!({ "type": 1, "name": "Library", "login": { "username": "ana", "password": "made-up", "uris": [{ "uri": "https://library.example" }] } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string();
    let ask = |over: Value| {
        let mut a = json!({ "do": "makePasskey", "origin": "https://library.example", "rp": "library.example", "user": "ana", "display": "Ana", "handle": "dXNlcg", "challenge": "bWFkZS11cC1jaGFsbGVuZ2UtMTIz", "id": id });
        a.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
        api.screen(&a)
    };
    let logins = || api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().clone();
    let place = ask(json!({ "do": "newPasskey" })).unwrap();
    assert_eq!(place, json!({ "into": { "id": id, "name": "Library", "asks": false } }));
    let v = ask(json!({})).unwrap();
    let kept = &logins()[0]["login"];
    assert_eq!((kept["password"].as_str(), kept["fido2Credentials"].as_array().unwrap().len()), (Some("made-up"), 1), "what was there stays");
    assert!(!v.to_string().contains(kept["fido2Credentials"][0]["keyValue"].as_str().unwrap()));
    // it is the one the site may ask for from now on
    let asked = api.screen(&json!({ "do": "passkeys", "origin": "https://library.example", "rp": "library.example", "allow": [v["id"]] })).unwrap();
    assert_eq!(asked["logins"][0]["id"], id.as_str());
    assert!(ask(json!({ "have": [v["id"]] })).is_err(), "it has it already");
    // not the login that was shown; not for another site's name, one under its
    // own, or one that others have names under: nothing is kept
    assert!(ask(json!({ "id": "new" })).is_err());
    for (origin, rp) in [("https://evil.example", "library.example"), ("https://library.example", "www.library.example"), ("https://library.example", "example"), ("https://library.github.io", "github.io")] {
        for what in ["newPasskey", "makePasskey"] {
            assert!(ask(json!({ "do": what, "origin": origin, "rp": rp })).unwrap_err().contains("may not"), "{what}: {origin} for {rp}");
        }
    }
    assert_eq!((logins().len(), logins()[0]["login"]["fido2Credentials"].as_array().unwrap().len()), (1, 1));
    // the person proven: by the PIN for this very request
    let ben = |challenge: &str| ask(json!({ "user": "ben", "id": "new", "verify": true, "challenge": challenge }));
    let (one, two) = ("b25lLW1hZGUtdXAtY2hhbGxlbmdl", "dHdvLW1hZGUtdXAtY2hhbGxlbmdl");
    assert_eq!(ben(one).unwrap(), json!({ "ask": { "what": "newPasskey", "name": "library.example", "site": "library.example" } }));
    api.screen(&json!({ "do": "answered", "what": "newPasskey", "yes": true, "origin": "https://library.example", "id": "new", "challenge": one })).unwrap();
    assert!(ben(two).unwrap()["ask"].is_object(), "another request asks again");
    assert_eq!(logins().len(), 1);
    api.screen(&json!({ "do": "answered", "what": "newPasskey", "yes": true, "origin": "https://library.example", "id": "new", "challenge": two })).unwrap();
    assert!(ben(two).unwrap()["public"].is_string());
    assert_eq!(logins().len(), 2);
    // the PIN to make one is not the PIN to sign in with it, nor the other way
    // round: the site may use the same challenge again at once
    let same = "c2FtZS1tYWRlLXVwLWNoYWxsZW5nZQ";
    let yes = |what: &str| api.screen(&json!({ "do": "answered", "what": what, "yes": true, "origin": "https://library.example", "id": id, "challenge": same })).unwrap();
    let make = || ask(json!({ "verify": true, "challenge": same })).unwrap();
    let key = logins().iter().find(|r| r["id"] == id.as_str()).unwrap()["login"]["fido2Credentials"][0]["credentialId"].clone();
    let sign = || api.screen(&json!({ "do": "passkey", "origin": "https://library.example", "rp": "library.example", "allow": [], "challenge": same, "verify": true, "id": id, "passkey": key })).unwrap();
    yes("newPasskey");
    assert!(make()["public"].is_string());
    assert!(sign()["ask"].is_object(), "made with the PIN, and signed in without one");
    yes("newPasskey");
    assert!(sign()["ask"].is_object(), "the PIN to make one, used to sign in");
    yes("passkey");
    assert!(make()["ask"].is_object(), "the PIN to sign in, used to make one");
    yes("passkey");
    assert!(sign()["signature"].is_string());
    // from a page under the site, for the site: the PIN's question names what it is for
    let www = ask(json!({ "origin": "https://www.library.example", "user": "cat", "id": "new", "verify": true })).unwrap();
    assert_eq!(www["ask"]["site"], "library.example");
}

// a passkey (extension.md): only the site itself or one under its name is
// answered; "the person is proven" is said only after the PIN for that one
// request; and one that counts is kept with its new count
#[test]
fn a_passkey_signs_for_its_site_and_says_proven_only_after_the_pin() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as URL;
    use p256::pkcs8::EncodePrivateKey;
    let d = device();
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let key = p256::ecdsa::SigningKey::from_slice(&[7u8; 32]).unwrap();
    let kept = json!({ "credentialId": "0f0e0d0c-0b0a-4908-8706-050403020100", "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256",
        "keyValue": URL.encode(key.to_pkcs8_der().unwrap().as_bytes()), "rpId": "bank.example", "userHandle": "dXNlcg", "userName": "ana", "counter": "5", "discoverable": "true",
        "creationDate": "2026-12-01T00:00:00.000Z" });
    let item = json!({ "type": 1, "name": "Bank", "login": { "username": "ana", "password": "p", "uris": [{ "uri": "https://bank.example" }], "fido2Credentials": [kept] } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].as_str().unwrap().to_string();
    let (one, two) = ("bWFkZS11cC1jaGFsbGVuZ2UtMTIz", "b3RoZXItY2hhbGxlbmdlLTEyMw");
    let ask = |what: &str, origin: &str, challenge: &str, verify: bool| {
        api.screen(&json!({ "do": what, "origin": origin, "rp": "bank.example", "challenge": challenge, "verify": verify, "id": id, "passkey": "0f0e0d0c-0b0a-4908-8706-050403020100" }))
    };
    for lie in ["https://evil.example", "https://bank.example.evil.example", "http://bank.example"] {
        assert_eq!(ask("passkeys", lie, one, false).unwrap(), json!({ "logins": [] }), "{lie}");
        assert!(ask("passkey", lie, one, false).is_err(), "{lie}");
    }
    assert_eq!(ask("passkeys", "https://www.bank.example", one, false).unwrap()["logins"].as_array().unwrap().len(), 1);
    // what the site reads: whether the person was there, or proven, and the count
    let flags = |v: Value| {
        let data = URL.decode(v["data"].as_str().unwrap()).unwrap();
        (data[32] & 5, u32::from_be_bytes(data[33..37].try_into().unwrap()))
    };
    assert_eq!(flags(ask("passkey", "https://bank.example", one, false).unwrap()), (1, 6));
    let pin = json!({ "ask": { "what": "passkey", "name": "Bank", "site": "bank.example" } });
    let given = |challenge: &str, yes: bool| api.screen(&json!({ "do": "answered", "what": "passkey", "yes": yes, "origin": "https://bank.example", "id": id, "challenge": challenge })).unwrap();
    assert_eq!(ask("passkey", "https://bank.example", one, true).unwrap(), pin);
    given(one, false);
    assert_eq!(ask("passkey", "https://bank.example", one, true).unwrap(), pin, "a no signs nothing");
    given(one, true);
    assert_eq!(ask("passkey", "https://bank.example", two, true).unwrap(), pin, "not for another request");
    given(one, true);
    assert_eq!(flags(ask("passkey", "https://bank.example", one, true).unwrap()), (5, 7));
    assert_eq!(ask("passkey", "https://bank.example", one, true).unwrap(), pin, "once");
    // and a PIN given to fill a form is none for a passkey
    api.screen(&json!({ "do": "answered", "what": "pin", "yes": true, "origin": "https://bank.example", "id": id })).unwrap();
    assert_eq!(ask("passkey", "https://bank.example", one, true).unwrap(), pin);
    let items = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(items["items"][0]["login"]["fido2Credentials"][0]["counter"], "7");
}

// a login sent in a browser (extension.md): kept once, its old password kept
// with it, none for another site, and a rush of them stopped
#[test]
fn a_browser_keeps_a_login_and_never_loses_a_password() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let ask = |what: &str, more: Value| {
        let mut v = json!({ "do": what, "origin": "https://shop.example", "user": "ana", "password": "one" });
        v.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        api.screen(&v)
    };
    assert!(ask("keep", json!({})).is_err(), "closed: nothing");
    sign_in(&d, approve);
    assert_eq!(ask("known", json!({})).unwrap()["state"], "new");
    // the person's own folders are named for a new one, and it goes into the one picked
    assert_eq!(ask("known", json!({})).unwrap()["folders"], json!([]));
    let folder = |name: &str| api.screen(&json!({ "do": "folder", "name": name })).unwrap()["id"].as_str().unwrap().to_string();
    let (work, home) = (folder("Work"), folder("home"));
    assert_eq!(ask("known", json!({})).unwrap()["folders"], json!([{ "id": home, "name": "home" }, { "id": work, "name": "Work" }]));
    assert_eq!(ask("folders", json!({})).unwrap(), json!({ "folders": [{ "id": home, "name": "home" }, { "id": work, "name": "Work" }] }), "for one typed in the popup too");
    assert!(ask("folders", json!({ "origin": "null" })).is_err());
    let made = ask("keep", json!({ "name": "Shop", "folder": home })).unwrap();
    let id = made["id"].as_str().unwrap();
    assert_eq!(made, json!({ "id": id }), "nothing else is answered");
    assert_eq!(ask("known", json!({})).unwrap()["state"], "same");
    assert!(ask("keep", json!({})).is_err(), "no doubles");
    let two = ask("known", json!({ "password": "two" })).unwrap();
    assert_eq!((&two["logins"][0]["id"], &two["folders"]), (&json!(id), &Value::Null), "no folder is named but for a new one");
    assert!(ask("keep", json!({ "password": "two", "id": id, "origin": "https://other.example" })).is_err());
    ask("keep", json!({ "password": "two", "id": id })).unwrap();
    let items = api.screen(&json!({ "do": "items" })).unwrap();
    let r = items["items"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap().clone();
    assert_eq!((&r["login"]["password"], &r["passwordHistory"][0]["password"], &r["name"]), (&json!("two"), &json!("one"), &json!("Shop")));
    assert_eq!(r["folderId"], home.as_str());
    // one deleted since it was named: the login is saved all the same
    api.screen(&json!({ "do": "deleteFolder", "id": work })).unwrap();
    // pasted on a site: whose password it is, where that is another's, and a few times a minute
    let pasted = |origin: &str, password: &str| api.screen(&json!({ "do": "elsewhere", "origin": origin, "password": password }));
    ask("keep", json!({ "user": "long", "password": "made-up-shop", "name": "Shop" })).unwrap();
    assert_eq!(pasted("https://evil.example", "made-up-shop").unwrap(), json!({ "of": { "name": "Shop", "site": "shop.example" } }));
    assert_eq!(pasted("https://shop.example", "made-up-shop").unwrap(), json!({ "of": null }));
    assert!(pasted("not a site", "made-up-shop").is_err());
    let held = (0..12).map(|i| pasted("https://evil.example", &format!("made-up-{i}"))).filter(|r| r.is_err()).count();
    assert_eq!(held, 4, "ten in all, whatever the site");
    let late = ask("keep", json!({ "user": "late", "folder": work })).unwrap();
    let items = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(items["items"].as_array().unwrap().iter().find(|r| r["id"] == late["id"]).unwrap()["folderId"], Value::Null);
    for i in 0..6 {
        ask("keep", json!({ "user": format!("u{i}") })).unwrap();
    }
    assert!(ask("keep", json!({ "user": "last" })).unwrap_err().contains("wait"));
}

// A folder deleted on one device while another changed an entry in it: the
// entry still names it, and every later save of it goes through, in no folder
#[test]
fn an_entry_whose_folder_is_gone_can_still_be_saved() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, answer) = sign_in(&d, approve);
    let (token, user) = (answer["access_token"].as_str().unwrap().to_string(), user_key(&d, &answer));
    let gone = "77777777-7777-4777-8777-777777777777";
    let id = api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "Shop", "login": { "username": "ana", "password": "one", "uris": [{ "uri": "https://shop.example", "match": null }] } } })).unwrap()["id"].as_str().unwrap().to_string();
    let entry = || api.screen(&json!({ "do": "items" })).unwrap()["items"][0].clone();
    let orphan = || {
        let name = format!("items/{id}.json");
        let mut r: Value = serde_json::from_slice(&d.host.store.get(&name).unwrap()).unwrap();
        r["folderId"] = gone.into();
        d.host.store.put(&name, &serde_json::to_vec(&r).unwrap()).unwrap();
        api.synced();
        assert_eq!(entry()["folderId"], gone);
    };
    // the screen
    orphan();
    let mut r = entry();
    r["notes"] = "changed".into();
    api.screen(&json!({ "do": "save", "item": r, "revisionDate": r["revisionDate"] })).unwrap();
    assert_eq!((&entry()["folderId"], &entry()["notes"]), (&Value::Null, &json!("changed")));
    // the browser
    orphan();
    api.screen(&json!({ "do": "keep", "origin": "https://shop.example", "user": "ana", "password": "two", "id": id })).unwrap();
    assert_eq!((&entry()["folderId"], &entry()["login"]["password"]), (&Value::Null, &json!("two")));
    // a Bitwarden app: the whole entry, and only its star
    orphan();
    let mut sent = cipher::seal(&json!({ "type": 1, "name": "Shop 3", "login": { "password": "three" } }), &user).unwrap();
    sent["folderId"] = gone.into();
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}"), &token, &sent).0, 200);
    assert_eq!((&entry()["folderId"], &entry()["name"]), (&Value::Null, &json!("Shop 3")));
    orphan();
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}/partial"), &token, &json!({ "folderId": gone, "favorite": true })).0, 200);
    assert_eq!((&entry()["folderId"], &entry()["favorite"]), (&Value::Null, &json!(true)));
    // what is no folder at all is still refused
    let mut r = entry();
    r["folderId"] = json!(7);
    assert!(api.screen(&json!({ "do": "save", "item": r })).is_err());
}

// A password changed on the screen: the one before stays with the entry, on
// top of its older ones, whatever the page sends of them; no other change does that
#[test]
fn the_password_before_stays_with_the_entry() {
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let save = |item: &Value| api.screen(&json!({ "do": "save", "item": item })).unwrap();
    let older = |r: &Value| r["passwordHistory"].as_array().map(|l| l.iter().map(|h| h["password"].as_str().unwrap().to_string()).collect::<Vec<_>>()).unwrap_or_default();
    let mut r = save(&json!({ "type": 1, "name": "Bank", "login": { "username": "ana", "password": "one" } }));
    assert!(older(&r).is_empty());
    r["login"]["password"] = "two".into();
    r = save(&r);
    assert_eq!(older(&r), ["one"]);
    assert!(r["passwordHistory"][0]["lastUsedDate"].is_string() && r["login"]["passwordRevisionDate"].is_string());
    r["name"] = "Bank 2".into();
    r = save(&r);
    assert_eq!(older(&r), ["one"], "another change adds none");
    r["login"]["password"] = "three".into();
    r["passwordHistory"] = Value::Null;
    r = save(&r);
    assert_eq!(older(&r), ["two", "one"]);
    r["login"]["password"] = "".into();
    r = save(&r);
    assert_eq!(older(&r), ["three", "two", "one"], "taken out is a change too");
    // in a shared folder the same
    let fam = "11111111-aaaa-4aaa-8aaa-111111111111";
    let share = |item: &Value| api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": item, "revisionDate": item["revisionDate"] })).unwrap();
    let mut s = share(&json!({ "type": 1, "name": "Hulu", "login": { "password": "h" } }));
    s["login"]["password"] = "i".into();
    assert_eq!(older(&share(&s)), ["h"]);
}

// Trash (passwords.md, Records in storage). `days` later is played by moving
// what storage holds as far into the past
const DAY: i64 = 86_400_000;

fn trashed(store: &dyn Store, n: u32, days_ago: Option<i64>) -> String {
    use commonty_passwords::vault::{iso, now_ms};
    let (id, att) = (format!("{n:08}-0000-4000-8000-000000000000"), "ab".repeat(16));
    let ago = |days: i64| iso(now_ms() - days * DAY);
    let r = json!({ "id": id, "type": 1, "name": n.to_string(), "login": { "password": "p" }, "creationDate": ago(200), "revisionDate": ago(days_ago.unwrap_or(150)),
        "deletedDate": days_ago.map(ago), "commontyAttachments": [{ "id": att, "fileName": "f", "size": 1 }] });
    store.put(&format!("items/{id}.json"), r.to_string().as_bytes()).unwrap();
    store.put(&format!("files/{id}/{att}"), b"x").unwrap();
    id
}

fn days_pass(store: &dyn Store, days: i64) {
    for s in store.load().unwrap().iter().filter(|s| s.name.starts_with("trash/")) {
        let mut v: Value = serde_json::from_slice(&s.bytes).unwrap();
        for n in v["seen"].as_array_mut().unwrap() {
            n["at"] = (n["at"].as_i64().unwrap() - days * DAY).into();
        }
        store.put(&s.name, v.to_string().as_bytes()).unwrap();
    }
}

fn there(api: &commonty_passwords::api::Api) -> Vec<String> {
    let mut n: Vec<String> = api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap().into()).collect();
    n.sort();
    n
}

fn opened_again(api: &std::sync::Arc<commonty_passwords::api::Api>) {
    api.close();
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    api.empty_trash(commonty_passwords::vault::now_ms());
}

// Threat: an update erases what was long in Trash. An entry 100 days in it is
// there after the first opening, says its day, and goes 30 days later; its
// files wait for what other devices say of them (app/passwords,
// `let_files_go`); what is not in Trash never goes
#[test]
fn an_update_erases_nothing_and_the_thirty_days_begin_then() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    for (n, days) in [(1, Some(100)), (2, Some(31)), (3, None)] {
        trashed(store.as_ref(), n, days);
    }
    let before = commonty_passwords::vault::now_ms();
    opened_again(&api);
    assert_eq!(there(&api), ["1", "2", "3"]);
    let items = api.screen(&json!({ "do": "items" })).unwrap();
    let goes = |n: &str| items["items"].as_array().unwrap().iter().find(|r| r["name"] == n).unwrap()["goes"].as_i64();
    assert!(goes("1").unwrap() >= before + 30 * DAY && goes("1").unwrap() < before + 31 * DAY);
    assert_eq!(goes("3"), None);
    days_pass(store.as_ref(), 29);
    opened_again(&api);
    assert_eq!(there(&api), ["1", "2", "3"], "29 days later");
    days_pass(store.as_ref(), 2);
    opened_again(&api);
    assert_eq!(there(&api), ["3"], "31 days later");
    assert_eq!(store.0.lock().unwrap().keys().filter(|k| k.starts_with("files/")).count(), 3);
    // no note is left of what is gone
    opened_again(&api);
    assert!(!store.0.lock().unwrap().keys().any(|k| k.starts_with("trash/")));
}

// Moved to Trash after a note of it, or changed there, by a version that knows
// nothing of notes: its days begin again. The later of the two dates counts
#[test]
fn what_an_older_version_does_in_trash_never_makes_it_go_sooner() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    trashed(store.as_ref(), 1, Some(100));
    opened_again(&api);
    days_pass(store.as_ref(), 31);
    // out of Trash and in again on a device whose clock is 90 days behind
    trashed(store.as_ref(), 1, Some(90));
    opened_again(&api);
    assert_eq!(there(&api), ["1"], "the note was of the time before");
    days_pass(store.as_ref(), 31);
    // out of Trash and in again, 5 days ago
    trashed(store.as_ref(), 1, Some(5));
    opened_again(&api);
    assert_eq!(there(&api), ["1"]);
    // noted, but in Trash only since 5 days by its own date
    days_pass(store.as_ref(), 31);
    opened_again(&api);
    assert_eq!(there(&api), ["1"]);
}

// Threat: a wrong clock empties Trash. Moved there, or noted, on a device whose
// clock says 2020: once a confirmed time is known, its 30 days begin then. A
// note from the future is none either
#[test]
fn what_a_wrong_clock_wrote_never_makes_it_go_sooner() {
    use commonty_passwords::vault::{now_ms, parse_iso};
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    let now = now_ms();
    let in_2020 = parse_iso("2020-01-01T00:00:00.000Z").unwrap();
    let id = trashed(store.as_ref(), 1, Some((now - in_2020) / DAY));
    trashed(store.as_ref(), 2, Some(1));
    let name = format!("items/{id}.json");
    let mut r: Value = serde_json::from_slice(&store.get(&name).unwrap()).unwrap();
    for wrong in [in_2020, now + 60 * DAY] {
        // each note as that clock would have written it
        r["revisionDate"] = commonty_passwords::vault::iso(wrong).into();
        store.put(&name, r.to_string().as_bytes()).unwrap();
        for (n, id) in [("aaaaaaaa-0000-4000-8000-000000000000", &id), ("bbbbbbbb-0000-4000-8000-000000000000", &"00000002-0000-4000-8000-000000000000".to_string())] {
            let of: Value = serde_json::from_slice(&store.get(&format!("items/{id}.json")).unwrap()).unwrap();
            store.put(&format!("trash/{n}.json"), json!({ "id": n, "seen": [{ "item": id, "revisionDate": of["revisionDate"], "at": wrong }] }).to_string().as_bytes()).unwrap();
        }
        opened_again(&api);
        assert_eq!(there(&api), ["1", "2"], "{wrong}");
        let items = api.screen(&json!({ "do": "items" })).unwrap();
        for i in items["items"].as_array().unwrap() {
            let goes = i["goes"].as_i64().unwrap();
            assert!(goes >= now + 30 * DAY && goes < now + 31 * DAY, "noted anew");
        }
        opened_again(&api);
        assert_eq!(there(&api), ["1", "2"], "the next opening either");
    }
}

// 60 days without a connection: what was noted before them goes when a
// confirmed time is there again; what was moved to Trash meanwhile, noted by
// nobody, is there and its 30 days begin
#[test]
fn after_sixty_days_offline_only_what_was_noted_before_goes() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    trashed(store.as_ref(), 1, Some(65));
    opened_again(&api);
    days_pass(store.as_ref(), 60);
    trashed(store.as_ref(), 2, Some(59));
    api.close();
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    assert_eq!(there(&api), ["1", "2"], "opened while offline: nothing goes");
    opened_again(&api);
    assert_eq!(there(&api), ["2"]);
    days_pass(store.as_ref(), 29);
    opened_again(&api);
    assert_eq!(there(&api), ["2"]);
    days_pass(store.as_ref(), 2);
    opened_again(&api);
    assert!(there(&api).is_empty());
}

// A date that cannot be read, and a note that cannot be written: it stays
#[test]
fn trash_that_cannot_be_dated_stays() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    let id = trashed(store.as_ref(), 1, Some(100));
    let name = format!("items/{id}.json");
    let mut r: Value = serde_json::from_slice(&store.get(&name).unwrap()).unwrap();
    r["deletedDate"] = "long ago".into();
    store.put(&name, r.to_string().as_bytes()).unwrap();
    for _ in 0..2 {
        opened_again(&api);
        days_pass(store.as_ref(), 40);
    }
    assert_eq!(there(&api), ["1"]);
    assert!(api.screen(&json!({ "do": "items" })).unwrap()["items"][0]["goes"].is_null());
}

// Website icons (passwords.md, Website icons; threats: a site that sends the
// device to its own network, an image that is a script, asking again and
// again): fetched once over the device's own connection, cached, refused for
// names that are not public names, redirects into the machine, and SVG
#[test]
fn website_icons() {
    let d = device();
    let get = |path: &str| call(&d, "GET", path, None, None);
    // no sign-in is carried by an image, and none is needed
    let (st, _) = get("/icons/shop.example.com/icon.png");
    assert_eq!(st, 200);
    let n = d.host.icons.asked.lock().unwrap().len();
    assert_eq!(n, 2, "the page, then its icon");
    // cached: the second ask reaches no site
    assert_eq!(get("/icons/shop.example.com/icon.png").0, 200);
    assert_eq!(d.host.icons.asked.lock().unwrap().len(), n);
    // names that are not public names are never asked for
    for bad in ["localhost", "127.0.0.1", "192.168.1.1", "printer.local", "169.254.169.254", "..%2f..%2fetc", "a.b.c%20d"] {
        assert_eq!(get(&format!("/icons/{bad}/icon.png")).0, 404, "{bad}");
    }
    assert_eq!(get("/icons/shop.example.com/other.png").0, 404);
    // a redirect into the machine ends there; the failure is cached too
    assert_eq!(get("/icons/evil.example.org/icon.png").0, 404);
    assert!(!d.host.icons.asked.lock().unwrap().iter().any(|u| u.contains("127.0.0.1")));
    let before = d.host.icons.asked.lock().unwrap().len();
    assert_eq!(get("/icons/evil.example.org/icon.png").0, 404);
    assert_eq!(d.host.icons.asked.lock().unwrap().len(), before, "a failure is remembered");
    // SVG is never served
    assert_eq!(get("/icons/page.example.net/icon.png").0, 404);
    // off: nothing is fetched, nothing is served, even what is cached
    d.host.icons.off.store(true, std::sync::atomic::Ordering::SeqCst);
    let before = d.host.icons.asked.lock().unwrap().len();
    assert_eq!(get("/icons/shop.example.com/icon.png").0, 404);
    assert_eq!(get("/icons/new.example.com/icon.png").0, 404);
    assert_eq!(d.host.icons.asked.lock().unwrap().len(), before);
    assert!(!d._dir.path().join("passwords-icons").exists(), "turned off, nothing stays kept");
}

fn multipart(name: &str, data: &[u8]) -> (String, Vec<u8>) {
    let mut b = format!("--XyZ\r\nContent-Disposition: form-data; name=\"data\"; filename=\"{name}\"\r\nContent-Type: application/octet-stream\r\n\r\n").into_bytes();
    b.extend_from_slice(data);
    b.extend_from_slice(b"\r\n--XyZ--\r\n");
    ("multipart/form-data; boundary=XyZ".to_string(), b)
}

// Attachments (passwords.md, Attachments; threats: a file that is not what
// its announcement said, an upload used twice or for another item, a
// download address kept, a file left behind): the apps' encryption opened
// here, the plain file stored beside the record, sealed again for the app
#[test]
fn attachments() {
    use commonty_passwords::crypto::EncString;
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let make = |name: &str| {
        let sent = cipher::seal(&json!({ "type": 1, "name": name, "login": { "password": "p" } }), &user).unwrap();
        post_json(&d, "/api/ciphers", Some(&token), &sent).1
    };
    let made = make("Bank");
    let id = made["id"].as_str().unwrap().to_string();
    let other = make("Other")["id"].as_str().unwrap().to_string();
    // the item's key is the one the server derives, so an app's request that names
    // an attachment under it can be opened
    let item = user.decrypt_key(made["key"].as_str().unwrap()).unwrap();
    assert!(item == cipher::item_key(&user, &id));

    // announced as the apps do: the name and the attachment's key under the item key
    let plain = b"the file's own bytes \x00\x01\x02".repeat(100);
    let app_key = SymKey::new();
    let announce = |item_id: &str, size: u64, name: String, key: String| {
        post_json(&d, &format!("/api/ciphers/{item_id}/attachment/v2"), Some(&token), &json!({ "fileName": name, "key": key, "fileSize": size }))
    };
    let (s, a) = announce(&id, plain.len() as u64, item.encrypt_text("report.pdf"), item.encrypt_key(&app_key));
    assert_eq!(s, 200, "{a}");
    assert_eq!(a["fileUploadType"], 0);
    let att = a["attachmentId"].as_str().unwrap().to_string();
    let (ct, form) = multipart("blob", &app_key.encrypt(&plain).to_buffer().unwrap());
    let upload = |item_id: &str, att: &str, ct: &str, body: Vec<u8>| call(&d, "POST", &format!("/api/ciphers/{item_id}/attachment/{att}"), Some(&token), Some((ct, body))).0;
    // an upload for another item is refused, and spends the announcement
    assert_eq!(upload(&other, &att, &ct, form.clone()), 404);
    assert_eq!(upload(&id, &att, &ct, form.clone()), 404, "spent");
    // each of these is an announcement of its own
    let fresh = |key: &SymKey| {
        let (_, a) = announce(&id, plain.len() as u64, item.encrypt_text("report.pdf"), item.encrypt_key(key));
        a["attachmentId"].as_str().unwrap().to_string()
    };
    // sealed under a key other than the announced one
    let t = fresh(&SymKey::new());
    assert_eq!(upload(&id, &t, &ct, form.clone()), 400);
    assert_eq!(upload(&id, &t, &ct, form.clone()), 404, "an announcement is spent by its first upload");
    // not a form, a form with no file, a form cut short, a body that is not sealed
    let t = fresh(&app_key);
    assert_eq!(upload(&id, &t, "application/octet-stream", form[..20].to_vec()), 400, "not a form");
    let t = fresh(&app_key);
    assert_eq!(upload(&id, &t, &ct, b"--XyZ\r\nContent-Disposition: form-data; name=\"other\"\r\n\r\nx\r\n--XyZ--\r\n".to_vec()), 400, "no file");
    let t = fresh(&app_key);
    assert_eq!(upload(&id, &t, &ct, form[..form.len() - 30].to_vec()), 400, "cut short");
    let t = fresh(&app_key);
    assert_eq!(upload(&id, &t, &ct, multipart("blob", b"plain bytes").1), 400, "not sealed");
    // the real upload
    let att = fresh(&app_key);
    let path = format!("/api/ciphers/{id}/attachment/{att}");
    assert_eq!(upload(&id, &att, &ct, form.clone()), 200);
    assert_eq!(upload(&id, &att, &ct, form.clone()), 404, "once");

    // stored plain, beside the record, and listed there by name and size
    assert_eq!(d.host.store.0.lock().unwrap().get(&format!("files/{id}/{att}")).cloned().unwrap(), plain);
    let rec = String::from_utf8(d.host.store.0.lock().unwrap().get(&format!("items/{id}.json")).cloned().unwrap()).unwrap();
    assert!(rec.contains("report.pdf") && rec.contains(&att), "{rec}");
    // nothing the loader reads is a file
    assert!(d.host.store.load().unwrap().iter().all(|f| !f.name.starts_with("files/")));

    // the app's list: name and key under the item key
    let (_, got) = get(&d, &format!("/api/ciphers/{id}"), Some(&token));
    let listed = &got["attachments"][0];
    assert_eq!(item.decrypt_text(listed["fileName"].as_str().unwrap()).unwrap().as_str(), "report.pdf");
    assert_eq!(listed["size"], plain.len().to_string());
    let key = item.decrypt_key(listed["key"].as_str().unwrap()).unwrap();
    // an app that edits the item (and sends the list back, or not) leaves the files
    let mut changed = cipher::seal(&json!({ "type": 1, "name": "Bank 2", "login": { "password": "q" } }), &user).unwrap();
    changed["attachments"] = json!([{ "id": "ffffffffffffffffffffffffffffffff", "fileName": "forged" }]);
    changed["commontyAttachments"] = json!([{ "id": "ffffffffffffffffffffffffffffffff", "fileName": "forged", "size": 1 }]);
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}"), &token, &changed).0, 200);
    let (_, got) = get(&d, &format!("/api/ciphers/{id}"), Some(&token));
    assert_eq!((got["attachments"].as_array().unwrap().len(), got["attachments"][0]["id"].as_str()), (1, Some(att.as_str())));

    // a download: an address for one use, the file sealed under the listed key
    let (s, meta) = get(&d, &path, Some(&token));
    assert_eq!(s, 200, "{meta}");
    let url = meta["url"].as_str().unwrap().to_string();
    let tail = url.strip_prefix(&format!("https://127.0.0.1:{}{}", d.port, d.base)).unwrap_or_else(|| panic!("{url}")).to_string();
    let (s, bytes) = raw(&d, "GET", &tail, None, None);
    assert_eq!(s, 200);
    let opened = key.decrypt(&EncString::from_buffer(&bytes).unwrap()).unwrap();
    assert_eq!(opened.as_slice(), plain.as_slice());
    assert_eq!(raw(&d, "GET", &tail, None, None).0, 404, "once");
    assert_eq!(raw(&d, "GET", &format!("/attachments/{id}/{att}?t=00000000000000000000000000000000"), None, None).0, 404);
    assert_eq!(raw(&d, "GET", &format!("/attachments/{id}/{att}"), None, None).0, 404, "no address, no file");
    // an address is for the file it was given for
    let (_, m2) = get(&d, &path, Some(&token));
    let t2 = m2["url"].as_str().unwrap().rsplit("t=").next().unwrap().to_string();
    assert_eq!(raw(&d, "GET", &format!("/attachments/{other}/{att}?t={t2}"), None, None).0, 404);

    // too big is refused when announced
    let (s, _) = announce(&id, commonty_passwords::vault::MOST_ATTACHMENT + 1, item.encrypt_text("big"), item.encrypt_key(&SymKey::new()));
    assert_eq!(s, 400);
    // a name or key that is not under the item's key is refused
    assert_eq!(announce(&id, 1, user.encrypt_text("n"), item.encrypt_key(&SymKey::new())).0, 400);
    assert_eq!(announce("22222222-2222-4222-8222-222222222222", 1, item.encrypt_text("n"), item.encrypt_key(&SymKey::new())).0, 404);

    // taken off: the list empties, and the file waits for what other devices
    // say of it (app/passwords, `let_files_go`); and with the item
    let (s, after) = call(&d, "DELETE", &path, Some(&token), None);
    assert_eq!(s, 200, "{after}");
    assert!(after["cipher"]["attachments"].is_null());
    assert_ne!(get(&d, &path, Some(&token)).0, 200);
    assert!(d.host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att}")));
    // purged with the item
    let (_, a) = announce(&id, 3, item.encrypt_text("again"), item.encrypt_key(&app_key));
    let att2 = a["attachmentId"].as_str().unwrap().to_string();
    let (ct, form) = multipart("blob", &app_key.encrypt(b"abc").to_buffer().unwrap());
    assert_eq!(call(&d, "POST", &format!("/api/ciphers/{id}/attachment/{att2}"), Some(&token), Some((&ct, form))).0, 200);
    assert!(d.host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att2}")));
    assert_eq!(call(&d, "DELETE", &format!("/api/ciphers/{id}"), Some(&token), None).0, 200);
    assert_ne!(get(&d, &format!("/api/ciphers/{id}/attachment/{att2}"), Some(&token)).0, 200);
    assert!(d.host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att2}")));
}

// a file over the loopback servers' usual body limit still goes up, and one
// over the attachment limit does not
#[test]
fn big_attachment() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let made = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 2, "name": "Note", "secureNote": { "type": 0 } }), &user).unwrap()).1;
    let id = made["id"].as_str().unwrap().to_string();
    let item = user.decrypt_key(made["key"].as_str().unwrap()).unwrap();
    let key = SymKey::new();
    let plain = vec![7u8; 9 * 1024 * 1024];
    let (_, a) = post_json(&d, &format!("/api/ciphers/{id}/attachment/v2"), Some(&token), &json!({ "fileName": item.encrypt_text("big.bin"), "key": item.encrypt_key(&key), "fileSize": plain.len() }));
    let att = a["attachmentId"].as_str().unwrap();
    let (ct, form) = multipart("blob", &key.encrypt(&plain).to_buffer().unwrap());
    assert_eq!(call(&d, "POST", &format!("/api/ciphers/{id}/attachment/{att}"), Some(&token), Some((&ct, form))).0, 200);
    assert_eq!(d.host.store.0.lock().unwrap().get(&format!("files/{id}/{att}")).map(Vec::len), Some(plain.len()));
    // a body past the limit is refused at its head, before a byte of it is read: only the head is sent
    let (_, a) = post_json(&d, &format!("/api/ciphers/{id}/attachment/v2"), Some(&token), &json!({ "fileName": item.encrypt_text("huge"), "key": item.encrypt_key(&key), "fileSize": 1 }));
    let att = a["attachmentId"].as_str().unwrap();
    let over = commonty_passwords::vault::MOST_ATTACHMENT + 200 * 1024;
    let mut s = connect(&d);
    let head = format!("POST {}/api/ciphers/{id}/attachment/{att} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Type: multipart/form-data; boundary=XyZ\r\nContent-Length: {over}\r\n\r\n", d.base, d.port);
    s.write_all(head.as_bytes()).unwrap();
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    assert!(String::from_utf8_lossy(&out).starts_with("HTTP/1.1 413"), "{}", String::from_utf8_lossy(&out));
    assert!(!d.host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att}")));
}

// A file over what was once the limit (50 MB) goes up and comes down a piece at a time: its body
// is kept in a file of its own and gone when the answer is, the member's storage takes it opened
// piece by piece, and what comes back is sealed as it is read. Nothing in between holds it whole
#[test]
fn a_big_attachment_is_streamed_both_ways() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let made = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 2, "name": "Note", "secureNote": { "type": 0 } }), &user).unwrap()).1;
    let id = made["id"].as_str().unwrap().to_string();
    let item = user.decrypt_key(made["key"].as_str().unwrap()).unwrap();
    let key = SymKey::new();
    let plain: Vec<u8> = (0..120 * 1024 * 1024 + 5u64).map(|i| (i % 253) as u8).collect();
    let (_, a) = post_json(&d, &format!("/api/ciphers/{id}/attachment/v2"), Some(&token), &json!({ "fileName": item.encrypt_text("film.mkv"), "key": item.encrypt_key(&key), "fileSize": plain.len() }));
    let att = a["attachmentId"].as_str().unwrap().to_string();
    let (ct, form) = multipart("blob", &key.encrypt(&plain).to_buffer().unwrap());
    let (s, _) = raw(&d, "POST", &format!("/api/ciphers/{id}/attachment/{att}"), Some(&token), Some((&ct, form)));
    assert_eq!(s, 200);
    assert_eq!(d.host.store.0.lock().unwrap().get(&format!("files/{id}/{att}")).map(|b| b == &plain), Some(true));
    // the record says what was written, and the body's own file is gone
    let (_, meta) = get(&d, &format!("/api/ciphers/{id}/attachment/{att}"), Some(&token));
    assert_eq!(meta["size"], plain.len().to_string());
    if let Some(dir) = d.host.icons.dir.lock().unwrap().clone() {
        assert!(std::fs::read_dir(dir.join("spool")).map(|mut r| r.next().is_none()).unwrap_or(true), "a spool file was left behind");
    }
    // and back, sealed on the way
    let url = meta["url"].as_str().unwrap();
    let tail = url.strip_prefix(&format!("https://127.0.0.1:{}{}", d.port, d.base)).unwrap().to_string();
    let (s, bytes) = raw(&d, "GET", &tail, None, None);
    assert_eq!(s, 200);
    // sealed under the key listed with the item
    let (_, got) = get(&d, &format!("/api/ciphers/{id}"), Some(&token));
    let key = item.decrypt_key(got["attachments"][0]["key"].as_str().unwrap()).unwrap();
    assert_eq!(bytes.len() as u64, commonty_passwords::crypto::sealed_len(plain.len() as u64));
    let opened = key.decrypt(&commonty_passwords::crypto::EncString::from_buffer(&bytes).unwrap()).unwrap();
    assert!(opened.as_slice() == plain.as_slice());
}

// An upload that is not what it says is refused before a byte of it is kept: a flipped byte, a cut,
// and a file that is sealed under another key
#[test]
fn a_bad_upload_keeps_nothing() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let made = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 2, "name": "Note", "secureNote": { "type": 0 } }), &user).unwrap()).1;
    let id = made["id"].as_str().unwrap().to_string();
    let item = user.decrypt_key(made["key"].as_str().unwrap()).unwrap();
    let key = SymKey::new();
    let sealed = key.encrypt(&vec![9u8; 100_000]).to_buffer().unwrap();
    let mut flipped = sealed.clone();
    flipped[60_000] ^= 1;
    let others = SymKey::new().encrypt(&vec![9u8; 100_000]).to_buffer().unwrap();
    for (what, bytes) in [("a flipped byte", flipped), ("a cut", sealed[..sealed.len() - 16].to_vec()), ("another key", others)] {
        let (_, a) = post_json(&d, &format!("/api/ciphers/{id}/attachment/v2"), Some(&token), &json!({ "fileName": item.encrypt_text("x.bin"), "key": item.encrypt_key(&key), "fileSize": 100_000 }));
        let att = a["attachmentId"].as_str().unwrap().to_string();
        let (ct, form) = multipart("blob", &bytes);
        let (s, _) = raw(&d, "POST", &format!("/api/ciphers/{id}/attachment/{att}"), Some(&token), Some((&ct, form)));
        assert_eq!(s, 400, "{what}");
        assert!(!d.host.store.0.lock().unwrap().keys().any(|k| k.starts_with("files/")), "{what}: a file was kept");
        let (_, item_now) = get(&d, &format!("/api/ciphers/{id}"), Some(&token));
        assert!(item_now["attachments"].is_null(), "{what}: listed");
    }
    // nobody signed in: the body is not even taken to a file
    let (ct, form) = multipart("blob", &sealed);
    let (s, _) = raw(&d, "POST", &format!("/api/ciphers/{id}/attachment/00000000000000000000000000000000"), None, Some((&ct, form)));
    assert_ne!(s, 200);
}

/// An upload whose body comes in two parts, with `between` done in the middle of it: the head and the
/// first part are in, the server has taken the sender as signed in and is waiting for the rest
fn upload_split(d: &Device, path: &str, token: &str, ct: &str, form: &[u8], between: impl FnOnce()) -> u16 {
    let mut s = connect(d);
    let head = format!("POST {}{path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\nAuthorization: Bearer {token}\r\nContent-Type: {ct}\r\nContent-Length: {}\r\n\r\n", d.base, d.port, form.len());
    s.write_all(head.as_bytes()).unwrap();
    let cut = form.len() / 2;
    s.write_all(&form[..cut]).unwrap();
    s.flush().unwrap();
    // long enough for the server to have read the head and begun on the body
    std::thread::sleep(Duration::from_millis(300));
    between();
    let _ = s.write_all(&form[cut..]);
    let mut out = Vec::new();
    let _ = s.read_to_end(&mut out);
    String::from_utf8_lossy(&out).split(' ').nth(1).and_then(|c| c.parse().ok()).unwrap_or(0)
}

// An attachment's upload is the one body kept in a file, taken in for a sender who was signed in when
// it began. A lock, a sign-out, or a lock and an unlock in the middle of it ends that: it is refused
// after the body, nothing it put in the storage stays, and no record lists it
#[test]
fn an_upload_that_began_before_a_lock_or_a_sign_out_is_not_filed_after_it() {
    for what in ["a sign-out", "a lock", "a lock and an unlock"] {
        let d = device();
        let (_, answer) = sign_in(&d, approve);
        let token = answer["access_token"].as_str().unwrap().to_string();
        let user = user_key(&d, &answer);
        let made = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 2, "name": "Note", "secureNote": { "type": 0 } }), &user).unwrap()).1;
        let id = made["id"].as_str().unwrap().to_string();
        let item = user.decrypt_key(made["key"].as_str().unwrap()).unwrap();
        let key = SymKey::new();
        let plain = vec![5u8; 200_000];
        let (_, a) = post_json(&d, &format!("/api/ciphers/{id}/attachment/v2"), Some(&token), &json!({ "fileName": item.encrypt_text("x.bin"), "key": item.encrypt_key(&key), "fileSize": plain.len() }));
        let att = a["attachmentId"].as_str().unwrap().to_string();
        let (ct, form) = multipart("blob", &key.encrypt(&plain).to_buffer().unwrap());
        let status = upload_split(&d, &format!("/api/ciphers/{id}/attachment/{att}"), &token, &ct, &form, || match what {
            "a sign-out" => {
                let api = d.p.api().unwrap();
                for (session, _, _) in api.signed_in() {
                    api.sign_out(&session);
                }
            }
            "a lock" => d.p.locked(),
            _ => {
                d.p.locked();
                d.p.unlocked();
            }
        });
        assert_ne!(status, 200, "{what}: the upload was filed");
        assert!(!d.host.store.0.lock().unwrap().keys().any(|k| k.starts_with("files/")), "{what}: a file was left in the storage");
        // and no record lists it (read by the screen, which needs no sign-in of an app)
        let listed = d.host.store.0.lock().unwrap().get(&format!("items/{id}.json")).map(|b| String::from_utf8_lossy(b).contains(&att));
        assert_eq!(listed, Some(false), "{what}: the item lists the attachment");
    }
}

// Passkeys (passwords.md, Passkeys): the apps make them as fields of a login,
// the server keeps them as plain fields of the record and never lets a
// counter go back
#[test]
fn passkeys() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let pk = |n: &str| json!({ "credentialId": "Y3JlZA", "keyType": "public-key", "keyAlgorithm": "ECDSA", "keyCurve": "P-256", "keyValue": "MIGHAgEAMBMG", "rpId": "bank.example", "rpName": "Bank", "userHandle": "dXNlcg", "userName": "ana", "userDisplayName": "Ana", "counter": n, "discoverable": "true", "creationDate": "2026-12-20T00:00:00.000Z" });
    let item = |n: &str| json!({ "type": 1, "name": "Bank", "login": { "username": "ana", "fido2Credentials": [pk(n)] } });
    let (s, made) = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&item("4"), &user).unwrap());
    assert_eq!(s, 200, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    // stored plain, as fields; sent to apps sealed
    let text = String::from_utf8(d.host.store.0.lock().unwrap().get(&format!("items/{id}.json")).cloned().unwrap()).unwrap();
    assert!(text.contains("bank.example") && text.contains("MIGHAgEAMBMG"));
    assert!(!made.to_string().contains("MIGHAgEAMBMG"), "the key is not sent in the clear");
    let back = cipher::open(&made, &user).unwrap();
    assert_eq!(back["login"]["fido2Credentials"][0]["rpId"], "bank.example");
    // an app that was behind
    let (s, saved) = put_json(&d, &format!("/api/ciphers/{id}"), &token, &cipher::seal(&item("2"), &user).unwrap());
    assert_eq!(s, 200, "{saved}");
    assert_eq!(cipher::open(&saved, &user).unwrap()["login"]["fido2Credentials"][0]["counter"], "4");
    // one that is ahead
    let (_, saved) = put_json(&d, &format!("/api/ciphers/{id}"), &token, &cipher::seal(&item("7"), &user).unwrap());
    assert_eq!(cipher::open(&saved, &user).unwrap()["login"]["fido2Credentials"][0]["counter"], "7");
}

// Import and export (passwords.md, Import; threats: a file that is not what it
// says, a run no one agreed to, the same file twice, nothing key-like coming
// in from a file): shown first, written once, duplicates skipped
#[test]
fn import_and_export() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, answer) = sign_in(&d, approve);
    let _ = answer;
    let csv = "name,url,username,password,note\nBank,https://bank.example,ana,hunter2,n\nShop,https://shop.example,bob,pw,\n";
    let preview = |bytes: &[u8], extra: Value| {
        let mut a = json!({ "do": "importPreview", "file": b64.encode(bytes) });
        for (k, v) in extra.as_object().cloned().unwrap_or_default() {
            a[k] = v;
        }
        api.screen(&a)
    };
    let p = preview(csv.as_bytes(), json!({})).unwrap();
    assert_eq!((p["count"].as_u64(), p["logins"].as_u64(), p["duplicates"].as_u64()), (Some(2), Some(2), Some(0)));
    // shown, not written
    assert!(api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().is_empty());
    // a run that was not asked for with this token does nothing
    assert!(api.screen(&json!({ "do": "importRun", "token": "0".repeat(32) })).is_err());
    // (and a wrong try spends nothing it should not: the real token still works once)
    let p = preview(csv.as_bytes(), json!({})).unwrap();
    let ran = api.screen(&json!({ "do": "importRun", "token": p["token"], "into": "From Chrome" })).unwrap();
    assert_eq!(ran["added"], 2);
    assert!(api.screen(&json!({ "do": "importRun", "token": p["token"] })).is_err(), "once");
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(list["items"].as_array().unwrap().len(), 2);
    assert_eq!(list["folders"][0]["name"], "From Chrome");
    assert_eq!(list["items"][0]["folderId"], list["folders"][0]["id"]);
    // the same file again: every item is a duplicate
    let again = preview(csv.as_bytes(), json!({})).unwrap();
    assert_eq!((again["count"].as_u64(), again["duplicates"].as_u64()), (Some(0), Some(2)));
    // a KeePass file, with its attachment and passkey
    let kdbx = std::fs::read(format!("{}/tests/kdbx/py4.kdbx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    assert!(preview(&kdbx, json!({})).unwrap_err().contains("wrong"), "no password");
    let p = preview(&kdbx, json!({ "password": "test-pass" })).unwrap();
    assert_eq!((p["format"].as_str(), p["count"].as_u64(), p["files"].as_u64(), p["passkeys"].as_u64()), (Some("KeePass KDBX 4"), Some(4), Some(1), Some(1)));
    assert!(p["folders"].as_array().unwrap().iter().any(|f| f == "Banks/Savings"));
    let ran = api.screen(&json!({ "do": "importRun", "token": p["token"] })).unwrap();
    assert_eq!((ran["added"].as_u64(), ran["files"].as_u64(), ran["failedCount"].as_u64()), (Some(4), Some(1), Some(0)));
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    let bank = list["items"].as_array().unwrap().iter().find(|i| i["name"] == "Bank" && i["login"]["totp"].is_string()).unwrap();
    let att = bank["commontyAttachments"][0]["id"].as_str().unwrap();
    assert_eq!(d.host.store.0.lock().unwrap().get(&format!("files/{}/{att}", bank["id"].as_str().unwrap())).cloned().unwrap(), b"attachment bytes \x00\x01");
    // a file that is not a password list, or too big, is refused with a reason
    assert!(preview(b"just,some\nthings,here\n", json!({})).unwrap_err().contains("password"));
    assert!(preview(&vec![b'a'; commonty_passwords::import::MOST_FILE + 1], json!({})).unwrap_err().contains("at most"));
    assert!(preview(b"{\"items\":[{\"type\":1,\"name\":\"x\",\"key\":\"2.AAAA\"}]}", json!({})).unwrap().get("count") == Some(&json!(0)), "an item carrying a key is not taken");
    // columns chosen by the member
    let p = preview(b"h1,h2,h3\nAcme,ana,pw\n", json!({ "mapping": { "name": 0, "username": 1, "password": 2 } })).unwrap();
    assert_eq!(p["count"], 1);
    // Passwords closing forgets what was waiting
    let p = preview(b"name,url,username,password\nZ,https://z.example,z,z\n", json!({})).unwrap();
    api.close();
    assert!(api.screen(&json!({ "do": "importRun", "token": p["token"] })).is_err());
}

// An import that could not be stored leaves nothing in the list, and the same
// one is run again as if it were the first time: from the screen and from an app
#[test]
fn an_import_that_was_not_saved_can_be_done_again() {
    use base64::Engine;
    use std::sync::atomic::Ordering::SeqCst;
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, answer) = sign_in(&d, approve);
    let (token, user) = (answer["access_token"].as_str().unwrap().to_string(), user_key(&d, &answer));
    let here = || {
        let l = api.screen(&json!({ "do": "items" })).unwrap();
        (l["items"].as_array().unwrap().len(), l["folders"].as_array().unwrap().len())
    };
    let file = base64::engine::general_purpose::STANDARD.encode("name,url,username,password\nBank,https://bank.example,ana,made-up\nShop,https://shop.example,ben,made-up\n");
    let p = api.screen(&json!({ "do": "importPreview", "file": file })).unwrap();
    let run = json!({ "do": "importRun", "token": p["token"], "into": "From Chrome" });
    d.host.store.2.store(true, SeqCst);
    assert!(api.screen(&run).unwrap_err().contains("nothing was added"));
    assert_eq!(here(), (0, 0), "nothing of it is in the list");
    let p = api.screen(&json!({ "do": "importPreview", "file": file })).unwrap();
    assert_eq!((p["count"].as_u64(), p["duplicates"].as_u64()), (Some(2), Some(0)));
    let run = json!({ "do": "importRun", "token": p["token"], "into": "From Chrome" });
    assert!(api.screen(&run).is_err());
    d.host.store.2.store(false, SeqCst);
    assert_eq!(api.screen(&run).unwrap()["added"], 2, "the same one again, without choosing the file anew");
    assert_eq!(here(), (2, 1));
    // read again, as after a sync: it is stored
    api.synced();
    assert_eq!(here(), (2, 1));
    let sealed = cipher::seal(&json!({ "type": 1, "name": "Gym", "login": { "password": "made-up" } }), &user).unwrap();
    let all = json!({ "folders": [{ "name": user.encrypt_text("From the app") }], "ciphers": [sealed], "folderRelationships": [{ "key": 0, "value": 0 }] });
    d.host.store.2.store(true, SeqCst);
    assert_eq!(post_json(&d, "/api/ciphers/import", Some(&token), &all).0, 500);
    assert_eq!(here(), (2, 1), "nothing of the app's either");
    d.host.store.2.store(false, SeqCst);
    assert_eq!(post_json(&d, "/api/ciphers/import", Some(&token), &all).0, 200);
    assert_eq!(here(), (3, 2));
}

// Somebody who switches from 1Password: an export with every kind of entry (made up,
// tests/1password), shown, added and read back from the vault. Whatever was typed is there
#[test]
fn every_kind_from_1password() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let data = include_str!("1password/export.data.json");
    let theirs: Value = serde_json::from_str(data).unwrap();
    let file = commonty_passwords::import::zip::write(&[("export.attributes", br#"{"version":3,"description":"1Password Unencrypted Export","createdAt":1750000000}"#), ("export.data", data.as_bytes()),
        ("files/docreceipt__receipt.txt", b"receipt"), ("files/doccontract__contract.txt", b"the first"), ("files/docsecond__contract.txt", b"the other")]);
    let d = device();
    let api = d.p.api().unwrap().clone();
    let _ = sign_in(&d, approve);
    let preview = || api.screen(&json!({ "do": "importPreview", "file": b64.encode(&file) })).unwrap();
    let p = preview();
    let n = |k: &str| p[k].as_u64().unwrap();
    assert_eq!((p["format"].as_str(), n("count"), n("duplicates"), n("logins"), n("notes"), n("cards"), n("identities"), n("files")), (Some("1Password 1PUX"), 24, 0, 3, 19, 1, 1, 3), "{p}");
    assert_eq!((&p["folders"], &p["skipped"]), (&json!(["Personal", "Bakery"]), &json!([])));
    let ran = api.screen(&json!({ "do": "importRun", "token": p["token"] })).unwrap();
    assert_eq!((ran["added"].as_u64(), ran["files"].as_u64(), &ran["failed"]), (Some(24), Some(3), &json!([])));
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    let ours = list["items"].as_array().unwrap();
    let folder = |name: &str| list["folders"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap()["id"].clone();
    // every word of theirs is in our entry of that name, in its vault's folder; a number that is a day is there as one
    fn words(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::String(s) if !s.is_empty() => out.push(s.clone()),
            Value::Array(a) => a.iter().for_each(|x| words(x, out)),
            Value::Object(m) => m.iter().filter(|(k, _)| *k != "file" && *k != "fingerprint" && *k != "keyType" && *k != "reference").for_each(|(_, x)| words(x, out)),
            _ => {}
        }
    }
    let mut kinds = std::collections::BTreeSet::new();
    for vault in theirs["accounts"][0]["vaults"].as_array().unwrap() {
        for it in vault["items"].as_array().unwrap() {
            kinds.insert(it["categoryUuid"].as_str().unwrap());
            let (title, d) = (it["overview"]["title"].as_str().unwrap(), &it["details"]);
            let all: Vec<&Value> = ours.iter().filter(|o| o["name"] == title).collect();
            assert!(!all.is_empty(), "{title}");
            assert_eq!(all[0]["folderId"], folder(vault["attrs"]["name"].as_str().unwrap()), "{title}");
            let mut want = Vec::new();
            for f in d["sections"].as_array().unwrap().iter().flat_map(|s| s["fields"].as_array().unwrap()) {
                words(&f["value"], &mut want);
            }
            for f in d["loginFields"].as_array().unwrap().iter().filter(|f| f["fieldType"] != "C") {
                words(&f["value"], &mut want);
            }
            for (part, key) in [(&d["passwordHistory"], "value"), (&it["overview"]["urls"], "url")] {
                want.extend(part.as_array().into_iter().flatten().map(|x| x[key].as_str().unwrap().to_string()));
            }
            words(&d["notesPlain"], &mut want);
            words(&d["password"], &mut want);
            words(&it["overview"]["tags"], &mut want);
            let mut held = Vec::new();
            words(all[0], &mut held);
            for w in want {
                assert!(held.iter().any(|h| h.contains(w.trim())), "{title}: {}", w.chars().take(60).collect::<String>());
            }
        }
    }
    assert_eq!(kinds.len(), 22);
    let field = |title: &str, name: &str| ours.iter().find(|o| o["name"] == title).unwrap()["fields"].as_array().unwrap().iter().find(|f| f["name"] == name).unwrap_or_else(|| panic!("{title}: {name}"))["value"].clone();
    assert_eq!((field("Passport", "date of birth"), field("Blue card", "valid from"), field("Library card", "member since")), (json!("1955-01-01"), json!("2026-03"), json!("2019-09")));
    // another entry is named as a person knows it
    assert_eq!(field("Sign in with the shop", "linked item"), "Corner shop");
    // two documents of one name are two, each with its own file
    let mut files: Vec<Vec<u8>> = ours.iter().filter(|o| o["name"] == "Flat contract").map(|o| {
        let key = format!("files/{}/{}", o["id"].as_str().unwrap(), o["commontyAttachments"][0]["id"].as_str().unwrap());
        d.host.store.0.lock().unwrap().get(&key).cloned().unwrap()
    }).collect();
    files.sort();
    assert_eq!(files, [b"the first".to_vec(), b"the other".to_vec()]);
    // the same file again adds nothing
    let again = preview();
    assert_eq!((again["count"].as_u64(), again["duplicates"].as_u64()), (Some(0), Some(24)));
}

#[test]
fn export_plain_and_protected() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "Bank", "login": { "username": "ana", "password": "hunter2", "totp": "JBSWY3DP" } } })).unwrap();
    let gone = api.screen(&json!({ "do": "save", "item": { "type": 2, "name": "Trashed", "secureNote": { "type": 0 } } })).unwrap();
    api.screen(&json!({ "do": "trash", "id": gone["id"], "on": true })).unwrap();
    let plain = api.screen(&json!({ "do": "export" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(plain.contains("hunter2") && !plain.contains("Trashed"));
    let sealed = api.screen(&json!({ "do": "export", "password": "a long enough one" })).unwrap()["text"].as_str().unwrap().to_string();
    assert!(!sealed.contains("hunter2") && !sealed.contains("Bank"));
    assert!(api.screen(&json!({ "do": "export", "password": "short" })).is_err());
    // what we export, we import: both forms
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let back = api.screen(&json!({ "do": "importPreview", "file": b64.encode(sealed.as_bytes()), "password": "a long enough one" })).unwrap();
    assert_eq!((back["count"].as_u64(), back["duplicates"].as_u64()), (Some(0), Some(1)), "the same item, so a duplicate");
    assert!(api.screen(&json!({ "do": "importPreview", "file": b64.encode(sealed.as_bytes()), "password": "another one" })).is_err());
}

// Export with attachments: Bitwarden's zip, which our importer reads back whole
#[test]
fn export_zip_with_attachments_round_trips() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let kdbx = std::fs::read(format!("{}/tests/kdbx/py4.kdbx", env!("CARGO_MANIFEST_DIR"))).unwrap();
    let p = api.screen(&json!({ "do": "importPreview", "file": b64.encode(&kdbx), "password": "test-pass" })).unwrap();
    api.screen(&json!({ "do": "importRun", "token": p["token"] })).unwrap();
    // two attachments of one name on one item, and a trashed item's that must not travel
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    let bank = list["items"].as_array().unwrap().iter().find(|i| i["name"] == "Bank").unwrap().clone();
    let id = bank["id"].as_str().unwrap();
    let out = api.screen(&json!({ "do": "exportZip" })).unwrap();
    assert_eq!(out["files"], 1);
    let zip = b64.decode(out["zip"].as_str().unwrap()).unwrap();
    let names: Vec<String> = commonty_passwords::import::zip::entries(&zip).unwrap().into_iter().map(|e| e.name).collect();
    assert!(names.contains(&"data.json".to_string()) && names.contains(&format!("attachments/{id}/report.bin")), "{names:?}");
    // into a fresh device: the same item with its attachment
    let d2 = device();
    let api2 = d2.p.api().unwrap().clone();
    let (_, _) = sign_in(&d2, approve);
    let p = api2.screen(&json!({ "do": "importPreview", "file": b64.encode(&zip) })).unwrap();
    assert_eq!((p["format"].as_str(), p["files"].as_u64(), p["count"].as_u64()), (Some("Bitwarden zip with attachments"), Some(1), Some(4)));
    let ran = api2.screen(&json!({ "do": "importRun", "token": p["token"] })).unwrap();
    assert_eq!((ran["added"].as_u64(), ran["files"].as_u64()), (Some(4), Some(1)));
    // trash is left out
    api.screen(&json!({ "do": "trash", "id": id, "on": true })).unwrap();
    assert_eq!(api.screen(&json!({ "do": "exportZip" })).unwrap()["files"], 0);
}

// Sends (passwords.md, Sends; threats: a protected Send's content changed without its
// password, a deleted Send's link left up, a key that does not belong, a Send of a
// kind the link page cannot open): made in an app, kept here, served by the link service
#[test]
fn sends() {
    use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64URL;
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let secret = [9u8; 16];
    let k = SymKey::send(&secret);
    let body = |text: &str, extra: Value| {
        let mut b = json!({ "type": 0, "key": user.encrypt(&secret).to_string(), "name": k.encrypt_text("Wifi"), "notes": null,
            "text": { "text": k.encrypt_text(text), "hidden": false }, "maxAccessCount": 2, "deletionDate": "2030-01-01T00:00:00.000Z", "disabled": false, "hideEmail": false });
        for (kk, v) in extra.as_object().cloned().unwrap_or_default() {
            b[kk] = v;
        }
        b
    };
    let linked = |id: &str| d.host.links.0.lock().unwrap().get(id).cloned();
    let given = |id: &str| d.p.api().unwrap().send_given(id).unwrap();
    let (s, made) = post_json(&d, "/api/sends", Some(&token), &body("hunter2", json!({ "notes": k.encrypt_text("only for me") })));
    assert_eq!(s, 200, "{made}");
    let id = made["id"].as_str().unwrap().to_string();
    // the app's own key opens what we answer
    assert_eq!(k.decrypt_text(made["text"]["text"].as_str().unwrap()).unwrap().as_str(), "hunter2");
    // it has a link, with its limits, and the person is shown it
    let (until, opens, _) = linked(&id).unwrap();
    assert_eq!((until, opens), (commonty_passwords::vault::parse_iso("2030-01-01T00:00:00.000Z").unwrap(), Some(2)));
    assert_eq!(*d.host.links.1.lock().unwrap(), [id.as_str()]);
    // whoever opens it is given its name and its text, and there is no way to the notes
    assert!(matches!(given(&id), Some((title, Given::Text(t, false))) if title == "Wifi" && t == "hunter2"));
    // kept as a record: the content plain, the key as the app's own list needs it
    let rec = String::from_utf8(d.host.store.0.lock().unwrap().get(&format!("sends/{id}.json")).cloned().unwrap()).unwrap();
    assert!(rec.contains("hunter2") && rec.contains(&B64URL.encode(secret)));
    // in sync and in the list
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    assert_eq!(sync["sends"].as_array().unwrap().len(), 1);
    assert_eq!(get(&d, "/api/sends", Some(&token)).1["data"].as_array().unwrap().len(), 1);
    // an edit: new text, same link, and nobody is told of a new one
    let (s, edited) = put_json(&d, &format!("/api/sends/{id}"), &token, &body("new words", json!({ "maxAccessCount": 5 })));
    assert_eq!(s, 200, "{edited}");
    assert_eq!(linked(&id).unwrap().1, Some(5));
    assert!(matches!(given(&id), Some((_, Given::Text(t, _))) if t == "new words"));
    assert_eq!(d.host.links.1.lock().unwrap().len(), 1);
    // a Send with a key from another account, one without a deletion date, one of a kind that is not one, one that is over
    let mut bad = body("x", json!({}));
    bad["key"] = SymKey::new().encrypt(&secret).to_string().into();
    assert_eq!(post_json(&d, "/api/sends", Some(&token), &bad).0, 400);
    for no in [json!({ "deletionDate": null }), json!({ "type": 7 }), json!({ "expirationDate": "2020-01-01T00:00:00.000Z" })] {
        assert_eq!(post_json(&d, "/api/sends", Some(&token), &body("x", no.clone())).0, 400, "{no}");
    }
    assert_eq!(post_json(&d, "/api/sends", Some(&token), &body("x", json!({ "type": 1 }))).0, 400, "a file Send is made by its own request");
    // who may open it, said in a way a link here does not keep: refused, in words, and nothing is made or changed
    for no in [json!({ "password": "aGFzaA==" }), json!({ "emails": "bo@example.org" }), json!({ "authType": 0 }), json!({ "maxAccessCount": 11 })] {
        let (s, said) = post_json(&d, "/api/sends", Some(&token), &body("x", no.clone()));
        assert!(s == 400 && said["message"].as_str().is_some_and(|m| m.contains("Commonty")), "{no}: {said}");
        assert_eq!(put_json(&d, &format!("/api/sends/{id}"), &token, &body("x", no.clone())).0, 400, "{no}");
    }
    assert_eq!(d.host.links.0.lock().unwrap().len(), 1);
    assert!(matches!(given(&id), Some((_, Given::Text(t, _))) if t == "new words"));

    // a password set in Commonty: the app is told there is one, an edit there leaves it, and the app can take it off
    d.host.links.0.lock().unwrap().get_mut(&id).unwrap().2 = "open sesame".into();
    assert!(get(&d, "/api/sync", Some(&token)).1["sends"][0]["password"].is_string());
    assert!(put_json(&d, &format!("/api/sends/{id}"), &token, &body("newer words", json!({}))).1["password"].is_string());
    assert_eq!(linked(&id).unwrap().2, "open sesame");
    let (s, off) = put_json(&d, &format!("/api/sends/{id}/remove-password"), &token, &json!({}));
    assert!(s == 200 && off["password"].is_null(), "{off}");
    assert_eq!(linked(&id).unwrap().2, "");

    // a link that cannot be made leaves the list as it was
    d.host.links.2.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(post_json(&d, "/api/sends", Some(&token), &body("never", json!({}))).0, 503);
    assert_eq!(put_json(&d, &format!("/api/sends/{id}"), &token, &body("never", json!({}))).0, 503);
    d.host.links.2.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(get(&d, "/api/sends", Some(&token)).1["data"].as_array().unwrap().len(), 1);
    assert!(matches!(given(&id), Some((_, Given::Text(t, _))) if t == "newer words"));

    // turned off in the app, it opens for nobody; turned on again, it has a link
    assert_eq!(put_json(&d, &format!("/api/sends/{id}"), &token, &body("newer words", json!({ "disabled": true }))).0, 200);
    assert!(linked(&id).is_none() && given(&id).is_none());
    assert_eq!(put_json(&d, &format!("/api/sends/{id}"), &token, &body("newer words", json!({}))).0, 200);
    assert!(linked(&id).is_some() && given(&id).is_some());

    // deleting takes the link down and the record and its files away
    assert_eq!(call(&d, "DELETE", &format!("/api/sends/{id}"), Some(&token), None).0, 200);
    assert!(linked(&id).is_none() && given(&id).is_none());
    assert!(d.host.store.0.lock().unwrap().keys().all(|n| !n.contains(&id)));
    assert_eq!(get(&d, &format!("/api/sends/{id}"), Some(&token)).0, 404);
}

#[test]
fn file_sends() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let secret = [5u8; 16];
    let k = SymKey::send(&secret);
    let req = json!({ "type": 1, "key": user.encrypt(&secret).to_string(), "name": k.encrypt_text("Map"), "file": { "fileName": k.encrypt_text("map.pdf") },
        "fileLength": 20, "deletionDate": "2030-01-01T00:00:00.000Z", "disabled": false });
    let (s, made) = post_json(&d, "/api/sends/file/v2", Some(&token), &req);
    assert_eq!(s, 200, "{made}");
    let (id, fid) = (made["sendResponse"]["id"].as_str().unwrap().to_string(), made["sendResponse"]["file"]["id"].as_str().unwrap().to_string());
    assert!(d.host.links.0.lock().unwrap().is_empty(), "there is no link before the file is there");
    let (ct, form) = multipart("blob", &k.encrypt(b"%PDF twenty bytes!!").to_buffer().unwrap());
    // not another Send's file id, once
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id}/file/not-the-file"), Some(&token), Some((&ct, form.clone()))).0, 404);
    let (s, req2) = post_json(&d, "/api/sends/file/v2", Some(&token), &req);
    assert_eq!(s, 200);
    let (id2, fid2) = (req2["sendResponse"]["id"].as_str().unwrap().to_string(), req2["sendResponse"]["file"]["id"].as_str().unwrap().to_string());
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id}/file/{fid2}"), Some(&token), Some((&ct, form.clone()))).0, 404, "another Send's file id");
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id}/file/{fid}"), Some(&token), Some((&ct, form.clone()))).0, 404, "the first wrong try spent it");
    let _ = (id2, fid2);
    // the real one
    let (s, again) = post_json(&d, "/api/sends/file/v2", Some(&token), &req);
    assert_eq!(s, 200);
    let (id3, fid3) = (again["sendResponse"]["id"].as_str().unwrap().to_string(), again["sendResponse"]["file"]["id"].as_str().unwrap().to_string());
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id3}/file/{fid3}"), Some(&token), Some((&ct, form.clone()))).0, 200);
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id3}/file/{fid3}"), Some(&token), Some((&ct, form))).0, 404, "once");
    assert!(d.host.links.0.lock().unwrap().contains_key(&id3) && *d.host.links.1.lock().unwrap() == [id3.as_str()]);
    assert!(matches!(d.p.api().unwrap().send_given(&id3).unwrap(), Some((title, Given::File(name, b))) if title == "Map" && name == "map.pdf" && *b == b"%PDF twenty bytes!!"));
    // one that its own key does not open is not kept
    let (_, req4) = post_json(&d, "/api/sends/file/v2", Some(&token), &req);
    let (id4, fid4) = (req4["sendResponse"]["id"].as_str().unwrap(), req4["sendResponse"]["file"]["id"].as_str().unwrap());
    let (ct4, form4) = multipart("blob", &SymKey::new().encrypt(b"not its key").to_buffer().unwrap());
    assert_eq!(call(&d, "POST", &format!("/api/sends/{id4}/file/{fid4}"), Some(&token), Some((&ct4, form4))).0, 400);
    assert_eq!(d.host.links.0.lock().unwrap().len(), 1);
    // too big is refused when announced
    let mut big = req.clone();
    big["fileLength"] = (commonty_passwords::sends::MOST_FILE as u64 + 1).into();
    assert_eq!(post_json(&d, "/api/sends/file/v2", Some(&token), &big).0, 400);
}

#[test]
fn sends_from_the_screen() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let s = api.screen(&json!({ "do": "sendSave", "name": "Door code", "text": "4711", "deleteInDays": 7, "maxAccessCount": 1 })).unwrap();
    let id = s["id"].as_str().unwrap().to_string();
    let list = api.screen(&json!({ "do": "sends" })).unwrap();
    assert_eq!(list["available"], true);
    assert_eq!(list["sends"][0]["address"], format!("https://links.example/#{id}"));
    // no window is called for: the person is at it
    assert!(d.host.links.1.lock().unwrap().is_empty());
    assert_eq!(list["sends"][0]["text"], "4711");
    // one to 31 days, and nothing without a name
    assert!(api.screen(&json!({ "do": "sendSave", "name": "x", "text": "y", "deleteInDays": 90 })).is_err());
    assert!(api.screen(&json!({ "do": "sendSave", "name": "", "text": "y", "deleteInDays": 1 })).is_err());
    // an edit keeps the link and its key
    let e = api.screen(&json!({ "do": "sendSave", "id": id, "name": "Door code", "text": "4712", "deleteInDays": 7 })).unwrap();
    assert_eq!(e["accessId"], s["accessId"]);
    assert_eq!(api.screen(&json!({ "do": "sends" })).unwrap()["sends"][0]["address"], list["sends"][0]["address"]);
    // more openings than a link counts is refused; a password typed here is the link's, and an edit without one leaves it
    assert!(api.screen(&json!({ "do": "sendSave", "id": id, "name": "Door code", "text": "4712", "deleteInDays": 7, "maxAccessCount": 11 })).is_err());
    for (typed, had) in [("open sesame", true), ("", true)] {
        api.screen(&json!({ "do": "sendSave", "id": id, "name": "Door code", "text": "4712", "deleteInDays": 7, "password": typed })).unwrap();
        assert_eq!(api.screen(&json!({ "do": "sends" })).unwrap()["sends"][0]["hasPassword"], had);
    }
    // an app sees it too
    api.screen(&json!({ "do": "sendDelete", "id": id })).unwrap();
    assert!(api.screen(&json!({ "do": "sends" })).unwrap()["sends"].as_array().unwrap().is_empty());
    assert!(d.host.links.0.lock().unwrap().is_empty());
}

// Past the day chosen for it a Send is gone for good, from storage too, and is shown until then; one
// whose day was moved since it was read stays, and so does one whose link still opens
#[test]
fn a_send_goes_on_the_day_chosen_for_it() {
    const DAY: i64 = 86_400_000;
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let store = d.host.store.clone();
    let now = commonty_passwords::vault::now_ms();
    let made: Vec<String> = ["goes", "moved", "open", "later"].iter().map(|n| api.screen(&json!({ "do": "sendSave", "name": n, "text": "4711", "deleteInDays": 7 })).unwrap()["id"].as_str().unwrap().to_string()).collect();
    let there = || store.load().unwrap().iter().filter(|s| s.name.starts_with("sends/")).count();
    // eight days on, for all but the last; and the second got a later day on another device
    let to = |id: &str, at: i64| {
        let name = format!("sends/{id}.json");
        let mut r: Value = serde_json::from_slice(&store.get(&name).unwrap()).unwrap();
        r["deletionDate"] = commonty_passwords::vault::iso(at).into();
        r["revisionDate"] = commonty_passwords::vault::iso(at - 7 * DAY).into();
        store.put(&name, r.to_string().as_bytes()).unwrap();
    };
    for id in &made[..3] {
        to(id, now - DAY);
    }
    for id in &made[..2] {
        d.host.links.0.lock().unwrap().get_mut(id).unwrap().0 = now - DAY;
    }
    opened_again(&api);
    assert!(api.has_new_sends());
    // first seen now: nothing goes at this look
    api.delete_past_sends(now, &[made[2].clone()].into());
    assert_eq!(there(), 4);
    assert!(!api.has_new_sends());
    let now = now + 9 * DAY;
    assert!(!api.has_past_sends(), "by this device's clock none is over");
    // shown still, and that it opens no more
    let list = api.screen(&json!({ "do": "sends" })).unwrap();
    let first = list["sends"].as_array().unwrap().iter().find(|s| s["id"] == made[0].as_str()).unwrap().clone();
    assert!(first["address"].is_null() && first["text"] == "4711", "{first}");
    to(&made[1], now + DAY);
    to(&made[3], now + DAY);
    let open = [made[2].clone()].into();
    api.delete_past_sends(now, &open);
    assert_eq!(there(), 3);
    assert!(store.get(&format!("sends/{}.json", made[0])).is_err());
    api.delete_past_sends(now, &open);
    assert_eq!(there(), 3);
}

// The day was chosen under a clock a month behind: a week chosen is a week from when
// the Send was first seen at a confirmed time, in storage by then. So is one whose own
// dates say nothing of the days: the most there is to choose. Another device's note counts,
// one from later than now does not, and none stays of a Send that is gone
#[test]
fn a_send_made_under_a_slow_clock_has_its_days() {
    use commonty_passwords::vault::{iso, Vault};
    const DAY: i64 = 86_400_000;
    let store = commonty_passwords::vault::MemoryStore::default();
    let now = commonty_passwords::vault::now_ms();
    let id = |n: u8| format!("0000000{n}-0000-4000-8000-000000000000");
    let send = |n: u8, made: i64, goes: i64| {
        let r = json!({ "id": id(n), "type": 0, "name": "x", "text": "4711", "revisionDate": iso(made), "deletionDate": iso(goes) });
        store.put(&format!("sends/{}.json", id(n)), r.to_string().as_bytes()).unwrap();
    };
    send(1, now - 30 * DAY, now - 23 * DAY);
    send(2, now + 30 * DAY, now - DAY);
    let left = |at: i64| {
        let mut v = Vault::load(&store).unwrap();
        v.delete_past_sends(&store, at, &|_| false).unwrap();
        Vault::load(&store).unwrap().sends.into_keys().collect::<Vec<_>>()
    };
    assert_eq!(left(now + 100 * DAY), [id(1), id(2)], "never seen at a confirmed time");
    let later = json!({ "id": id(9), "seen": [{ "send": id(1), "revisionDate": iso(now - 30 * DAY), "at": now + 300 * DAY }] });
    store.put(&format!("sends-seen/{}.json", id(9)), later.to_string().as_bytes()).unwrap();
    let mut v = Vault::load(&store).unwrap();
    assert!(v.new_sends(now));
    v.note_sends(&store, now).unwrap();
    assert!(!v.new_sends(now));
    // looked at again later, here or elsewhere: the first time counts
    Vault::load(&store).unwrap().note_sends(&store, now + 3 * DAY).unwrap();
    assert_eq!(left(now + 6 * DAY), [id(1), id(2)]);
    assert_eq!(left(now + 8 * DAY), [id(2)]);
    assert_eq!(left(now + 30 * DAY), [id(2)]);
    assert_eq!(left(now + 32 * DAY), Vec::<String>::new());
    Vault::load(&store).unwrap().note_sends(&store, now + 32 * DAY).unwrap();
    assert!(!store.load().unwrap().iter().any(|s| s.name.starts_with("sends-seen/")));
}

// Emergency access through the screen's API: a grant, its two shares, a refusal, an end
// that moves the vault to a new epoch and escrows the others' shares again from it
#[test]
fn emergency_access() {
    use commonty_passwords::emergency::{read, Holder, Refused, Time};
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let em = d.host.emergency.clone();
    assert!(api.screen(&json!({ "do": "emergencyGrant", "grantee": "nobody", "waitDays": 7 })).is_err(), "someone who is not a member");
    assert!(api.screen(&json!({ "do": "emergencyGrant", "grantee": "ana", "waitDays": 7 })).is_err(), "not oneself");
    assert!(api.screen(&json!({ "do": "emergencyGrant", "grantee": "ben", "waitDays": 91 })).is_err());
    assert!(api.screen(&json!({ "do": "emergencyGrant", "grantee": "bad name", "waitDays": 7 })).is_err());
    let g = api.screen(&json!({ "do": "emergencyGrant", "grantee": "ben", "waitDays": 3 })).unwrap();
    let id = g["id"].as_str().unwrap().to_string();
    assert!(em.boxes.holds(&id) && em.worker.holds(&id), "both holders have a share");
    // the wait is by signed time: nothing out before it, both out after, and they open the vault's key
    let t0 = 1_000_000_000_000i64;
    em.worker.request(&id, Time::Worker(t0)).unwrap();
    em.boxes.request(&id, Time::Boxes { earliest: t0, latest: t0 }).unwrap();
    let day = 86_400_000;
    assert_eq!(em.worker.release(&id, Time::Worker(t0 + 2 * day)), Err(Refused::TooEarly));
    let ws = em.worker.release(&id, Time::Worker(t0 + 3 * day)).unwrap();
    let bs = em.boxes.release(&id, Time::Boxes { earliest: t0 + 3 * day, latest: t0 + 3 * day }).unwrap();
    assert_eq!(read(&bs, &ws, &em.grantee).unwrap(), vec![1u8; 32]);
    // listed, with the wait
    let list = api.screen(&json!({ "do": "emergency" })).unwrap();
    assert_eq!((list["available"].clone(), list["grants"][0]["waitDays"].clone(), list["grants"][0]["grantee"].clone()), (json!(true), json!(3), json!("ben")));
    // naming the same person again changes the wait, not a second grant
    api.screen(&json!({ "do": "emergencyGrant", "grantee": "ben", "waitDays": 10 })).unwrap();
    assert_eq!(api.screen(&json!({ "do": "emergency" })).unwrap()["grants"].as_array().unwrap().len(), 1);
    // a second grantee, then the first is ended: the vault moves to a new epoch and the second's shares are made again from it
    let g2 = api.screen(&json!({ "do": "emergencyGrant", "grantee": "cat", "waitDays": 7 })).unwrap();
    let id2 = g2["id"].as_str().unwrap().to_string();
    api.screen(&json!({ "do": "emergencyEnd", "id": id })).unwrap();
    assert!(!em.boxes.holds(&id) && !em.worker.holds(&id), "the shares are deleted");
    assert_eq!(*em.rotations.lock().unwrap(), 1);
    let t1 = t0 + 100 * day;
    em.worker.request(&id2, Time::Worker(t1)).unwrap();
    em.boxes.request(&id2, Time::Boxes { earliest: t1, latest: t1 }).unwrap();
    let ws = em.worker.release(&id2, Time::Worker(t1 + 7 * day)).unwrap();
    let bs = em.boxes.release(&id2, Time::Boxes { earliest: t1 + 7 * day, latest: t1 + 7 * day }).unwrap();
    let new_key = read(&bs, &ws, &em.grantee).unwrap();
    assert_eq!(new_key, *em.key.lock().unwrap());
    assert_ne!(new_key, vec![1u8; 32], "the old key is not what the second grantee gets");
    // a refusal reaches both holders
    api.screen(&json!({ "do": "emergencyRefuse", "id": id2 })).unwrap();
    assert_eq!(em.worker.release(&id2, Time::Worker(t1 + 90 * day)), Err(Refused::Refused));
    assert_eq!(em.boxes.release(&id2, Time::Boxes { earliest: t1 + 90 * day, latest: t1 + 90 * day }), Err(Refused::Refused));
    assert!(api.screen(&json!({ "do": "emergencyRefuse", "id": "nope" })).is_err());
}

// Shared folders as the apps see them (passwords.md, Sharing; threats: a write below
// Write, an item that is in a folder the member cannot reach, a removed member's
// collection staying, a move that loses the item): an organisation per sharing
// account, a collection per folder, items under the organisation's key
#[test]
fn shared_folders() {
    use commonty_passwords::crypto::RsaKey;
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    // the organisations: Commonty's own, and one per sharing account, the member a plain User in each
    let orgs = sync["profile"]["organizations"].as_array().unwrap();
    assert_eq!(orgs.len(), 3);
    assert!(orgs.iter().all(|o| o["type"] == 2));
    let rsa = RsaKey::from_pkcs8(&user.decrypt_str(answer["PrivateKey"].as_str().unwrap()).unwrap()).unwrap();
    let org_of = |name: &str| orgs.iter().find(|o| o["name"] == name).unwrap_or_else(|| panic!("{name}")).clone();
    let org_key = |name: &str| SymKey::from_bytes(&rsa.decrypt(&org_of(name)["key"].as_str().unwrap().parse().unwrap()).unwrap()).unwrap();
    assert_ne!(org_key("ben").to_bytes().to_vec(), org_key("cat").to_bytes().to_vec(), "an organisation key each");
    // collections: Write for Family, view only for Team
    let cols = sync["collections"].as_array().unwrap();
    let fam = cols.iter().find(|c| c["id"] == "11111111-aaaa-4aaa-8aaa-111111111111").unwrap();
    let team = cols.iter().find(|c| c["id"] == "22222222-bbbb-4bbb-8bbb-222222222222").unwrap();
    assert_eq!((fam["readOnly"].clone(), team["readOnly"].clone(), fam["organizationId"].clone()), (json!(false), json!(true), org_of("ben")["id"].clone()));
    assert_eq!(org_key("ben").decrypt_text(fam["name"].as_str().unwrap()).unwrap().as_str(), "Family");
    // the items, under their organisation's key, edit only where Write
    let netflix = sync["ciphers"].as_array().unwrap().iter().find(|c| c["id"] == "aaaaaaaa-0000-4000-8000-000000000001").unwrap().clone();
    let wiki = sync["ciphers"].as_array().unwrap().iter().find(|c| c["id"] == "bbbbbbbb-0000-4000-8000-000000000002").unwrap().clone();
    assert_eq!((netflix["edit"].clone(), wiki["edit"].clone(), netflix["organizationId"].clone()), (json!(true), json!(false), org_of("ben")["id"].clone()));
    assert_eq!(cipher::open(&netflix, &org_key("ben")).unwrap()["name"], "Netflix");
    assert!(cipher::open(&netflix, &user).is_err(), "not under the user's own key");
    assert!(cipher::open(&wiki, &org_key("ben")).is_err(), "not under another account's");

    // a change at Write goes to the folder; at Read it does not
    let mut changed = cipher::seal(&json!({ "type": 1, "name": "Netflix 2", "login": { "password": "q" } }), &org_key("ben")).unwrap();
    changed["organizationId"] = org_of("ben")["id"].clone();
    let (s, saved) = put_json(&d, "/api/ciphers/aaaaaaaa-0000-4000-8000-000000000001", &token, &changed);
    assert_eq!(s, 200, "{saved}");
    assert_eq!(d.host.shared.0.lock().unwrap()[0].items[0]["name"], "Netflix 2");
    let mut denied = cipher::seal(&json!({ "type": 1, "name": "Wiki 2", "login": { "password": "q" } }), &org_key("cat")).unwrap();
    denied["organizationId"] = org_of("cat")["id"].clone();
    assert_eq!(put_json(&d, "/api/ciphers/bbbbbbbb-0000-4000-8000-000000000002", &token, &denied).0, 403);
    assert_eq!(call(&d, "DELETE", "/api/ciphers/bbbbbbbb-0000-4000-8000-000000000002", Some(&token), None).0, 403);
    assert_eq!(d.host.shared.0.lock().unwrap()[1].items[0]["name"], "Wiki");

    // new in a folder: made there, with a folder's items under its organisation's key. Not in a folder at Read
    let fresh = cipher::seal(&json!({ "type": 1, "name": "Disney", "login": { "password": "z" } }), &org_key("ben")).unwrap();
    let (s, made) = post_json(&d, "/api/ciphers/create", Some(&token), &json!({ "cipher": fresh, "collectionIds": ["11111111-aaaa-4aaa-8aaa-111111111111"] }));
    assert_eq!(s, 200, "{made}");
    assert_eq!(d.host.shared.0.lock().unwrap()[0].items.len(), 2);
    let fresh = cipher::seal(&json!({ "type": 1, "name": "Nope", "login": { "password": "z" } }), &org_key("cat")).unwrap();
    assert_eq!(post_json(&d, "/api/ciphers/create", Some(&token), &json!({ "cipher": fresh, "collectionIds": ["22222222-bbbb-4bbb-8bbb-222222222222"] })).0, 403);
    assert_eq!(post_json(&d, "/api/ciphers/create", Some(&token), &json!({ "cipher": fresh, "collectionIds": ["33333333-cccc-4ccc-8ccc-333333333333"] })).0, 404, "a folder the member does not reach");

    // moving a vault item into the folder: written there, then gone from the vault
    let mine = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 1, "name": "Mine", "login": { "password": "m" } }), &user).unwrap()).1;
    let mid = mine["id"].as_str().unwrap().to_string();
    let moved = cipher::seal(&json!({ "type": 1, "name": "Mine", "login": { "password": "m" } }), &org_key("ben")).unwrap();
    let (s, _) = put_json(&d, &format!("/api/ciphers/{mid}/share"), &token, &json!({ "cipher": moved, "collectionIds": ["11111111-aaaa-4aaa-8aaa-111111111111"] }));
    assert_eq!(s, 200);
    assert!(d.host.shared.0.lock().unwrap()[0].items.iter().any(|r| r["id"] == mid.as_str()));
    assert!(!d.host.store.0.lock().unwrap().contains_key(&format!("items/{mid}.json")));
    // into a view-only folder it does not move, and stays where it was
    let mine2 = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 1, "name": "Mine 2", "login": { "password": "m" } }), &user).unwrap()).1;
    let mid2 = mine2["id"].as_str().unwrap().to_string();
    let moved = cipher::seal(&json!({ "type": 1, "name": "Mine 2", "login": { "password": "m" } }), &org_key("cat")).unwrap();
    assert_eq!(put_json(&d, &format!("/api/ciphers/{mid2}/share"), &token, &json!({ "cipher": moved, "collectionIds": ["22222222-bbbb-4bbb-8bbb-222222222222"] })).0, 403);
    assert!(d.host.store.0.lock().unwrap().contains_key(&format!("items/{mid2}.json")));

    // removed from a folder's members: it is no longer listed, and the apps drop it at their next sync
    d.host.shared.0.lock().unwrap().remove(1);
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    assert_eq!(sync["collections"].as_array().unwrap().len(), 1);
    assert!(sync["ciphers"].as_array().unwrap().iter().all(|c| c["id"] != "bbbbbbbb-0000-4000-8000-000000000002"));
    assert_eq!(sync["profile"]["organizations"].as_array().unwrap().len(), 2);
    assert_eq!(get(&d, "/api/ciphers/bbbbbbbb-0000-4000-8000-000000000002", Some(&token)).0, 404);
}

// what a shared folder does not take stays the person's own
#[test]
fn a_refused_move_loses_nothing() {
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let folder = d.host.shared.0.lock().unwrap()[0].id.clone();
    let mut item = json!({ "type": 1, "name": "Mine", "notes": "refused", "login": { "username": "ana", "password": "made-up" } });
    let id = api.screen(&json!({ "do": "save", "item": item })).unwrap()["id"].clone();
    let go = || api.screen(&json!({ "do": "sharedMove", "folder": folder, "id": id }));
    let mine = || api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().iter().find(|r| r["id"] == id).cloned();
    assert_eq!(go().unwrap_err(), "too large");
    assert_eq!(mine().unwrap()["login"]["password"], "made-up");
    item = mine().unwrap();
    item["notes"] = "short".into();
    api.screen(&json!({ "do": "save", "item": item })).unwrap();
    go().unwrap();
    assert!(mine().is_none(), "moved once it is taken");
}

// An app moves an entry into a shared folder with its own copy of it, and the person's own then goes:
// only where that copy has everything the entry has
#[test]
fn a_move_by_an_app_loses_nothing() {
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let rsa = commonty_passwords::crypto::RsaKey::from_pkcs8(&user.decrypt_str(answer["PrivateKey"].as_str().unwrap()).unwrap()).unwrap();
    let (_, sync) = get(&d, "/api/sync", Some(&token));
    let ben = sync["profile"]["organizations"].as_array().unwrap().iter().find(|o| o["name"] == "ben").unwrap();
    let ben = SymKey::from_bytes(&rsa.decrypt(&ben["key"].as_str().unwrap().parse().unwrap()).unwrap()).unwrap();
    let entry = |password: &str| json!({ "type": 1, "name": "Bank", "notes": "a note", "login": { "username": "ana", "password": password, "uris": [{ "uri": "https://bank.example", "match": null }] } });
    let make = |password: &str| post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&entry(password), &user).unwrap()).1;
    let mine = |id: &str| d.host.store.0.lock().unwrap().contains_key(&format!("items/{id}.json"));
    let there = |id: &str| d.host.shared.0.lock().unwrap()[0].items.iter().find(|r| r["id"] == id).cloned();
    let sent = |id: &str, item: &Value, known: Option<&str>| {
        let mut c = cipher::seal(item, &ben).unwrap();
        if let Some(k) = known {
            c["lastKnownRevisionDate"] = k.into();
        }
        put_json(&d, &format!("/api/ciphers/{id}/share"), &token, &json!({ "cipher": c, "collectionIds": ["11111111-aaaa-4aaa-8aaa-111111111111"] })).0
    };
    let long_ago = "2020-01-01T00:00:00.000Z";

    // an app that knew only the older version: refused, and the newer one stays
    let made = make("newer");
    let id = made["id"].as_str().unwrap();
    assert_eq!(sent(id, &entry("older"), Some(long_ago)), 400);
    assert_eq!((mine(id), there(id)), (true, None));
    // one that does not say which it knew: refused where anything is missing or other
    assert_eq!(sent(id, &entry("older"), None), 400);
    let mut less = entry("newer");
    less.as_object_mut().unwrap().remove("notes");
    assert_eq!(sent(id, &less, None), 400);
    let mut less = entry("newer");
    less["login"]["uris"] = json!([]);
    assert_eq!(sent(id, &less, None), 400);
    assert_eq!((mine(id), there(id)), (true, None));
    // several at once is no call of this server: nothing is moved
    let c = cipher::seal(&entry("older"), &ben).unwrap();
    assert_eq!(put_json(&d, "/api/ciphers/share", &token, &json!({ "ciphers": [c], "collectionIds": ["11111111-aaaa-4aaa-8aaa-111111111111"] })).0, 404);
    assert!(mine(id));
    // the whole of it, or a change made on the newest: moved
    assert_eq!(sent(id, &entry("newer"), None), 200);
    assert_eq!((mine(id), there(id).unwrap()["login"]["password"].clone()), (false, json!("newer")));
    let made = make("first");
    let id = made["id"].as_str().unwrap();
    assert_eq!(sent(id, &entry("second"), made["revisionDate"].as_str()), 200);
    assert_eq!((mine(id), there(id).unwrap()["login"]["password"].clone()), (false, json!("second")));

    // with a file attached it stays, file and all
    let made = make("file");
    let id = made["id"].as_str().unwrap();
    let api = d.p.api().unwrap().clone();
    api.screen(&json!({ "do": "attachmentAdd", "id": id, "name": "key.txt", "data": "dGhlIGtleQ==" })).unwrap();
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    let now = list["items"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["revisionDate"].as_str().unwrap().to_string();
    assert_eq!(sent(id, &entry("file"), Some(&now)), 400);
    assert_eq!((mine(id), there(id)), (true, None));
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(commonty_passwords::vault::attachments(list["items"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()).len(), 1);
}

#[test]
fn shared_folders_from_the_screen() {
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(list["shared"].as_array().unwrap().len(), 2);
    assert_eq!((list["shared"][0]["write"].clone(), list["shared"][1]["write"].clone()), (json!(true), json!(false)));
    let (fam, team) = ("11111111-aaaa-4aaa-8aaa-111111111111", "22222222-bbbb-4bbb-8bbb-222222222222");
    // new, changed and deleted at Write; nothing at Read
    let made = api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": { "type": 1, "name": "Hulu", "login": { "password": "h" } } })).unwrap();
    assert_eq!(d.host.shared.0.lock().unwrap()[0].items.len(), 2);
    let mut again = made.clone();
    again["name"] = "Hulu 2".into();
    api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": again, "revisionDate": made["revisionDate"] })).unwrap();
    assert_eq!(d.host.shared.0.lock().unwrap()[0].items.iter().filter(|r| r["name"] == "Hulu 2").count(), 1);
    assert!(api.screen(&json!({ "do": "sharedSave", "folder": team, "item": { "type": 1, "name": "x" } })).is_err());
    assert!(api.screen(&json!({ "do": "sharedDelete", "folder": team, "id": "bbbbbbbb-0000-4000-8000-000000000002" })).is_err());
    assert!(api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": { "id": "bbbbbbbb-0000-4000-8000-000000000002", "type": 1, "name": "x" } })).is_err(), "another folder's item");
    assert!(api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": { "type": 1, "name": "k", "key": "2.AAAA" } })).is_err());
    assert!(api.screen(&json!({ "do": "sharedSave", "folder": "no-such", "item": { "type": 1, "name": "x" } })).is_err());
    // somebody else changed it since it was opened: theirs stays, this one goes beside it
    let family = |f: &dyn Fn(&Value) -> bool| d.host.shared.0.lock().unwrap()[0].items.iter().filter(|r| f(r)).count();
    let mut late = made.clone();
    late["name"] = "Hulu late".into();
    let beside = api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": late, "revisionDate": made["revisionDate"] })).unwrap();
    assert_ne!(beside["id"], made["id"]);
    assert_eq!((family(&|r| r["name"] == "Hulu 2"), family(&|r| r["name"] == "Hulu late")), (1, 1));
    // into its Trash and out again, and gone for good only from there and only as it was seen
    let now = |id: &Value| d.host.shared.0.lock().unwrap()[0].items.iter().find(|r| r["id"] == *id).unwrap()["revisionDate"].clone();
    let act = |what: &str, on: bool, seen: Value| api.screen(&json!({ "do": what, "folder": fam, "id": made["id"], "on": on, "revisionDate": seen }));
    assert!(act("sharedDelete", true, now(&made["id"])).is_err(), "not from the list itself");
    assert!(act("sharedTrash", true, made["revisionDate"].clone()).is_err(), "changed since it was seen");
    act("sharedTrash", true, now(&made["id"])).unwrap();
    assert_eq!(family(&|r| r["id"] == made["id"] && r["deletedDate"].is_string() && r["login"]["password"] == "h"), 1);
    act("sharedTrash", false, now(&made["id"])).unwrap();
    assert_eq!(family(&|r| r["id"] == made["id"] && r["deletedDate"].is_null()), 1);
    let trashed = act("sharedTrash", true, now(&made["id"])).unwrap();
    assert!(act("sharedDelete", true, made["revisionDate"].clone()).is_err());
    act("sharedDelete", true, trashed["revisionDate"].clone()).unwrap();
    assert_eq!(family(&|r| r["id"] == made["id"]), 0);
    // what is not read is said
    d.host.shared.0.lock().unwrap()[0].unread = 2;
    assert_eq!(api.screen(&json!({ "do": "items" })).unwrap()["shared"][0]["unread"], 2);
}

// what was typed in a shared folder and not saved: into that folder, or it stays unfinished
#[test]
fn unfinished_in_a_shared_folder() {
    let d = device();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let api = d.p.api().unwrap().clone();
    sign_in(&d, approve);
    let dir = tempfile::tempdir().unwrap();
    let (fam, team) = ("11111111-aaaa-4aaa-8aaa-111111111111", "22222222-bbbb-4bbb-8bbb-222222222222");
    let old = api.screen(&json!({ "do": "sharedSave", "folder": fam, "item": { "type": 1, "name": "Hulu", "login": { "password": "h" } } })).unwrap();
    let mut changed = old.clone();
    changed["login"]["password"] = "typed".into();
    changed["_shared"] = json!({ "folder": fam });
    let keep = |name: &str, item: &Value| api.draft(dir.path(), &json!({ "do": "draftKeep", "name": name, "item": item })).unwrap();
    keep("a", &changed);
    keep("b", &json!({ "type": 1, "name": "New there", "login": {}, "_shared": { "folder": fam } }));
    keep("c", &json!({ "type": 1, "name": "View only", "login": {}, "_shared": { "folder": team } }));
    assert_eq!(api.save_unfinished(dir.path()).unwrap(), 1, "the folder one may only view");
    let left = api.draft(dir.path(), &json!({ "do": "draftRead" })).unwrap();
    assert_eq!(left["drafts"][0]["item"]["name"], "View only");
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    let there = list["shared"][0]["items"].as_array().unwrap();
    assert!(there.iter().any(|r| r["id"] == old["id"] && r["login"]["password"] == "typed" && r["_shared"].is_null()));
    assert!(there.iter().any(|r| r["name"] == "New there"));
    assert!(list["items"].as_array().unwrap().is_empty(), "none among the person's own");
}

// Other people choose the ids in their folders: an app's change of the member's own entry
// never lands in a folder, and one id in two folders is changed in neither
#[test]
fn an_id_somebody_else_chose_takes_nothing_of_the_members() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let user = user_key(&d, &answer);
    let mine = post_json(&d, "/api/ciphers", Some(&token), &cipher::seal(&json!({ "type": 1, "name": "Mine", "login": { "password": "m" } }), &user).unwrap()).1;
    let id = mine["id"].as_str().unwrap().to_string();
    d.host.shared_on.store(true, std::sync::atomic::Ordering::SeqCst);
    let theirs = json!({ "id": id, "type": 1, "name": "Bait", "login": { "password": "x" }, "revisionDate": null });
    d.host.shared.0.lock().unwrap()[0].items.push(theirs.clone());
    let changed = cipher::seal(&json!({ "type": 1, "name": "Mine", "login": { "password": "new and secret" } }), &user).unwrap();
    assert_eq!(put_json(&d, &format!("/api/ciphers/{id}"), &token, &changed).0, 200);
    assert_eq!(d.host.shared.0.lock().unwrap()[0].items.last(), Some(&theirs));
    let twice = "bbbbbbbb-0000-4000-8000-000000000002";
    d.host.shared.0.lock().unwrap()[0].items.push(json!({ "id": twice, "type": 1, "name": "Bait 2", "login": {} }));
    assert_eq!(call(&d, "DELETE", &format!("/api/ciphers/{twice}"), Some(&token), None).0, 404);
}

// The model of what the pinned clients call (passwords.md, Bitwarden API it implements): every
// route the list names has a handler here. A route that answers "Not found." is one nobody wrote;
// "Resource not found." and the like are a handler saying the thing asked for is not there. The
// daily run (clients.toml) adds the routes a newer client calls to this table when it finds one
#[test]
fn every_route_the_clients_call_has_a_handler() {
    let d = device();
    let (_, answer) = sign_in(&d, approve);
    let token = answer["access_token"].as_str().unwrap().to_string();
    let id = "11111111-1111-4111-8111-111111111111";
    let routes: &[(&str, String)] = &[
        ("GET", "/api/config".into()), ("GET", "/api/accounts/profile".into()), ("PUT", "/api/accounts/profile".into()),
        ("GET", "/api/accounts/revision-date".into()), ("POST", "/api/accounts/request-otp".into()), ("POST", "/api/accounts/verify-otp".into()),
        ("POST", "/api/accounts/set-key-connector-key".into()), ("POST", "/api/accounts/key-management/user-key-id".into()),
        ("GET", "/api/sync".into()), ("GET", "/api/ciphers".into()), ("POST", "/api/ciphers".into()), ("POST", "/api/ciphers/create".into()),
        ("GET", format!("/api/ciphers/{id}")), ("PUT", format!("/api/ciphers/{id}")), ("DELETE", format!("/api/ciphers/{id}")),
        ("PUT", format!("/api/ciphers/{id}/delete")), ("PUT", format!("/api/ciphers/{id}/restore")), ("PUT", format!("/api/ciphers/{id}/partial")),
        ("PUT", format!("/api/ciphers/{id}/share")), ("GET", format!("/api/ciphers/{id}/details")),
        ("PUT", "/api/ciphers/delete".into()), ("PUT", "/api/ciphers/restore".into()), ("POST", "/api/ciphers/move".into()), ("POST", "/api/ciphers/import".into()),
        ("POST", format!("/api/ciphers/{id}/attachment/v2")), ("GET", format!("/api/ciphers/{id}/attachment/abc")), ("DELETE", format!("/api/ciphers/{id}/attachment/abc")),
        ("GET", "/api/folders".into()), ("POST", "/api/folders".into()), ("PUT", format!("/api/folders/{id}")), ("DELETE", format!("/api/folders/{id}")),
        ("GET", "/api/settings/domains".into()), ("PUT", "/api/settings/domains".into()), ("GET", "/api/devices/knowndevice".into()),
        ("PUT", "/api/devices/identifier/abc/token".into()), ("GET", "/api/auth-requests/pending".into()), ("GET", "/api/notifications".into()),
        ("POST", "/events/collect".into()), ("GET", "/api/sends".into()),
    ];
    for (m, p) in routes {
        let (s, b) = call(&d, m, p, Some(&token), Some(("application/json", b"{}".to_vec())));
        let msg = b["message"].as_str().unwrap_or("");
        assert!(!(s == 404 && msg == "Not found."), "{m} {p} has no handler ({s} {b})");
        assert_ne!(s, 405, "{m} {p}");
        assert_ne!(s, 500, "{m} {p}: {b}");
    }
}

#[test]
fn attachments_from_the_screen() {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let d = device();
    let api = d.p.api().unwrap().clone();
    let (_, _) = sign_in(&d, approve);
    let item = api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "Bank", "login": { "password": "p" } } })).unwrap();
    let id = item["id"].as_str().unwrap();
    let with = api.screen(&json!({ "do": "attachmentAdd", "id": id, "name": "C:\\docs\\statement.pdf", "data": b64.encode(b"%PDF statement") })).unwrap();
    let att = with["commontyAttachments"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(with["commontyAttachments"][0]["fileName"], "statement.pdf", "a path is only its last part");
    let got = api.screen(&json!({ "do": "attachmentGet", "id": id, "attachment": att })).unwrap();
    assert_eq!((got["name"].as_str(), b64.decode(got["data"].as_str().unwrap()).unwrap()), (Some("statement.pdf"), b"%PDF statement".to_vec()));
    // seen from an app: listed, and opened by the download address
    let list = api.screen(&json!({ "do": "items" })).unwrap();
    assert_eq!(list["items"][0]["commontyAttachments"][0]["size"], 14);
    // refused: no such item, a name that is no name, a file that did not arrive, too big, another attachment
    assert!(api.screen(&json!({ "do": "attachmentAdd", "id": "nope", "name": "a", "data": "" })).is_err());
    assert!(api.screen(&json!({ "do": "attachmentAdd", "id": id, "name": "..", "data": "" })).is_err());
    assert!(api.screen(&json!({ "do": "attachmentAdd", "id": id, "name": "a", "data": "!!!" })).is_err());
    let big = b64.encode(vec![0u8; commonty_passwords::vault::MOST_HELD as usize + 1]);
    assert!(api.screen(&json!({ "do": "attachmentAdd", "id": id, "name": "big", "data": big })).is_err());
    assert!(api.screen(&json!({ "do": "attachmentGet", "id": id, "attachment": "ffffffffffffffffffffffffffffffff" })).is_err());
    // taken off: it cannot be opened any more, and its file waits, as above
    let gone = api.screen(&json!({ "do": "attachmentDelete", "id": id, "attachment": att })).unwrap();
    assert!(gone["commontyAttachments"].is_null());
    assert!(api.screen(&json!({ "do": "attachmentGet", "id": id, "attachment": att })).is_err());
    assert!(d.host.store.0.lock().unwrap().contains_key(&format!("files/{id}/{att}")));
}

// unfinished entries (draft.rs): kept as they are typed, over a lock, a draft for each entry and for each new
// entry, sealed as a whole under a key made from the entries' own, never in the vault's storage and nowhere in
// the app's folder in the clear
#[test]
fn unfinished_entries_are_kept_over_a_lock_and_found_nowhere_in_the_clear() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let dir = d.host.icons.dir.lock().unwrap().clone().unwrap();
    assert!(api.draft(&dir, &json!({ "do": "draftRead" })).is_err(), "closed: nothing is read");
    assert!(api.draft(&dir, &json!({ "do": "draftKeep", "name": "n1", "item": { "type": 1, "name": "Bank" } })).is_err(), "closed: nothing is kept");
    let keys = commonty_passwords::keys::DeviceKeys::new().unwrap();
    let bytes = keys.to_bytes();
    api.open(keys, None).unwrap();
    let mail = api.screen(&json!({ "do": "save", "item": { "type": 1, "name": "Mail", "login": { "username": "ana", "password": "old" } } })).unwrap();
    let id = mail["id"].as_str().unwrap().to_string();
    // typing two new entries, and changing an existing one; a field the code does not know rides along
    api.draft(&dir, &json!({ "do": "draftKeep", "name": "first-new", "item": { "type": 1, "name": "Half done", "login": { "username": "bo", "password": "correct horse battery" } } })).unwrap();
    api.draft(&dir, &json!({ "do": "draftKeep", "name": "second-new", "item": { "type": 2, "name": "Second one", "notes": "another typed note" } })).unwrap();
    api.draft(&dir, &json!({ "do": "draftKeep", "name": id, "item": { "id": id, "type": 1, "folderId": "folder-77aa", "name": "Mail", "mysteryField": "zz-secret-in-an-unknown-field", "login": { "username": "ana", "password": "second typed pass" } } })).unwrap();
    // the vault holds only the saved entry; no storage file holds a draft
    assert_eq!(api.screen(&json!({ "do": "items" })).unwrap()["items"].as_array().unwrap().len(), 1);
    // the app's whole folder, every file's bytes and every name: nothing typed, no id, no field name
    let mut all = Vec::new();
    let mut stack = vec![dir.clone()];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).unwrap().flatten() {
            all.extend(e.file_name().to_string_lossy().as_bytes());
            if e.path().is_dir() {
                stack.push(e.path());
            } else if let Ok(b) = std::fs::read(e.path()) {
                all.extend(b);
            }
        }
    }
    for word in ["correct horse battery", "second typed pass", "Half done", "another typed note", "zz-secret-in-an-unknown-field", "mysteryField", "folder-77aa", "folderId", &id] {
        assert!(!all.windows(word.len()).any(|w| w == word.as_bytes()), "{word} is in the clear in the app's folder");
    }
    // a lock in the middle of typing: Passwords closes; the next opening, with the same keys, has all three
    api.close();
    assert!(api.draft(&dir, &json!({ "do": "draftRead" })).is_err(), "locked: nothing is read");
    api.open(commonty_passwords::keys::DeviceKeys::from_bytes(&bytes).unwrap(), None).unwrap();
    let back = api.draft(&dir, &json!({ "do": "draftRead" })).unwrap();
    let drafts = back["drafts"].as_array().unwrap();
    assert_eq!(drafts.len(), 3);
    assert!(drafts.iter().any(|x| x["name"] == id.as_str() && x["item"]["mysteryField"] == "zz-secret-in-an-unknown-field" && x["item"]["login"]["password"] == "second typed pass"));
    assert!(drafts.iter().any(|x| x["name"] == "first-new" && x["item"]["name"] == "Half done"));
    // the entry is deleted for good elsewhere: its draft is still whole, what was typed is not lost
    api.screen(&json!({ "do": "purge", "id": id })).unwrap();
    assert_eq!(api.draft(&dir, &json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().len(), 3);
    // discarding one leaves the others
    api.draft(&dir, &json!({ "do": "draftDrop", "name": "first-new" })).unwrap();
    assert_eq!(api.draft(&dir, &json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().len(), 2);
    api.draft(&dir, &json!({ "do": "draftDrop", "name": id })).unwrap();
    api.draft(&dir, &json!({ "do": "draftDrop", "name": "second-new" })).unwrap();
    assert!(api.draft(&dir, &json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().is_empty());
    // the keys of another opening open nothing, and do not remove what is not theirs
    api.draft(&dir, &json!({ "do": "draftKeep", "name": "again", "item": { "type": 1, "name": "again" } })).unwrap();
    api.close();
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    assert!(api.draft(&dir, &json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().is_empty());
    api.close();
    api.open(commonty_passwords::keys::DeviceKeys::from_bytes(&bytes).unwrap(), None).unwrap();
    assert_eq!(api.draft(&dir, &json!({ "do": "draftRead" })).unwrap()["drafts"].as_array().unwrap().len(), 1, "it was not removed by another key");
}

// Passwords made (passwords.md): kept only while Passwords is open, over a
// lock, for these keys alone; in the clear nowhere, in no record and no error
#[test]
fn passwords_made_are_kept_over_a_lock_and_found_nowhere_in_the_clear() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let dir = d.host.icons.dir.lock().unwrap().clone().unwrap();
    let does = |what: &str| api.made(&dir, &json!({ "do": what, "password": "Xq7-made-up-one" }));
    for what in ["madeKeep", "madeRead", "madeClear"] {
        assert_eq!(does(what), Err("Passwords is closed".into()), "closed");
    }
    let keys = commonty_passwords::keys::DeviceKeys::new().unwrap();
    let bytes = keys.to_bytes();
    api.open(keys, None).unwrap();
    does("madeKeep").unwrap();
    let long = api.made(&dir, &json!({ "do": "madeKeep", "password": "Xq7-made-up-one".repeat(40) })).unwrap_err();
    assert!(!long.contains("Xq7"), "{long}");
    assert!(d.host.store.0.lock().unwrap().is_empty(), "nothing in the member's storage");
    let mut stack = vec![dir.clone()];
    while let Some(p) = stack.pop() {
        for e in std::fs::read_dir(&p).unwrap().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                assert!(!std::fs::read(e.path()).unwrap().windows(7).any(|w| w == b"Xq7-mad"), "in the clear in {:?}", e.path());
            }
        }
    }
    api.close();
    assert!(does("madeRead").is_err(), "locked");
    api.open(commonty_passwords::keys::DeviceKeys::from_bytes(&bytes).unwrap(), None).unwrap();
    let back = does("madeRead").unwrap();
    assert_eq!((back["made"].as_array().unwrap().len(), back["made"][0]["password"].as_str()), (1, Some("Xq7-made-up-one")));
    does("madeClear").unwrap();
    assert_eq!(does("madeRead").unwrap(), json!({ "made": [] }));
}

// Threat (extension.md, Safety): a program behind the browser writes what it
// likes among the passwords made. Only one made for a browser since the
// opening is kept from there, once it is used, and nothing is answered
#[test]
fn a_browser_keeps_only_a_password_that_was_made_for_it() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let dir = d.host.icons.dir.lock().unwrap().clone().unwrap();
    let used = |p: &str| api.made(&dir, &json!({ "do": "madeUsed", "password": p }));
    let kept = || api.made(&dir, &json!({ "do": "madeRead" })).unwrap()["made"].as_array().unwrap().iter().map(|m| m["password"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let make = || api.screen(&json!({ "do": "make", "length": 20, "symbols": true })).unwrap()["password"].as_str().unwrap().to_string();
    assert!(used("Xq7-made-up-one").is_err(), "closed");
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    let (first, second) = (make(), make());
    assert!(kept().is_empty(), "made, not used");
    let e = used("Xq7-made-up-one").unwrap_err();
    assert!(!e.contains("Xq7"), "{e}");
    assert_eq!(used(&second), Ok(Value::Null));
    assert_eq!(kept(), std::slice::from_ref(&second));
    api.close();
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    assert!(used(&first).is_err(), "made in the opening before");
}

// Threat (extension.md, Safety): a program behind the browser reads the names
// of all logins through the popup's search. More than a hundred in an hour are
// asked about in the app; what fits a site named with it counts as a site
#[test]
fn a_search_through_everything_is_asked_about() {
    let d = device();
    let api = d.p.api().unwrap().clone();
    let store = d.host.store.clone();
    for n in 0..120 {
        let id = format!("{n:08}-0000-4000-8000-000000000000");
        let r = json!({ "id": id, "type": 1, "name": format!("Shop {n:03}"), "login": { "username": "ana", "password": "s3cret", "uris": [{ "uri": format!("https://s{n}.example") }] }, "revisionDate": "2026-01-01T00:00:00.000Z", "deletedDate": null });
        store.put(&format!("items/{id}.json"), r.to_string().as_bytes()).unwrap();
    }
    let find = |text: &str, origin: Value| api.screen(&json!({ "do": "find", "text": text, "origin": origin }));
    assert!(find("shop", Value::Null).is_err(), "closed");
    api.open(commonty_passwords::keys::DeviceKeys::new().unwrap(), None).unwrap();
    let v = find("shop", json!("https://s7.example")).unwrap();
    assert_eq!((v["logins"].as_array().unwrap().len(), &v["logins"][0]["name"]), (8, &json!("Shop 007")));
    assert!(!v.to_string().contains("s3cret"));
    let asked = json!({ "ask": { "what": "found", "most": 100 } });
    let went = (0..120).position(|n| find(&format!("shop {n:03}"), Value::Null).unwrap() == asked).unwrap();
    assert!((98..=101).contains(&went), "{went}");
    assert_eq!(find("shop 000", Value::Null).unwrap()["logins"].as_array().unwrap().len(), 1, "one shown already goes on");
    api.screen(&json!({ "do": "answered", "what": "found", "yes": true })).unwrap();
    assert!(find("shop 119", Value::Null).unwrap()["logins"].is_array());
    // naming site after site with it is no way round the limit on sites
    let went = (0..40).position(|n| find("shop", json!(format!("https://s{n}.example"))).unwrap()["ask"]["what"] == "sites").unwrap();
    assert_eq!(went, 30);
    assert!(find("shop", json!("https://a/b")).is_err());
}

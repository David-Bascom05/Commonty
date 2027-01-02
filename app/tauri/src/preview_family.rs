//! The preview's two people (preview.rs): the one who looks, and Ada, a member
//! of the same family. Their users service and their boxes are in this process,
//! on this computer alone, and keep what they have in the preview's folder; so
//! an album is shared, liked and commented on through the app's own path.
use crate::services::prelude::*;
use commonty_accounts::codes::{invite_code, invite_key, new_secret};
use commonty_accounts::transport::Http;
use commonty_accounts::{Speaker, Users};
use commonty_accounts_worker::local::serve_kept;
use commonty_app_core::commands::SignIn;
use commonty_app_core::org::Org;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_device::testing::{box_gate, first_invite, place_id, runtime, serve_box_at, ssh_key, Kind};
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use zeroize::Zeroizing;

// (the preview has no network but this computer's own: nothing else is there)
const AT: &str = "127.0.0.1:47811";
const OWNER: [u8; 32] = [7; 32];
const ALBUM: &str = "Our summer";

static ADA: OnceLock<Device> = OnceLock::new();

fn folder(dir: &Path) -> PathBuf { dir.join("preview-family") }

/// Whether this folder has the two, or is a new one; not one an older preview began
pub fn here(dir: &Path) -> bool { folder(dir).is_dir() || !dir.join("preview-made").exists() }

fn names() -> SigningKey { SigningKey::from_bytes(&[77; 32]) }

fn device_at(dir: &Path, url: &str, admin: &str) -> Device {
    let keys = Box::new(commonty_app_keystore::FileStore::new(dir.join("keys")));
    Device::with_parts(dir, keys, Config {
        transport: Arc::new(Http::new(url)),
        owner: Some(OWNER),
        admins: vec![admin.into()],
        names_key: Some(Speaker::public(&names())),
        ..crate::preview::nowhere()
    }, None, None)
}

/// The one who looks, signed in and unlocked, with Ada beside them
pub fn device(dir: &Path, pin: &str) -> Result<Device, String> {
    let (root, io) = (folder(dir), |e: std::io::Error| e.to_string());
    let made = root.join("made");
    if root.exists() && !made.exists() { return Err("its making was broken off: delete the preview's folder and start again".into()); }
    let first = !made.exists();
    std::fs::create_dir_all(&root).map_err(io)?;
    let (admin, public) = if first { ssh_key(&root) } else {
        (root.join("admin"), std::fs::read_to_string(root.join("admin.pub")).map_err(io)?.trim().to_string())
    };
    let url = format!("http://{}", serve_kept(AT, root.join("users.json"), OWNER, vec![public.clone()], names()).map_err(io)?);
    let both = [device_at(dir, &url, &public), device_at(&root.join("ada"), &url, &public)];
    let typed = || Some(Zeroizing::new(pin.to_string()));
    if first {
        let users = Users::http(&url, OWNER, vec![public]);
        // who invites the two, and is nobody else here
        let begun = invite_key(&*new_secret()?);
        first_invite(&users, &admin, Speaker::public(&begun));
        users.hold(&begun, "house")?;
        let computer = SigningKey::from_bytes(&[6; 32]);
        let house = users.sign_up(&begun, "house", &SigningKey::from_bytes(&[4; 32]), &computer, None)?;
        for (d, name) in both.iter().zip(["preview", "ada"]) {
            let secret = new_secret()?;
            users.invite(&house, &computer, &Speaker::public(&invite_key(&secret)), None, None)?;
            d.sign_in(&SignIn::Hold { invite: invite_code(&secret), name: name.into() })?;
            d.test_sign_up(typed())?;
        }
        for (k, d) in both.iter().enumerate() { std::fs::write(root.join(format!("owner{k}")), d.test_storage_root()).map_err(io)?; }
    }
    // three boxes each, which both know, at the same address at every start: there before the unlock, which asks for them
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    let rt = RT.get_or_init(runtime);
    for k in 0..both.len() as u8 {
        let owner = std::fs::read(root.join(format!("owner{k}"))).map_err(io)?.try_into().map_err(|_| "no box's owner".to_string())?;
        for n in 1..=3u8 {
            let key = SigningKey::from_bytes(&[20 + 10 * k + n; 32]);
            let public = key.verifying_key().to_bytes();
            let gate = box_gate(public, OWNER, Speaker::public(&names()), &url);
            let path = serve_box_at(&format!("127.0.0.1:{}", 47820 + 10 * u16::from(k) + u16::from(n)), rt, &root.join(format!("box{k}{n}")), Kind::Plain, owner, gate, key);
            if first {
                for to in &both {
                    to.with_client_mut(|c| { c.know_box(place_id(&public), &path, &format!("box {k}{n}")).map_err(|e| e.to_string())?; to.net.connect(c); Ok(()) })?;
                }
            }
        }
    }
    // (a box takes nothing signed in the second it started)
    std::thread::sleep(std::time::Duration::from_millis(1100));
    if first { std::fs::write(&made, b"").map_err(io)?; } else {
        for d in &both {
            d.unlock_now(Some(pin), &|_| Ok(()))?;
            d.with_client_mut(|c| { d.net.connect(c); Ok(()) })?;
        }
    }
    let [you, ada] = both;
    let _ = ADA.set(ada);
    Ok(you)
}

// What a step gives once it can be done: a device just signed in still waits
// for its shared keys
fn until<T>(step: impl Fn() -> Result<T, String>) -> Result<T, String> {
    let mut last = step();
    for _ in 0..60 {
        if last.is_ok() { break; }
        std::thread::sleep(std::time::Duration::from_secs(1));
        last = step();
    }
    last
}

/// Once: a family, and an album of it with photos of both, liked and commented
/// on by Ada. `yours`: photos in the library already; `hers`: files for hers.
/// What was made before it was broken off is taken as it is
pub fn share(you: &Device, pin: &str, yours: &[String], hers: &dyn Fn() -> Vec<(String, Vec<u8>, i64)>) -> Result<(), String> {
    let Some(ada) = ADA.get() else { return Ok(()) };
    let (done, at) = (folder(&you.dir).join("shared"), folder(&you.dir).join("family"));
    if done.exists() || yours.len() < 4 { return Ok(()); }
    let org = |v: Value| you.org(&serde_json::from_value::<Org>(v).map_err(|e| e.to_string())?);
    let text = |v: &Value| v.as_str().map(String::from).ok_or("no id was given".to_string());
    let family = match std::fs::read_to_string(&at) {
        Ok(id) => id,
        Err(_) => {
            let id = text(&org(json!({ "do": "found", "name": "family", "kind": "family" }))?["id"])?;
            std::fs::write(&at, &id).map_err(|e| e.to_string())?;
            id
        }
    };
    let album = until(|| {
        let all = you.photos(&json!({ "do": "sharedList" }))?;
        match all.as_array().into_iter().flatten().find(|a| a["name"] == ALBUM) {
            Some(a) => text(&a["album"]),
            None => text(&you.photos(&json!({ "do": "sharedNew", "org": family, "name": ALBUM }))?["album"]),
        }
    })?;
    until(|| org(json!({ "do": "add", "id": family, "username": "ada", "role": "member", "pin": pin })).map(drop).or_else(|e| if e.contains("is in already") { Ok(()) } else { Err(e) }))?;
    // (each device's sync brings the other's keys on)
    let on = |d: &Device, v: &Value| { let mut v = v.clone(); v["album"] = json!(album); d.photos(&v) };
    let ask = |d: &Device, v: Value| until(|| on(d, &v).inspect_err(|_| for d in [you, ada] { let _ = on(d, &json!({ "do": "sharedSync" })); }));
    ask(you, json!({ "do": "sharedAdd", "ids": yours }))?;
    ask(ada, json!({ "do": "sharedSync" }))?;
    let added = ada.photos_add(hers())?;
    let ids: Vec<Value> = added.as_array().into_iter().flatten().map(|a| a["id"].clone()).filter(|i| !i.is_null()).collect();
    if !ids.is_empty() { ask(ada, json!({ "do": "sharedAdd", "ids": ids }))?; }
    for (n, words) in [(0, "This one goes on the wall"), (2, "I had forgotten about this!")] {
        ask(ada, json!({ "do": "sharedTalkDo", "on": yours[n], "act": "say", "text": words }))?;
    }
    for i in &yours[..4] { ask(ada, json!({ "do": "sharedTalkDo", "on": i, "act": "like", "yes": true }))?; }
    ada.photos_talk_send();
    ask(you, json!({ "do": "sharedSync" }))?;
    std::fs::write(&done, b"").map_err(|e| e.to_string())
}

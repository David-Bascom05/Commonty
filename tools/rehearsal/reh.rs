//! The rehearsal's driver: one command on one device's folder, as this
//! version of the app would do it. Appended to the tree's app/tauri tests.
use commonty_accounts::transport::Http;
use commonty_app_core::commands::{Manage, Mail, MailFilter, SignIn};
use commonty_app_keystore::FileStore;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use std::sync::Arc;
use zeroize::Zeroizing;
use commonty_app_device::device::Device;
use commonty_app_device::signin::Config;
use commonty_app_mail::prelude::*;
use commonty_app_org::prelude::*;
use commonty_app_pages::prelude::*;
use commonty_app_passwords::prelude::*;
use commonty_app_photos::prelude::*;
use commonty_app_git::prelude::*;


fn pin() -> Option<Zeroizing<String>> {
    Some(Zeroizing::new("654321".into()))
}

fn key32(v: &Value) -> [u8; 32] {
    hex::decode(v.as_str().unwrap()).unwrap().try_into().unwrap()
}

#[test]
fn reh() {
    let Ok(cmd) = std::env::var("REH") else { return };
    let cmd: Value = serde_json::from_str(&cmd).unwrap();
    let world: Value = serde_json::from_slice(&std::fs::read(cmd["world"].as_str().unwrap()).unwrap()).unwrap();
    crate::services::register();
    // the app's own caps on the relay, as run() sets them; the stand-in is
    // plain http, which counts only when asked to
    if std::env::var("REH_BUDGET").is_ok() {
        commonty_storage_net::relay_budget::count_stand_ins();
        commonty_storage_net::relay_budget::init(commonty_storage_net::relay_budget::DEVICE);
    }
    let dir = std::path::PathBuf::from(cmd["dir"].as_str().unwrap());
    let some = |k: &str| world[k].as_str().map(String::from);
    let d = Device::with_parts(
        &dir,
        Box::new(FileStore::new(dir.join("keys"))),
        Config {
            transport: Arc::new(Http::new("http://127.0.0.1:7001")),
            owner: Some([5; 32]),
            admins: vec![world["admin"].as_str().unwrap().into()],
            boxes: vec![],
            mail_url: some("mail_url"),
            mail_keys: vec![SigningKey::from_bytes(&[93; 32]).verifying_key().to_bytes()],
            names_key: Some(SigningKey::from_bytes(&[91; 32]).verifying_key().to_bytes()),
            users_url: None,
            storage_url: some("storage_url"),
            storage_key: world["storage_key"].as_str().map(|_| key32(&world["storage_key"])),
            transport_relays: Vec::new(),
            domain: "commonty.org".into(),
        },
        None,
        None,
    );
    let d: &'static Device = Box::leak(Box::new(d));
    let t = std::time::Instant::now();
    let out = run(d, &cmd, &world);
    let (ok, v) = match out {
        Ok(v) => (true, v),
        Err(e) => (false, json!(e)),
    };
    println!("REH {}", json!({ "ok": ok, "out": v, "ms": t.elapsed().as_millis() as u64 }));
}

struct Window(&'static Device);
impl commonty_app_passwords::passwords::Shell for Window {
    fn device(&self, f: &mut dyn FnMut(&Device)) { f(self.0) }
    fn tell(&self, _: &str) {}
    fn show(&self) {}
}

fn run(d: &'static Device, cmd: &Value, world: &Value) -> Result<Value, String> {
    let a = |k: &str| cmd[k].as_str().unwrap_or_default().to_string();
    let e = |x: commonty_storage::Error| x.to_string();
    let op = a("op");
    // signing in comes before anything is unlocked
    match op.as_str() {
        "place" => return Ok(json!(commonty_storage_net::config::place_id(&key32(&cmd["key"])))),
        "signup" => {
            d.sign_in(&SignIn::Hold { invite: a("invite"), name: a("name") })?;
            d.test_sign_up(pin())?;
            return Ok(json!({ "root": hex::encode(d.test_storage_root()) }));
        }
        "join" => {
            let s = d.sign_in(&SignIn::Join { name: a("name"), pin: pin() })?;
            return Ok(json!({ "code": s.joining.ok_or("no code shown")?.code }));
        }
        "poll" => {
            let s = d.sign_in(&SignIn::Poll { pin: pin() })?;
            return Ok(json!({ "done": s.done }));
        }
        "status" => return Ok(serde_json::to_value(d.status()).map_err(|x| x.to_string())?),
        _ => {}
    }
    d.unlock(Some("654321")).map_err(|x| format!("unlock: {x}"))?;
    // the boxes, as the app comes to know them
    d.with_client_mut(|c| {
        for b in world["boxes"].as_array().into_iter().flatten() {
            let spec = b[if a("route") == "relay" { "relay" } else { "spec" }].as_str().unwrap();
            c.know_box(b["place"].as_u64().unwrap(), spec, b["name"].as_str().unwrap()).map_err(e)?;
        }
        d.net.connect(c);
        Ok(())
    })?;
    match op.as_str() {
        "invite" => Ok(json!({ "invite": d.test_invite(None) })),
        "approve" => d.manage(&Manage::Approve { code: a("code") }).map(|_| json!(null)),
        "set" => d.set_setting(&a("name"), &cmd["value"]).map(|s| serde_json::to_value(s).unwrap()),
        // as the app saves: kept here, sent when it syncs
        "put" => d.with_client_mut(|c| {
            c.put(&a("name"), a("text").as_bytes()).map_err(e)?;
            c.save().map_err(e)?;
            Ok(json!(null))
        }),
        "locked" => {
            d.lock(commonty_app_core::lock::Why::Asked);
            d.save_locked(&a("name"), a("text").as_bytes()).map(|_| json!(null))
        }
        "sync" => d.with_client_mut(|c| {
            c.take_inbox().map_err(e)?;
            let r = c.sync().map(|r| format!("{r:?}")).map_err(e)?;
            Ok(json!({ "report": r, "waiting": c.waiting_uploads() }))
        }),
        "get" => d.with_client_mut(|c| {
            let _ = c.sync();
            c.get(&a("name")).map(|b| json!(String::from_utf8_lossy(&b))).map_err(e)
        }),
        "list" => d.with_client_mut(|c| Ok(json!(c.list().into_iter().map(|l| l.name).filter(|n| !n.starts_with('.')).collect::<Vec<_>>()))),
        "org" => d.org(&serde_json::from_value(cmd["org"].clone()).map_err(|x| x.to_string())?),
        "shared-save" => d.save_locked(&a("name"), a("text").as_bytes()).map(|_| json!(null)),
        "shared-list" => { let r = d.settings().space.ok_or("no space")?; d.shared_things(&r).map(|v| serde_json::to_value(v).unwrap()) }
        "shared-view" => d.view(&a("name")).map(|v| serde_json::to_value(v).unwrap()),
        "mail-take" => { d.fresh_state()?; d.take_in_mail().map(|n| json!(n)) }
        "mail-list" => d.mail(&Mail::List { filter: MailFilter::default() }),
        "mail-open" => d.mail(&Mail::Open { id: a("id") }),
        "mail-send" => d.mail(&Mail::Send { to: a("to"), subject: a("subject"), body: a("body"), confirm: cmd["confirm"].as_str().map(String::from) }),
        // what the window's service commands do
        "app" => {
            let act = &cmd["action"];
            match a("service").as_str() {
                "pages" => d.pages(act),
                "passwords" => d.passwords(act),
                "photos" => d.photos(act),
                "git" => d.git(commonty_app_git::git::action(act.clone())?),
                s => Err(format!("no service {s}")),
            }
        }
        "photos-add" => {
            let files = cmd["files"].as_array().unwrap().iter().map(|f| (f.as_str().unwrap().rsplit('/').next().unwrap().to_string(), std::fs::read(f.as_str().unwrap()).unwrap(), 0)).collect();
            d.photos_add(files)
        }
        // Passwords as its screen uses it: on, unlocked and set up in this
        // process, then the action
        "pw" => {
            d.passwords(&json!({ "do": "turn", "on": true }))?;
            commonty_app_passwords::passwords::start(d, Arc::new(Window(d)));
            let mut last = d.passwords(&json!({ "do": "unlock", "pin": "654321" }));
            for _ in 0..40 {
                if last.is_ok() { break; }
                std::thread::sleep(std::time::Duration::from_millis(250));
                last = d.passwords(&json!({ "do": "unlock", "pin": "654321" }));
            }
            last?;
            if cmd["setup"] == true { d.passwords(&json!({ "do": "setUp" }))?; }
            let mut action = cmd["action"].clone();
            if let Some(f) = cmd["file"].as_str() {
                use base64::Engine;
                action["data"] = base64::engine::general_purpose::STANDARD.encode(std::fs::read(f).unwrap()).into();
            }
            let mut r = d.passwords(&action);
            if let Ok(v) = &mut r {
                if let Some(data) = v["data"].as_str() {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    data.hash(&mut h);
                    *v = json!({ "len": data.len(), "hash": h.finish(), "name": v["name"] });
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(1));
            r
        }
        // several service actions in one sitting, then what was kept is sent
        "apps" => {
            let mut out = Vec::new();
            for act in cmd["actions"].as_array().unwrap() {
                let r = match act[0].as_str().unwrap() {
                    "pages" => d.pages(&act[1]),
                    "photos" => d.photos(&act[1]),
                    "git" => d.git(commonty_app_git::git::action(act[1].clone())?),
                    s => Err(format!("no service {s}")),
                };
                out.push(match r { Ok(v) => json!({ "ok": v }), Err(e) => json!({ "err": e }) });
            }
            Ok(json!(out))
        }
        // a bucket made and used through the address on this computer, as an
        // S3 program would
        "bucket" => {
            #[derive(Clone)]
            struct Held(&'static Device);
            impl commonty_app_device::buckets::Holds for Held {
                fn device(&self) -> &Device { self.0 }
            }
            use commonty_app_device::buckets::{act, Action};
            let held = Held(d);
            let go = |v: Value| act(&held, commonty_app_device::buckets::PORT, serde_json::from_value::<Action>(v).map_err(|e| e.to_string())?);
            let name = cmd["name"].as_str().unwrap();
            if cmd["make"] == true { go(json!({ "do": "make", "name": name }))?; }
            let v = go(json!({ "do": "key", "bucket": name, "name": "k", "under": "", "may": "change" }))?;
            let (id, secret) = (v["made"]["id"].as_str().ok_or("no key")?.to_string(), v["made"]["secret"].as_str().unwrap().to_string());
            let url = format!("{}/{name}/{}", v["address"].as_str().unwrap(), cmd["object"].as_str().unwrap());
            let auth = format!("{id}:{secret}");
            let curl = |extra: &[&str]| {
                let o = std::process::Command::new("curl").args(["-sS", "--noproxy", "*", "--aws-sigv4", "aws:amz:us-east-1:s3", "-u", &auth, "-w", " %{http_code}", &url]).args(extra).output().unwrap();
                format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
            };
            let put = cmd["put"].as_str().map(|t| curl(&["-X", "PUT", "--data-binary", t, "-H", "x-amz-content-sha256: UNSIGNED-PAYLOAD"]));
            let get = curl(&["-H", "x-amz-content-sha256: UNSIGNED-PAYLOAD"]);
            Ok(json!({ "put": put, "get": get, "buckets": v["buckets"] }))
        }
        // a bucket made public at a site, as Files, Buckets does it
        "publish" => {
            #[derive(Clone)]
            struct Held(&'static Device);
            impl commonty_app_device::buckets::Holds for Held {
                fn device(&self) -> &Device { self.0 }
            }
            use commonty_app_device::buckets::{act, Action};
            let held = Held(d);
            let go = |v: Value| act(&held, commonty_app_device::buckets::PORT, serde_json::from_value::<Action>(v).map_err(|e| e.to_string())?);
            let v = go(json!({ "do": "publish", "name": cmd["name"], "host": cmd["host"], "listing": true }))?;
            Ok(json!({ "not_sent": v["not_sent"], "public": v["public"] }))
        }
        // the window's own round: every service's sync
        "syncnow" => {
            let r = d.sync_now().transpose()?;
            std::thread::sleep(std::time::Duration::from_secs(2));
            Ok(json!({ "ran": r.is_some() }))
        }
        _ => Err(format!("no op {op}")),
    }
}

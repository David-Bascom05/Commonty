//! One device of the two-devices test: the app's own crates and loops
//! (commonty_app_device::run), no window. It does what a person does at the
//! window, one JSON line in, one line out. It never syncs, never hands over a
//! key and never marks anything: whatever moves, the app's loops move.
#![cfg_attr(not(target_os = "linux"), allow(unused))]

#[cfg(not(target_os = "linux"))]
fn main() {}

#[cfg(target_os = "linux")]
fn main() {
    linux::main()
}

#[cfg(target_os = "linux")]
mod linux {
    use commonty_accounts::transport::Http;
    use commonty_app_core::commands::{Admin, Mail, MailFilter, Manage, SignIn, Step};
    use commonty_app_core::lock::Why;
    use commonty_app_device::device::Device;
    use commonty_app_device::run::{self, Shell};
    use commonty_app_device::signin::Config;
    use commonty_app_keystore::FileStore;
    use commonty_app_mail::prelude::*;
    use commonty_app_org::prelude::*;
    use commonty_app_photos::prelude::*;
    use serde_json::{json, Value};
    use std::io::{BufRead, Write};
    use std::path::PathBuf;
    use std::sync::Arc;
    use zeroize::Zeroizing;

    const PIN: &str = "654321";

    fn pin() -> Option<Zeroizing<String>> {
        Some(Zeroizing::new(PIN.into()))
    }

    struct Headless(Device);

    impl Shell for Headless {
        fn device(&self) -> &Device {
            &self.0
        }
    }

    // inside a box's own network: the users service on that box's loopback.
    // A box asks it over https, or plain http on itself only, and the one
    // here is on another machine of the bridge
    fn forward(port: u16, to: &str) -> ! {
        let door = std::net::TcpListener::bind(("127.0.0.1", port)).expect("the loopback port is free");
        for from in door.incoming().flatten() {
            let Ok(there) = std::net::TcpStream::connect(to) else { continue };
            for (mut a, mut b) in [(from.try_clone(), there.try_clone()), (Ok(there), Ok(from))].map(|(a, b)| (a.expect("a socket"), b.expect("a socket"))) {
                std::thread::spawn(move || {
                    let _ = std::io::copy(&mut a, &mut b);
                    let _ = b.shutdown(std::net::Shutdown::Write);
                });
            }
        }
        unreachable!("the door stays open")
    }

    pub fn main() {
        if std::env::args().nth(1).as_deref() == Some("forward") {
            let port = std::env::args().nth(2).and_then(|p| p.parse().ok()).expect("a port");
            forward(port, &std::env::args().nth(3).expect("an address"));
        }
        let config: Value = serde_json::from_str(&std::env::args().nth(1).expect("a config")).expect("the config reads");
        let text = |k: &str| config[k].as_str().unwrap_or_else(|| panic!("{k} in the config")).to_string();
        let key = |k: &str| commonty_accounts::users::hex32(&text(k)).expect("a key in hex");
        let dir = PathBuf::from(text("dir"));
        commonty_storage_net::relay_budget::init(commonty_storage_net::relay_budget::DEVICE);
        // as the app registers them (app/tauri/src/services.rs), the ones the stories use
        commonty_app_photos::register();
        commonty_app_mail::register();
        let device = Device::with_parts(
            &dir,
            Box::new(FileStore::new(dir.join("keys"))),
            Config {
                transport: Arc::new(Http::new(&text("users"))),
                owner: Some(key("owner")),
                admins: config["admins"].as_array().expect("admins").iter().map(|a| a.as_str().unwrap().to_string()).collect(),
                boxes: vec![],
                mail_url: Some(text("mail")),
                mail_keys: vec![key("mailKey")],
                names_key: Some(key("namesKey")),
                users_url: Some(text("users")),
                storage_url: Some(text("storage")),
                storage_key: Some(key("storageKey")),
                transport_relays: Vec::new(),
                domain: "commonty.org".into(),
            },
            None,
            None,
        );
        let shell: Arc<dyn Shell> = Arc::new(Headless(device));
        run::start(shell.clone());
        let stdout = std::io::stdout();
        for line in std::io::stdin().lock().lines() {
            let Ok(line) = line else { break };
            let asked: Value = serde_json::from_str(&line).expect("a request");
            if asked["do"] == "quit" {
                run::quit(shell.device());
                writeln!(stdout.lock(), "@{}", json!({ "ok": null })).unwrap();
                std::process::exit(0);
            }
            let answer = match act(&shell, &asked) {
                Ok(v) => json!({ "ok": v }),
                Err(e) => json!({ "err": e }),
            };
            writeln!(stdout.lock(), "@{answer}").unwrap();
        }
    }

    fn step(s: Step) -> Value {
        json!({ "done": s.done, "code": s.joining.map(|j| j.code), "recovery": s.recovery })
    }

    fn act(shell: &Arc<dyn Shell>, asked: &Value) -> Result<Value, String> {
        let device = shell.device();
        let field = |k: &str| asked[k].as_str().ok_or_else(|| format!("{k} in the request"));
        let what = field("do")?;
        if what != "status" {
            device.activity();
        }
        Ok(match what {
            "signUp" => {
                device.sign_in(&SignIn::Hold { invite: field("invite")?.into(), name: field("name")?.into() })?;
                let shown = device.sign_in(&SignIn::Prepare)?;
                let key = shown.recovery.clone().ok_or("no recovery key shown")?;
                // the person writes it down and types back the groups asked
                let groups: Vec<&str> = key.split('-').skip(1).collect();
                let typed: Vec<&str> = shown.check.clone().ok_or("no groups asked")?.iter().map(|g| groups[*g as usize - 1]).collect();
                step(device.sign_in(&SignIn::Create { pin: pin(), check: Zeroizing::new(typed.join(" ")) })?)
            }
            "join" => step(device.sign_in(&SignIn::Join { name: field("name")?.into(), pin: pin() })?),
            "poll" => step(device.sign_in(&SignIn::Poll { pin: pin() })?),
            "approve" => step(device.manage(&Manage::Approve { code: field("code")?.into() })?),
            "unlock" => json!(run::unlock(shell, Some(PIN))?),
            "lock" => json!(device.lock(Why::Asked)),
            "status" => {
                let s = device.status();
                json!({ "unlocked": s.unlocked, "setUp": s.set_up })
            }
            "save" => {
                // text as typed, or a file of `size` bytes no other has
                let bytes = match asked["size"].as_u64() {
                    Some(n) => filled(n, asked["seed"].as_u64().unwrap_or(1)),
                    None => field("text")?.as_bytes().to_vec(),
                };
                device.save_file(field("name")?, &bytes)?;
                json!({ "hash": blake3::hash(&bytes).to_hex().to_string() })
            }
            // the Files list
            "files" => json!(device.things()?.into_iter().map(|t| json!({ "name": t.name, "size": t.size })).collect::<Vec<_>>()),
            "open" => {
                let bytes = device.get_file(field("name")?)?;
                json!({ "hash": blake3::hash(&bytes).to_hex().to_string(), "size": bytes.len() })
            }
            "addPhoto" => {
                let shade = asked["shade"].as_u64().unwrap_or(60) as u8;
                device.photos_add(vec![("beach.jpg".into(), jpeg(shade), 1_700_000_000)])?
            }
            // the Photos grid: how many, and each one's picture
            "photos" => {
                let summary = device.photos(&json!({ "do": "summary" }))?;
                let count: u64 = summary.as_array().map(|a| a.iter().filter_map(|y| y["count"].as_u64()).sum()).unwrap_or(0);
                json!(count)
            }
            "mail" => {
                let list = device.mail(&Mail::List { filter: MailFilter::default() })?;
                json!(list["entries"].as_array().map(|a| a.iter().map(|e| e["subject"].clone()).collect::<Vec<_>>()).unwrap_or_default())
            }
            // whether the app holds these files safe against losing a home
            "homeSafe" => json!(device.with_client(|c| {
                let s = c.protection_status();
                Ok(s.current_protected && s.on_their_way == 0)
            })?),
            "invite" => device.admin(&Admin::Invite { email: field("email")?.into() })?,
            // Settings, the fleet's people
            "admin" => device.admin(&serde_json::from_value(asked["action"].clone()).map_err(|e| e.to_string())?)?,
            "org" => device.org(&serde_json::from_value(asked["action"].clone()).map_err(|e| e.to_string())?)?,
            "sharedSave" => json!(device.shared_save_file(field("record")?, field("name")?, field("text")?.as_bytes())?),
            "sharedFiles" => json!(device.shared_things(field("record")?)?.into_iter().map(|t| json!({ "name": t.name, "thing": t.namespace })).collect::<Vec<_>>()),
            // as at the window: a person is in the space they open a file of
            "sharedOpen" => {
                device.set_setting("space", &json!(field("record")?))?;
                json!(device.shared_view(field("name")?, asked["thing"].as_str())?.text)
            }
            other => return Err(format!("no such action: {other}")),
        })
    }

    // bytes that neither pad nor deduplicate away
    fn filled(n: u64, seed: u64) -> Vec<u8> {
        let mut out = vec![0; n as usize];
        let mut h = blake3::Hasher::new();
        h.update(&seed.to_le_bytes());
        h.finalize_xof().fill(&mut out);
        out
    }

    fn jpeg(shade: u8) -> Vec<u8> {
        let img = image::RgbImage::from_fn(320, 240, |x, y| image::Rgb([x as u8, y as u8, shade]));
        let mut out = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut out).encode_image(&img).expect("a jpeg");
        out
    }
}

//! `--walk`: the page in the real window engine, walked through its main
//! screens by clicking what a person clicks, at desktop size and at phone
//! width. The window's commands answer from a made-up account kept here (no
//! device, box or service is touched). Passes (exit 0) only when every step
//! showed what it should and nothing went wrong in the page: no uncaught
//! error or rejected promise, nothing written to its console as an error or
//! warning, no content policy refusal, and the fonts loaded. With
//! `WALK_SHOT` set, it runs `sh -c "$WALK_SHOT <step>"` after each step (a
//! screenshot); with `WALK_UNTIL=<step>`, it stops there without a verdict.
//! Run under Xvfb (app/package.nix, the app check).
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_core::message;
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

pub fn start() {
    if !std::env::args().any(|a| a == "--walk") {
        return;
    }
    begin();
}

// The walk reaches nothing but this machine: the window's commands are the
// walk's own (handle), the updater does not start (lib.rs), and Git
// refuses any other host (commonty_git::local_only). Not by a proxy in the
// environment: WebKit's processes take it too, and Photos' first paint
// went from 60-90 ms to 107-223 ms on CI with one
fn local_only() {
    commonty_git::local_only();
}

/// Android: asked for by a file named `walk` in the app's own folder, which
/// only `adb shell run-as` can put there, and only in a debuggable build (the
/// emulator test's, tests/android); taken away as it is seen. Called once the
/// app's context is there, from setup
#[cfg(target_os = "android")]
pub fn start_android() {
    let Some(flag) = commonty_app_device::android::files_dir().map(|d| d.join("walk")) else {
        return;
    };
    if !flag.exists() {
        return;
    }
    let _ = std::fs::remove_file(&flag);
    if !commonty_app_device::android::debuggable() {
        eprintln!("walk: not in a release build");
        return;
    }
    eprintln!("walk: on the phone");
    begin();
}

fn begin() {
    ON.store(true, Ordering::SeqCst);
    local_only();
    std::thread::spawn(|| {
        // each step waits for what it should show, so a slow machine is slow,
        // never wrong; only a walk that stopped altogether ends here
        std::thread::sleep(Duration::from_secs(2400));
        eprintln!("walk: no verdict within forty minutes");
        crate::testexit::end(1);
    });
}

/// Where the made-up device is
struct World {
    /// Files' switch, the apps' folders shown; and a sync that has the
    /// storage and does not let go
    files_apps: bool,
    sync_holds: bool,
    set_up: bool,
    unlocked: bool,
    needs_pin: bool,
    /// a phone without a screen lock
    needs_lock: bool,
    joining: bool,
    /// this device's camera reads codes (a phone)
    camera: bool,
    /// a new device took the other's code rather than showing its own
    took: bool,
    /// the digits are there to compare, on both sides
    compared: bool,
    /// it is a TV that asks, and the TVs let in
    tv: bool,
    tvs: Vec<&'static str>,
    tv_pin: bool,
    tv_albums: Vec<String>,
    /// "Test my recovery", as the status shows it
    recovery_test: Value,
    holding: Option<String>,
    update_ready: bool,
    empty: bool,
    // no account known (the users service never heard from)
    no_account: bool,
    // a guest is signed in here, not a member
    guest: bool,
    password: bool,
    offline: bool,
    clock_wrong: bool,
    // files saved here and not in storage yet, as the locked device says
    files_alone: usize,
    apps_alone: usize,
    space: Option<String>,
    // a slow network: each of the window's git calls waits this long first,
    // as a far box would make it
    git_slow_ms: u64,
    // the same for every call that would reach a service (all but the
    // device's own: status, unlock, lock, activity, settings)
    net_slow_ms: u64,
    // bundles waiting to go up to the boxes, and the last upload's error
    uploads: (u64, Option<String>),
    // a status read whose answer comes this much later, read as the call
    // began: a settings write can land between the two
    status_slow_ms: u64,
}

static WORLD: Mutex<World> = Mutex::new(World {
    set_up: false,
    unlocked: false,
    needs_pin: true,
    needs_lock: false,
    joining: false,
    camera: cfg!(target_os = "android"),
    took: false,
    compared: false,
    tv: false,
    tvs: Vec::new(),
    tv_pin: false,
    tv_albums: Vec::new(),
    recovery_test: Value::Null,
    holding: None,
    update_ready: false,
    empty: false,
    files_apps: false,
    sync_holds: false,
    no_account: false,
    guest: false,
    password: true,
    offline: false,
    clock_wrong: false,
    files_alone: 0,
    apps_alone: 0,
    git_slow_ms: 0,
    net_slow_ms: 0,
    status_slow_ms: 0,
    space: None,
    uploads: (0, None),
});

// the window, for what the app tells the page on its own (online.rs)
pub(crate) static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

fn world() -> std::sync::MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

const CODE: &str = "K7D2P-4X9M2-C8QRT-VW3YZ-A6BNF-H";
/// a signed-in device's short code, and the digits both screens show
const SHORT: &str = "K7D2-P4X9-M2C8-QRTV";
const CHECK: &str = "482 913";

// a new device's wait, as the app tells it
fn joining(w: &World) -> Value {
    let code = if w.took { "" } else { CODE };
    let name = if w.took || w.compared { "david" } else { "" };
    json!({ "name": name, "code": code, "qr": if code.is_empty() { Vec::new() } else { commonty_app_device::signin::qr(code) }, "check": w.compared.then_some(CHECK) })
}

// the approving side, as the app tells it
fn adding(state: &str, tv: bool) -> Value {
    let shows = state == "waiting";
    let asks = !shows && state != "expired";
    json!({ "adding": {
        "state": state,
        "code": if shows { SHORT } else { "" },
        "qr": if shows { commonty_app_device::signin::qr(&format!("{}{SHORT}", commonty_app_core::commands::ADD_LINK)) } else { Vec::new() },
        "name": match (asks, tv) { (false, _) => "", (_, false) => "Pixel 9", _ => "Living room" },
        "kind": match (asks, tv) { (false, _) => "", (_, false) => "phone", _ => "TV" },
        "tv": tv,
        "check": (state == "ready" || state == "added").then_some(CHECK),
        "older": false,
    }, "done": state == "added" })
}

fn status_now() -> Value {
    let w = world();
    let ways = |w: &World| {
        let mut v = vec![
            json!({ "key": "aa01", "kind": "device", "name": "Legion laptop", "thisDevice": true }),
            json!({ "key": "aa02", "kind": "passkey", "name": "Pixel", "thisDevice": false }),
            json!({ "key": "aa03", "kind": "security key", "name": "YubiKey", "thisDevice": false }),
        ];
        if w.password {
            v.push(json!({ "key": "aa04", "kind": "password", "name": "password", "thisDevice": false }));
        }
        v
    };
    json!({
        "setUp": w.set_up,
        "unlocked": w.unlocked,
        "needsPin": w.needs_pin,
        "needsLock": w.needs_lock,
        "guest": w.guest,
        "keyStore": "the TPM",
        "version": env!("CARGO_PKG_VERSION"),
        "signIn": ["recovery", "password", "securityKey", "nativePasskey"],
        "settings": { "background": true, "autostart": true, "idleMinutes": 15, "cacheMb": 200, "space": w.space, "filesApps": w.files_apps, "apps": with_apps(|a| a.0.clone()), "homeOrder": home_order(),
            "crashReports": crate::walk_crash::settings().0, "crashAlways": crate::walk_crash::settings().1, "terminalHere": crate::walk_computers::TERMINAL_HERE.load(Ordering::SeqCst), "newComputer": *crate::walk_computers::NEW.lock().unwrap_or_else(|e| e.into_inner()), "passwords": crate::walk_passwords::on() },
        "crashWaiting": crate::walk_crash::waiting(),
        "account": (w.set_up && w.unlocked && !w.no_account).then(|| json!({ "username": "david", "ways": ways(&w), "reminder": false, "admin": true, "removals": [], "vouched": true, "deviceChangesLeft": 10, "recoveryTest": w.recovery_test.clone() })),
        "holding": w.holding.as_ref().map(|n| json!({ "name": n, "until": now() + 1800 })),
        "joining": w.joining.then(|| joining(&w)),
        "username": w.set_up.then_some("david"),
        "mailDomain": "commonty.org",
        "updateReady": w.update_ready.then_some("0.2"),
        "offline": w.offline && w.unlocked,
        "clockWrong": w.clock_wrong && w.unlocked,
        "filesAlone": if w.unlocked { 0 } else { w.files_alone },
        "appsAlone": if w.unlocked { 0 } else { w.apps_alone },
        "canScan": w.camera,
        "gitReadOnly": cfg!(target_os = "android"),
        "filesFolder": { "path": "/home/you/Commonty", "mounted": false, "problem": "no-fuse" },
        // the walk shows organisations, which the app keeps hidden for now
        "organisations": true,
        "developer": cfg!(desktop),
        // the walk's account has Games too, with a server running
        "apps": walk_apps(),
        "uploads": { "waiting": w.uploads.0, "error": w.uploads.1 },
    })
}

// the apps the walk's account has: the build's own list, whole
fn walk_apps() -> Vec<&'static str> {
    let mut apps = commonty_app_core::apps::BUILT.to_vec();
    // the walk's scripted translator, on a computer too
    if !apps.contains(&"translate") {
        apps.push("translate");
    }
    apps
}

/// Home's apps by name, in the catalog's order (apps.js): every one, always,
/// but those the person turned off in Settings, Apps; and Friends. The steps that look at
/// Home hold to these names (window.__home), so an app the build or Home
/// leaves out is a walk that fails
pub(crate) const HOME: [&str; 15] = ["Mail", "Files", "Photos", "Movies", "Music", "Pages", "Git", "Projects", "Dictation", "AI", "Games", "Friends", "Computers", "Passwords", "Translate"];

// Settings, Apps, made up: the account's choices and what still runs (a
// game server)
type WalkApps = (Value, Vec<Value>);
static APPS: Mutex<Option<WalkApps>> = Mutex::new(None);

fn with_apps<T>(f: impl FnOnce(&mut WalkApps) -> T) -> T {
    let mut a = APPS.lock().unwrap_or_else(|e| e.into_inner());
    f(a.get_or_insert_with(|| (json!({}), vec![json!({ "id": "g1", "name": "Valheim server" })])))
}

// Home's order, made up: as the window last arranged it
static ORDER: Mutex<Option<Value>> = Mutex::new(None);

fn home_order() -> Value {
    ORDER.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or_else(|| json!({ "keys": [], "at": 0 }))
}

fn apps(action: &Value) -> Result<Value, String> {
    if action["do"] == "order" {
        let keys: Vec<String> = serde_json::from_value(action["keys"].clone()).map_err(|_| "keys are the apps in order")?;
        let o = serde_json::to_value(commonty_app_core::apps::order_of(&keys, now())).map_err(|e| e.to_string())?;
        *ORDER.lock().unwrap_or_else(|e| e.into_inner()) = Some(o.clone());
        return Ok(json!({ "homeOrder": o }));
    }
    let app = action["app"].as_str().unwrap_or_default().to_string();
    if action["do"] != "read" && !commonty_app_core::apps::known(&app) {
        return Err(format!("no app {app:?}"));
    }
    let choice = || json!({ "on": action["on"].as_bool() == Some(true), "at": now() });
    with_apps(|a| match action["do"].as_str() {
        Some("read") => Ok(json!({ "apps": a.0, "running": { "games": a.1 } })),
        Some("set") => {
            a.0[app.as_str()] = choice();
            Ok(json!({ "apps": a.0 }))
        }
        Some("stop") if app == "games" => {
            a.1.clear();
            Ok(json!({}))
        }
        _ => Err("not an apps action".into()),
    })
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn entry(id: &str, from: &str, address: &str, to: &str, subject: &str, ago: u64, member: bool, read: bool, files: u32) -> Value {
    json!({
        "id": id, "from": from, "fromAddress": address, "to": to, "subject": subject, "date": "",
        "received": now() - ago, "size": 2048, "member": member,
        "label": if member { "" } else if id == "m4" { "unverified" } else { "verified" },
        "read": read, "spam": false, "labels": if id == "m3" { json!(["boxes"]) } else { json!([]) },
        "canReply": member, "sent": false, "spoofed": false, "attachments": files,
    })
}

fn entries() -> Vec<Value> {
    if world().empty {
        return vec![];
    }
    // (the last one's words are not known on this device)
    let words = ["Here are the ones from the lake, and two of the dog", "Your order is on its way and should arrive Thursday.", "The box is plugged in and the light is green"];
    let hour = 3600;
    vec![
        entry("m1", "lingyun", "lingyun@commonty.org", "david@commonty.org", "Photos from the weekend", hour / 2, true, false, 2),
        entry("m2", "Hardware Store", "orders@store.example", "shopping.k7d2@commonty.org", "Your order has shipped", hour, false, false, 0),
        entry("m3", "sam", "sam@commonty.org", "david@commonty.org", "Box is plugged in", 26 * hour, true, true, 0),
        entry("m4", "Bank", "notices@bank.example", "bank.p4x9@commonty.org", "Your statement is ready", 4 * 24 * hour, false, true, 0),
    ]
    .into_iter()
    .enumerate()
    .map(|(i, mut e)| {
        e["start"] = json!(words.get(i).unwrap_or(&""));
        // the third is the answer in a conversation
        if i == 2 {
            e["conversation"] = json!(["t1", "m3"]);
        }
        if labelled().iter().any(|id| e["id"] == id.as_str()) {
            e["labels"] = json!(["boxes"]);
        }
        e
    })
    .collect()
}

// the shop's mail as it arrives, shown the way the inbox shows any HTML mail
fn shop_mail() -> String {
    "From: Hardware Store <orders@store.example>\r\nTo: shopping.k7d2@commonty.org\r\nSubject: Your order has shipped\r\n\
     MIME-Version: 1.0\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
     <div style=\"font-family:sans-serif\"><a href=\"https://store.example/track/8812\">Track your package</a>\
     <h2>STORE</h2><img src=\"https://track.store.example/open.gif\">\
     <p>Your order is on its way and should arrive Thursday.</p>\
     <img src=\"https://cdn.store.example/banner.png\"></div>\r\n"
        .into()
}

fn opened(id: &str) -> Result<Value, String> {
    let e = entries().into_iter().find(|e| e["id"] == id).ok_or("no such message")?;
    let (text, html, mut links, blocked, files) = match id {
        "m1" => (
            "Hi!\n\nI put the whole album in Files, the lake ones came out really well.\n\nWant to pick the best few for the frame?".to_string(),
            None,
            vec![],
            0,
            json!([{ "index": 0, "name": "lake-sunset.jpg", "mime": "image/jpeg", "size": 4_200_000, "ext": "jpg" },
                { "index": 1, "name": "lease.pdf", "mime": "application/pdf", "size": 2_100, "ext": "pdf" },
                { "index": 2, "name": "Budget.xlsx", "mime": "application/octet-stream", "size": 7_400, "ext": "xlsx" },
                { "index": 3, "name": "Report.docx", "mime": "application/octet-stream", "size": 6_900, "ext": "docx" },
                { "index": 4, "name": "backup.py", "mime": "text/x-python", "size": 700, "ext": "py" }]),
        ),
        "m2" => {
            let shown = message::show(shop_mail().as_bytes());
            (shown.text, shown.html, shown.links, shown.blocked, json!([]))
        }
        "m3" => {
            let text = "It's in the closet now, lights are green. The guide I followed: https://commonty.org/docs/boxes.".to_string();
            (text, None, vec![], 0, json!([]))
        }
        _ => ("Your November statement is ready.".to_string(), None, vec![], 0, json!([])),
    };
    let member = e["member"] == true;
    let mut earlier = vec![];
    if id == "m3" {
        let mut first = entry("t1", "david", "david@commonty.org", "sam", "Box is plugged in", 27 * 3600, true, true, 0);
        first["sent"] = json!(true);
        earlier.push(json!({ "entry": first, "start": "Did the box arrive?" }));
    }
    // text mail as the inbox splits it: the page draws only these
    let mut parts = vec![];
    if html.is_none() {
        (parts, links) = message::text_parts(&text);
    }
    Ok(json!({
        "entry": e, "text": text, "html": html, "links": links, "parts": parts, "attachments": files, "token": "walk", "blocked": blocked, "conversation": earlier,
        "note": null, "noReply": (!member).then_some(commonty_mail::summary::NO_REPLY),
    }))
}

pub(crate) fn files_apps() -> bool { world().files_apps }
pub(crate) fn held_by_a_sync() {
    while world().sync_holds { std::thread::sleep(std::time::Duration::from_millis(20)); }
}
pub(crate) fn empty() -> bool { world().empty }

fn things() -> Value {
    if world().empty {
        return json!([]);
    }
    let day = 86400;
    let t = now();
    json!([
        { "name": "Photos/lake-sunset.jpg", "size": 4_200_000, "time": t - 600 },
        { "name": "Photos/dock.jpg", "size": 3_800_000, "time": t - 900 },
        { "name": "Taxes 2026/lease.pdf", "size": 880_000, "time": t - 22 * day },
        { "name": "notes.txt", "size": 1_200, "time": t - 2 * day },
        { "name": "budget.xlsx", "size": 64_000, "time": t - 31 * day },
    ])
}

// The window's commands, answered from the made-up account: the same names
// and arguments as commands.rs, past the same capability check
pub fn handle(invoke: tauri::ipc::Invoke) -> bool {
    let args = match invoke.message.payload() {
        tauri::ipc::InvokeBody::Json(v) => v.clone(),
        _ => Value::Null,
    };
    let command = invoke.message.command().to_string();
    let resolver = invoke.resolver;
    let status_slow = world().status_slow_ms;
    if command == "status" && status_slow > 0 {
        let read = answer(&command, &args);
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(status_slow));
            match read {
                Ok(v) => resolver.resolve(v),
                Err(e) => resolver.reject(e),
            }
        });
        return true;
    }
    // every command answers off the window's thread, as the app's do: one
    // long call holds up no other, nor the page's drawing, and answers may
    // come in another order than asked. On the window's thread, Git's fresh
    // look mirroring a repository held every read of a cold one behind it
    // (GitRepoColdNew, 163 ms), and a status read could never be overtaken
    std::thread::spawn(move || match answer(&command, &args) {
        Ok(v) => resolver.resolve(v),
        Err(e) => resolver.reject(e),
    });
    true
}

/// The made-up account set up and open, as the frame test starts it
pub(crate) fn signed_in() {
    let mut w = world();
    (w.set_up, w.unlocked, w.needs_pin) = (true, true, false);
}

/// A command answered from the made-up account
/// The commands the real app answers from the device alone, never waiting
/// on a box, a service or a sync (docs/design/storage.md, Reading on the
/// device): its own state, and storage read from the read copy and the
/// kept small files (device.rs `with_client`, `get_file`). The walk slows
/// every other command with `netSlow`, so a screen that waits on the
/// network before drawing is caught (DrawsFrom* steps)
fn from_device(command: &str, args: &Value) -> bool {
    let what = args["action"]["do"].as_str().unwrap_or_default();
    match command {
        "status" | "unlock" | "lock" | "leave" | "activity" | "notices" | "set_setting" => true,
        "translate" => true,
        "list_things" | "open_thing" | "files" | "here" | "open_pdf" | "open_mail_pdf" | "open_git_pdf" | "file_token" | "pdf" => true,
        "mail" => matches!(what, "list" | "read" | "drafts" | "draftLastOpen" | "draftKeepOpen" | "draftSave"),
        "photos" => matches!(what, "open" | "month"),
        "movies" => what == "open",
        "music" => what == "open",
        // what was said and written is in the device's own copy, the recorder in its memory
        "dictation" => true,
        // Pages is answered from the device's own documents
        "pages" => true,
        "git" => what == "repos",
        "agent" => what == "state",
        "apps" => what == "read",
        "emoji" => true,
        "control" => what == "adminBoxesKept",
        "computers" => what == "known",
        // its chats and settings are records on the device; an answer is not
        "ai" => matches!(what, "state" | "chats" | "open" | "draft" | "rename" | "pin" | "delete" | "set"),
        _ => false,
    }
}

pub(crate) fn answer(command: &str, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    let slow = world().net_slow_ms;
    // what the app answers from the device alone is not slowed
    if slow > 0 && !from_device(command, args) {
        std::thread::sleep(Duration::from_millis(slow));
    }
    // no box and no service answers: only what the device has. Projects' records
    // and Passwords' vault are on it (projects.md, passwords.md)
    if world().offline && !from_device(command, args) && !matches!(command, "try_now" | "projects" | "passwords") {
        return Err("the boxes did not answer".into());
    }
    match command {
        "status" => Ok(status()),
        "list_things" => Ok(list_things(args["space"].as_str())),
        "open_thing" => open_thing(text("name")),
        "files" => crate::walk_files::files(&args["action"]),
        "here" => crate::walk_here::here(&args["action"]),
        "file_token" => Ok(json!("walk")),
        "open_git_pdf" => crate::walk_pdf::open(args["path"].as_str().unwrap_or_default(), serde_json::from_value(args["room"].clone()).ok()),
        "open_pdf" | "open_mail_pdf" => crate::walk_pdf::open(args["name"].as_str().unwrap_or_default(), serde_json::from_value(args["room"].clone()).ok()),
        "pdf" => crate::walk_pdf::handle(&args["action"]),
        "unlock" => unlock(args["pin"].as_str().map(String::from)).map(|_| Value::Null),
        "lock" => {
            lock();
            Ok(Value::Null)
        }
        "activity" | "leave" | "notices" => Ok(Value::Null),
        "sign_in" => sign_in(args["way"].clone()),
        "manage" => manage(args["action"].clone()),
        "mail" => mail(args["action"].clone()),
        "admin" => admin(args["action"].clone()),
        "my_boxes" => Ok(boxes().clone().into()),
        "control" => control(&args["action"]),
        "rename_box" => rename_box(&text("id"), &text("name")),
        "add_box" => {
            let id = text("id").trim().to_ascii_lowercase();
            commonty_storage::mine::check_box(&id).map_err(|e| e.to_string()).map(|_| {
                let b = json!({ "id": id, "name": id, "added": now(), "up": true });
                boxes().push(b.clone());
                b
            })
        }
        "remove_box" => {
            boxes().retain(|b| b["id"] != text("id"));
            Ok(Value::Null)
        }
        "storage_usage" => Ok(json!({ "used": 4_120_000_000_u64, "limit": 189_000_000_000_u64 })),
        "set_setting" => set_setting(text("name"), args["value"].clone()),
        "change_pin" => {
            let (now, new) = (text("pin"), text("newPin"));
            if now.is_empty() {
                Err("wrong PIN".into())
            } else {
                commonty_app_device::devkey::check_new_pin(&new).map(|_| Value::Null)
            }
        }
        // files saved, in the system's own dialog (walk_save.rs)
        "passwords" if args["action"]["do"] == "walk_save" => crate::walk_save::next(&args["action"]),
        "passwords" if args["action"]["do"] == "walk_saved" => crate::walk_save::saved(),
        "passwords" if crate::save::of_passwords(&args["action"]).is_some() => {
            let made = crate::walk_passwords::passwords(&args["action"])?;
            crate::walk_save::save(crate::save::of_passwords(&args["action"]).unwrap_or_default(), &crate::save::bytes_of(&made)?, "PasswordsSaveDialog")
        }
        "git" | "git_save" => git(args["action"].clone(), args["space"].as_str()).inspect_err(|e| {
            *GIT_ERROR.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
        }),
        // Hidden asks for the device's PIN when the walk's world needs one
        "photos" if args["action"]["do"] == "openHidden" && world().needs_pin && args["pin"].as_str().unwrap_or("").is_empty() =>
            Err("type the device PIN".into()),
        "photos" => photos(&args["action"]),
        "movies" => crate::walk_movies::movies(&args["action"]),
        "music" => crate::walk_music::music(&args["action"]),
        "dictation" => crate::walk_dictation::dictation(&args["action"]),
        "org" => {
            let pin = world().needs_pin;
            crate::walk_org::org(args["action"].clone(), pin)
        }
        "games" => crate::walk_games::games(&args["action"]),
        "guests" => crate::walk_games::guests(&args["action"]),
        "network" => crate::walk_games::network(&args["action"]),
        "projects" => crate::walk_projects::projects(&args["action"]),
        "computers" => crate::walk_computers::computers(&args["action"]),
        "people" => crate::walk_people::people(&args["action"]),
        "ai" => crate::walk_ai::ai(&args["action"]),
        // the clipboard is the real one, Xvfb's; two seconds stand for the ninety
        #[cfg(desktop)]
        "passwords" if args["action"]["do"] == "copy" => match (APP.get(), args["action"]["text"].as_str()) {
            (Some(app), Some(t)) => crate::copying::copy(app, zeroize::Zeroizing::new(t.to_string()), std::time::Duration::from_secs(2)).map(|()| json!({ "copied": true })),
            _ => Err("copy what".into()),
        },
        #[cfg(desktop)]
        "passwords" if args["action"]["do"] == "walk_clipboard" => APP.get().ok_or("no window".to_string()).and_then(|a| crate::copying::walk_clipboard(a, args["action"]["put"].as_str())),
        "monty" if args["action"]["do"].as_str().is_some_and(|d| d.starts_with("memory_")) => Ok(memory(&args["action"])),
        "monty" => crate::walk_monty::monty(&args["action"]),
        "passwords" => crate::walk_passwords::passwords(&args["action"]),
        "translate" => crate::walk_translate::translate(&args["action"]),
        "pages" => {
            let spaces = || crate::walk_org::org(json!({ "do": "spaces" }), world().needs_pin).unwrap_or(Value::Null);
            match (args["action"]["do"].as_str(), APP.get()) {
                (Some("export_place" | "export"), Some(app)) => crate::walk_pages::export(app, &args["action"], spaces),
                _ => crate::walk_pages::pages(&args["action"], spaces),
            }
        }
        "emoji" => crate::walk_emoji::emoji(&args["action"]),
        "crash" => crate::walk_crash::crash(&args["action"]),
        "explain" => Ok(crate::explain::answer(args["text"].as_str().unwrap_or_default())),
        "buckets" => Ok(json!({ "address": "http://127.0.0.1:41731", "buckets": ["my-backups"], "made": null, "public": {}, "not_sent": null,
            "waiting": [{ "id": 1, "key": "Backups", "what": "Delete files in my-backups, starting with old/2025.tar" }], "keys": [{
            "id": "CMNTYEXAMPLE", "name": "Backups", "bucket": "my-backups", "ends": 1_800_000_000u64, "last_used": null,
            "actions": ["get", "head", "list", "put"] }] })),
        "git_keys" => {
            let key = |id: &str, name: &Value, repos: &Value| json!({ "id": id, "name": name, "repos": repos, "ends": 1_800_000_000u64, "lastUsed": null,
                "actions": ["create-branch", "fetch", "push"] });
            let mut keys = vec![key("CMNTYEXAMPLE", &json!("Build server"), &json!(["garden"]))];
            let asked = &args["action"];
            // one made here is a key of the repositories chosen, its secret shown the once
            let made = (asked["do"] == "key").then(|| {
                keys.push(key("CMNTYLAPTOP", &asked["name"], &asked["repos"]));
                json!({ "id": "CMNTYLAPTOP", "secret": "made-up-secret" })
            });
            Ok(json!({ "address": "http://127.0.0.1:41732/ann/", "repos": ["garden"], "made": made, "keys": keys }))
        }
        // a new phone reads a computer's code; a signed-in one, a new device's
        "scan_code" => Ok(json!(if world().set_up { CODE } else { SHORT })),
        "opened_code" => Ok(Value::Null),
        "agent" => {
            let began = std::time::Instant::now();
            while AGENT_HANGS.load(Ordering::SeqCst) && began.elapsed().as_secs() < 60 {
                std::thread::sleep(Duration::from_millis(50));
            }
            // the question with a PIN goes on waiting until it is right
            let proof = AGENT_PIN.load(Ordering::SeqCst) || AGENT_CARD.lock().is_ok_and(|c| c.as_ref().is_some_and(|r| r.proof()));
            if proof && args["action"]["do"] == "answer" {
                if args["action"]["allow"] == true && args["pin"] != "123456" {
                    return Err("wrong PIN".into());
                }
                AGENT_PIN.store(false, Ordering::SeqCst);
            }
            Ok(agent(&args["action"]))
        }
        "apps" => apps(&args["action"]),
        "try_now" => {
            world().offline = false;
            if let Some(app) = APP.get() {
                crate::tell::online(app, false);
            }
            Ok(json!({ "offline": false }))
        }
        other => Err(format!("no command {other}")),
    }
}

// Developer settings, made up: on, two programs, a question when asked for
static AGENT_HANGS: AtomicBool = AtomicBool::new(false);
static AGENT: Mutex<(bool, bool, bool)> = Mutex::new((true, false, true));
// darktable asking for Photos, and what the person allowed it there
static AGENT_PHOTOS: Mutex<(bool, Option<commonty_agent::proto::Grant>)> = Mutex::new((false, None));

// a browser fills a login that asks for the PIN (extension.md)
static AGENT_PIN: AtomicBool = AtomicBool::new(false);
// a browser fills a card on a shop's page: the question in the app's own
// words, for this site; or keeps a passkey it made for one, after the PIN
static AGENT_CARD: Mutex<Option<commonty_agent::proto::Risk>> = Mutex::new(None);

fn agent(action: &Value) -> Value {
    let mut a = AGENT.lock().unwrap_or_else(|e| e.into_inner());
    let mut ph = AGENT_PHOTOS.lock().unwrap_or_else(|e| e.into_inner());
    match action["do"].as_str() {
        Some("turnOn") => a.0 = true,
        Some("turnOff") => a.0 = false,
        Some("answer") if ph.0 => {
            ph.0 = false;
            if action["allow"] == true {
                ph.1 = Some(commonty_agent::proto::Grant { write: action["write"] == true,
                    albums: action["albums"].as_array().map(|x| x.iter().filter_map(|v| v.as_str().map(str::to_string)).collect()) });
            }
        }
        Some("answer") if AGENT_CARD.lock().is_ok_and(|mut c| c.take().is_some()) => {}
        Some("answer") => a.1 = false,
        Some("stop") => a.2 = false,
        _ => {}
    }
    let question = if ph.0 {
        Some(json!({ "id": 2, "words": "darktable wants to use Photos", "path": "/usr/bin/darktable", "risk": false, "photos": true,
            "albums": [{ "id": "a".repeat(32), "name": "Grandma 90", "count": 86 }, { "id": "b".repeat(32), "name": "Acadia 2025", "count": 212 }] }))
    } else if AGENT_PIN.load(Ordering::SeqCst) {
        Some(json!({ "id": 3, "words": "Chromium wants to fill \u{201c}Bank\u{201d} on bank.example", "path": "/usr/bin/chromium", "risk": true, "pin": true }))
    } else if let Some(risk) = AGENT_CARD.lock().ok().and_then(|c| c.clone()) {
        Some(json!({ "id": 4, "words": format!("Chromium wants to {}", risk.words()), "site": risk.site(), "path": "/usr/bin/chromium", "risk": true, "pin": risk.proof() }))
    } else {
        a.1.then(|| json!({ "id": 1, "words": "kitty wants to use Git", "path": "/usr/bin/kitty", "risk": false }))
    };
    let mut programs = vec![
        json!({ "key": "4242-1", "name": "kitty", "path": "/usr/bin/kitty", "services": ["Git", "Files"], "last": now() - 120, "allowed": a.2 }),
        json!({ "key": "77-9", "name": "code", "path": "/usr/share/code/code", "services": ["Git"], "last": now() - 86400, "allowed": false }),
    ];
    if let Some(g) = &ph.1 {
        programs.insert(0, json!({ "key": "5150-3", "name": "darktable", "path": "/usr/bin/darktable", "services": ["Photos"], "last": now(), "allowed": true, "photos": g.words() }));
    }
    json!({
        "on": a.0,
        "programs": programs,
        "question": question,
        "left": [],
    })
}

fn status() -> Value {
    LOADED.store(true, Ordering::SeqCst);
    status_now()
}

fn list_things(space: Option<&str>) -> Value {
    let picked = world().space.clone();
    match space.or(picked.as_deref()).filter(|s| !s.is_empty()) {
        None => {
            let mut all = things().as_array().cloned().unwrap_or_default();
            let more = crate::walk_files::things().into_iter().filter(|t| all.iter().all(|a| a["name"] != t["name"])).collect::<Vec<_>>();
            all.extend(more);
            json!(all)
        }
        Some(id) if id == "b1".repeat(32) => json!([{ "name": "Design/overview.txt", "namespace": "d1".repeat(32), "size": 24, "time": now() }]),
        Some(_) => json!([]),
    }
}

/// The files of the shared space that is picked; None in one's own
pub(crate) fn of_a_space() -> Option<Value> {
    let picked = world().space.is_some();
    picked.then(|| list_things(None))
}

fn open_thing(name: String) -> Result<Value, String> {
    if world().space.is_some() {
        return if name == "Design/overview.txt" { Ok(json!({ "name": name, "size": 24, "text": "Acme's private design" })) }
            else { Err("no such shared file".into()) };
    }
    match name.as_str() {
        n if crate::walk_files::text(n).is_some() => Ok(json!({ "name": name, "size": 900, "text": crate::walk_files::text(n) })),
        "notes.txt" => Ok(json!({ "name": name, "size": 1200, "text": "Box setup\n\n- plug in the stick\n- network cable\n- power\n" })),
        _ => Ok(json!({ "name": name, "size": 4_200_000, "text": null })),
    }
}

fn unlock(pin: Option<String>) -> Result<(), String> {
    let mut w = world();
    if w.needs_pin && pin.as_deref().unwrap_or("").is_empty() {
        return Err("type the device PIN".into());
    }
    w.unlocked = true;
    Ok(())
}

/// Whether the walk's app is unlocked
pub(crate) fn unlocked() -> bool {
    world().unlocked
}

fn lock() {
    let mut w = world();
    w.unlocked = false;
    // an update came while it was open
    w.update_ready = true;
    crate::walk_translate::locked();
}

fn sign_in(way: Value) -> Result<Value, String> {
    let mut w = world();
    match way["way"].as_str().unwrap_or_default() {
        "join" | "add" => {
            w.joining = true;
            w.took = way["code"].is_string();
            w.compared = false;
            Ok(json!({ "joining": joining(&w), "done": false }))
        }
        "poll" => Ok(json!({ "joining": w.joining.then(|| joining(&w)), "done": false })),
        "stop" => {
            (w.joining, w.compared) = (false, false);
            Ok(json!({ "done": false }))
        }
        "hold" => {
            w.holding = Some(way["name"].as_str().unwrap_or_default().to_string());
            Ok(json!({ "done": false }))
        }
        "prepare" => Ok(json!({ "recovery": "CRK1-ABCDE-FGHJK-MNPQR-STVWX-YZ012-34567-89ABC-DEFGH-JKMNP-QRSTV-W", "check": [2, 5], "done": false })),
        "create" => {
            if way["check"].as_str() != Some("FGHJK YZ012") {
                return Err("those groups are not the recovery key's: check the key you saved".into());
            }
            let pin = way["pin"].as_str().unwrap_or_default();
            if w.needs_pin {
                commonty_app_device::devkey::check_new_pin(pin)?;
            }
            w.set_up = true;
            w.unlocked = true;
            w.holding = None;
            Ok(json!({ "done": true }))
        }
        _ => {
            w.set_up = true;
            w.unlocked = true;
            Ok(json!({ "done": true }))
        }
    }
}

fn manage(action: Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        "approve" => Ok(json!({ "fingerprint": "maple river ninety", "done": true })),
        "offer" => {
            let mut w = world();
            (w.compared, w.took) = (false, false);
            Ok(adding("waiting", w.tv))
        }
        "watch" => {
            let w = world();
            Ok(adding(if w.compared { "ready" } else if w.took { "asking" } else { "waiting" }, w.tv))
        }
        "read" => {
            let mut w = world();
            w.took = true;
            Ok(adding("asking", w.tv))
        }
        "allow" => {
            let mut w = world();
            if w.tv { w.tvs.push("Living room"); }
            Ok(adding("added", w.tv))
        }
        "tvs" => {
            let w = world();
            Ok(json!({ "tvs": w.tvs.iter().map(|n| json!({ "key": "bb01", "name": n, "added": 1_790_000_000, "pin": w.tv_pin, "albums": w.tv_albums })).collect::<Vec<_>>() }))
        }
        "tvPin" => {
            if action["pin"].as_str().is_some_and(|p| p != "204816") {
                return Err("another PIN than was typed".into());
            }
            world().tv_pin = action["pin"].is_string();
            Ok(json!({ "done": true }))
        }
        "tvPhotos" => {
            world().tv_albums = action["albums"].as_array().into_iter().flatten().filter_map(|a| a.as_str().map(String::from)).collect();
            Ok(json!({ "done": true }))
        }
        "removeTv" => {
            world().tvs.clear();
            Ok(json!({ "done": true }))
        }
        "deny" => {
            world().compared = false;
            Ok(json!({ "done": false }))
        }
        // a made-up key in the shape sign-up shows
        "newRecovery" => Ok(json!({ "recovery": "CRK1-QW3RT-Y7UPA-SDF2G-HJK9L-ZXC4V-BNM8Q-W2E5R-T6YU7-IOP0A-SDF3G-HJ", "check": [1, 4], "done": false })),
        "replaceRecovery" if action["check"].as_str() != Some("QW3RT HJK9L") => Err("those groups are not the new recovery key's: check the key you saved".into()),
        "testRecovery" if action["key"].as_str() != Some("CRK1-AAAAA") => Err("that is not a recovery key: check it was typed as written".into()),
        "testRecovery" => {
            world().recovery_test = json!({ "running": true, "last": null });
            Ok(json!({ "done": true }))
        }
        _ => Ok(json!({ "done": true })),
    }
}

fn mail(action: Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        // slowed like anything from the network; dead when the walk says so
        "takeIn" => {
            if world().offline {
                return Err("the mail service did not answer".into());
            }
            Ok(json!({ "changed": false, "warning": null }))
        }
        "list" => {
            let f = &action["filter"];
            let text = f["text"].as_str().unwrap_or_default().to_lowercase();
            let list: Vec<Value> = entries()
                .into_iter()
                .filter(|_| f["sent"] != true && f["spam"] != true)
                .filter(|e| archived().iter().any(|id| e["id"] == id.as_str()) == (f["archived"] == true))
                .filter(|e| f["unread"] != true || e["read"] == false)
                .filter(|e| f["membersOnly"] != true || e["member"] == true)
                .filter(|e| text.is_empty() || e["subject"].as_str().unwrap_or_default().to_lowercase().contains(&text))
                .collect();
            let unread = entries().iter().filter(|e| e["read"] == false).count();
            // a search whose first page finds nothing: found further back
            let (list, next) = match text.as_str() {
                "older" if f["after"].is_null() => (Vec::new(), Some("1.a")),
                "older" => (entries().into_iter().take(1).collect(), None),
                _ => (list, None),
            };
            Ok(json!({ "next": next, "entries": list, "unread": unread, "labels": ["boxes"], "addresses": ["david", "shopping.k7d2", "bank.p4x9"] }))
        }
        "markAll" => {
            let ids: Vec<String> = action["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(String::from)).collect();
            if let Some(on) = action["archived"].as_bool() {
                let mut all = archived();
                all.retain(|id| !ids.contains(id));
                if on {
                    all.extend(ids);
                }
            }
            Ok(json!({ "ok": true }))
        }
        "open" => opened(action["id"].as_str().unwrap_or_default()),
        // m1's file with text
        "look" => Ok(json!({ "name": "backup.py", "size": 700, "text": crate::walk_files::text("backup.py") })),
        "aliases" => Ok(json!([{ "name": "shopping.k7d2", "on": true }, { "name": "bank.p4x9", "on": true }, { "name": "newsletter.m2c8", "on": false }])),
        "attach" | "attachDropped" => Ok(json!([])),
        "drafts" => Ok(json!(drafts().iter().map(|(id, text)| json!({ "id": id, "to": text["to"], "subject": text["subject"], "at": now(), "files": 0, "versions": 1 })).collect::<Vec<_>>())),
        "draftOpen" => Ok(drafts().iter().find(|(id, _)| action["id"] == id.as_str()).map_or(Value::Null, |(id, text)| {
            let mut v = text.clone();
            v["id"] = json!(id);
            v["stamp"] = json!("1");
            v["others"] = json!([]);
            v
        })),
        "draftSave" => {
            let id = action["id"].as_str().unwrap_or_default().to_string();
            let mut all = drafts();
            all.retain(|(i, _)| *i != id);
            all.push((id, action["text"].clone()));
            Ok(json!({ "stamp": "1" }))
        }
        "label" => {
            labelled().extend(action["ids"].as_array().into_iter().flatten().filter_map(|i| i.as_str().map(String::from)));
            Ok(json!({ "ok": true }))
        }
        "send" => {
            drafts().retain(|(id, _)| action["draft"]["id"] != id.as_str());
            Ok(json!({ "ok": true }))
        }
        "draftRemove" => {
            drafts().retain(|(id, _)| action["draft"]["id"] != id.as_str());
            Ok(json!({ "ok": true }))
        }
        "draftKeepOpen" => {
            *OPEN_DRAFT.lock().unwrap_or_else(|e| e.into_inner()) = action["open"].clone();
            Ok(json!({ "ok": true }))
        }
        "draftLastOpen" => Ok(OPEN_DRAFT.lock().unwrap_or_else(|e| e.into_inner()).clone()),
        _ => Ok(json!({ "ok": true })),
    }
}

// Mail's drafts, kept while the walk runs
static DRAFTS: Mutex<Vec<(String, Value)>> = Mutex::new(Vec::new());
static ARCHIVED: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn archived() -> std::sync::MutexGuard<'static, Vec<String>> {
    ARCHIVED.lock().unwrap_or_else(|e| e.into_inner())
}
static LABELLED: Mutex<Vec<String>> = Mutex::new(Vec::new());
fn labelled() -> std::sync::MutexGuard<'static, Vec<String>> {
    LABELLED.lock().unwrap_or_else(|e| e.into_inner())
}
static OPEN_DRAFT: Mutex<Value> = Mutex::new(Value::Null);
fn drafts() -> std::sync::MutexGuard<'static, Vec<(String, Value)>> {
    DRAFTS.lock().unwrap_or_else(|e| e.into_inner())
}

// the fleet as the made-up admin sees it: members, and invites still open
static MEMBERS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static INVITES: Mutex<Option<Vec<Value>>> = Mutex::new(None);

fn admin(action: Value) -> Result<Value, String> {
    let mut members = MEMBERS.lock().unwrap_or_else(|e| e.into_inner());
    if members.is_empty() {
        members.extend([
            json!({ "key": "b1", "name": "david", "admin": true, "owner": true, "proposed": false, "me": true }),
            json!({ "key": "b2", "name": "lingyun", "admin": true, "owner": false, "proposed": false, "me": false }),
            json!({ "key": "b3", "name": "sam", "admin": false, "owner": false, "proposed": false, "me": false }),
        ]);
    }
    let mut invites = INVITES.lock().unwrap_or_else(|e| e.into_inner());
    let invites = invites.get_or_insert_with(|| vec![json!({ "key": "c1", "email": "sam@example.com", "sent": now() - 86400 })]);
    let key = action["key"].clone();
    let owner = members.iter().any(|m| m["key"] == key && m["owner"] == true);
    match action["do"].as_str().unwrap_or_default() {
        "members" => Ok(json!(*members)),
        "invites" => Ok(json!(*invites)),
        "makeAdmin" => Ok(json!({ "admin": true })),
        "cancelInvite" => {
            invites.retain(|i| i["key"] != key);
            Ok(json!({ "ok": true }))
        }
        "makeMember" | "remove" if owner => Err("the owner is never made a member or removed".into()),
        "makeMember" => {
            members.iter_mut().filter(|m| m["key"] == key).for_each(|m| m["admin"] = json!(false));
            Ok(json!({ "ok": true }))
        }
        // a ban, as the users log takes it: still listed, downloads for 30 days
        "remove" => {
            members.iter_mut().filter(|m| m["key"] == key).for_each(|m| m["exportDeadline"] = json!(now() + 30 * 86400));
            Ok(json!({ "ok": true }))
        }
        _ => Ok(json!({ "ok": true })),
    }
}


// Git: the member's own repositories are real ones, made by the app in the
// walk's own folder and pushed to by stock git (a step asks); other
// members' public repositories are made up here, as the site would answer

// the walk's own git world, made at the first ask, in the walk's own HOME
fn walk_git() -> Result<&'static commonty_app_git::gitworld::World, String> {
    static WORLD_GIT: std::sync::OnceLock<commonty_app_git::gitworld::World> = std::sync::OnceLock::new();
    if let Some(w) = WORLD_GIT.get() {
        return Ok(w);
    }
    #[cfg(target_os = "android")]
    let home = commonty_app_device::android::files_dir().ok_or("no folder of the app's")?.join("walk-home");
    #[cfg(not(target_os = "android"))]
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let w = commonty_app_git::gitworld::World::at(&home.join("gitworld"), "david")?;
    Ok(WORLD_GIT.get_or_init(|| w))
}

pub fn git(action: Value, space: Option<&str>) -> Result<Value, String> {
    let a = commonty_app_git::git::action(action)?;
    let picked = world().space.clone();
    if space.or(picked.as_deref()).is_some_and(|s| !s.is_empty()) && !matches!(&a, commonty_git::app::Action::Public { .. }) {
        return match a {
            commonty_git::app::Action::Repos | commonty_git::app::Action::Refresh { repo: None } => Ok(json!([])),
            commonty_git::app::Action::Search { .. } | commonty_git::app::Action::SearchCode { .. } => Ok(json!({"total":0,"page":1,"hits":[],"facets":{}})),
            _ => Err("no such repository in this walk space".into()),
        };
    }
    // as in the app: the home list and a repository's pages answer from
    // what the device kept, before the client is asked for
    if !matches!(a, commonty_git::app::Action::Public { .. }) {
        let w = walk_git()?;
        // counted behind the page in the app, and here before it is asked again
        if let commonty_git::app::Action::About { repo, reference } = &a {
            let _ = w.local().count_about(repo, reference.as_deref());
        }
        if let Some(answer) = commonty_app_git::git::before_client(&w.local(), &a) {
            return answer;
        }
    }
    // reads answer from the device's copies; a fresh look, the site and
    // every change wait on the network, and fail without one
    let network = matches!(a, commonty_git::app::Action::Refresh { .. } | commonty_git::app::Action::Public { .. }) || commonty_app_git::git::changes(&a);
    let (slow, offline) = { let w = world(); (w.git_slow_ms, w.offline) };
    if network && slow > 0 {
        std::thread::sleep(Duration::from_millis(slow));
    }
    if network && offline {
        return Err("the boxes did not answer".into());
    }
    match a {
        commonty_git::app::Action::Public { path, query } => site(&path, &query),
        commonty_git::app::Action::PublicSave { name, .. } => crate::walk_save::save(&name, b"%PDF- soups", "GitSaveDialog"),
        // counted behind the answer, as the app does (git.rs, count_behind)
        commonty_git::app::Action::Activity => {
            let w = walk_git()?;
            let said = w.run(commonty_git::app::Action::Activity)?;
            let left: Vec<String> = said["repos"].as_array().into_iter().flatten().filter(|r| r["counting"] == true).filter_map(|r| r["name"].as_str().map(String::from)).collect();
            std::thread::spawn(move || {
                for repo in left {
                    if let Err(e) = w.local().count_about(&repo, None) {
                        eprintln!("walk: git: {repo} not counted: {e}");
                    }
                }
            });
            Ok(said)
        }
        a => {
            let w = walk_git()?;
            let listed = matches!(a, commonty_git::app::Action::Refresh { repo: None });
            let said = w.first(&a, |copy| { std::thread::spawn(copy); }).unwrap_or_else(|| w.run(a));
            // the first copies behind the list, as the app makes them (git.rs, copies_behind)
            if listed {
                std::thread::spawn(move || w.copies());
            }
            said
        }
    }
}

fn member_repo(owner: &str, name: &str, about: &str, lang: &str, ago: u64) -> Value {
    json!({ "owner": owner, "name": name, "description": about, "topics": [], "defaultBranch": "main", "public": true,
        "updated": now() - ago, "branches": 1, "tags": 0, "cloneUrl": format!("https://git.commonty.org/{owner}/{name}.git"),
        "conflicts": [], "language": lang, "commits": 3 })
}

fn members() -> Vec<Value> {
    vec![
        member_repo("ann", "recipes", "Family recipes, one Markdown file each.", "Markdown", 86400),
        member_repo("sam", "home-assistant", "Automations for the house.", "YAML", 3 * 86400),
        member_repo("ann", "garden-planner", "Where and when to plant.", "Rust", 7 * 86400),
    ]
}

fn person(name: &str, ago: u64) -> Value {
    json!({ "name": name, "email": format!("{name}@commonty.org"), "time": now() - ago })
}

// other members' public repositories, as the site answers for them
fn site(path: &str, q: &std::collections::BTreeMap<String, String>) -> Result<Value, String> {
    let parts: Vec<&str> = path.split('/').collect();
    let hits = |list: Vec<Value>| {
        let mut owners = serde_json::Map::new();
        let mut langs = serde_json::Map::new();
        for r in &list {
            let o = r["owner"].as_str().unwrap_or_default().to_string();
            owners.insert(o.clone(), json!(owners.get(&o).and_then(Value::as_u64).unwrap_or(0) + 1));
            let l = r["language"].as_str().unwrap_or_default().to_string();
            langs.insert(l.clone(), json!(langs.get(&l).and_then(Value::as_u64).unwrap_or(0) + 1));
        }
        json!({ "total": list.len(), "page": 1, "hits": list, "facets": { "owners": owners, "languages": langs } })
    };
    let commit = json!({ "id": "a1b2c3d4".repeat(5), "summary": "Pea soup, the winter one", "author": person("ann", 86400), "committer": person("ann", 86400), "parents": [] });
    match parts.as_slice() {
        ["search", "repos"] => {
            let words: Vec<String> = q.get("q").map(|s| s.to_lowercase()).unwrap_or_default().split_whitespace().map(String::from).collect();
            let found = members()
                .into_iter()
                .filter(|r| words.iter().all(|w| format!("{} {}", r["name"], r["description"]).to_lowercase().contains(w.as_str())))
                .collect();
            Ok(hits(found))
        }
        ["search", "code"] => Ok(json!({ "total": 0, "page": 1, "hits": [], "facets": { "owners": {}, "languages": {} } })),
        ["users", o, "repos"] => Ok(json!(members().into_iter().filter(|r| r["owner"] == *o).collect::<Vec<_>>())),
        ["repos", o, r, rest @ ..] => {
            let repo = members().into_iter().find(|x| x["owner"] == *o && x["name"] == *r).ok_or("Not found")?;
            let readme = json!({ "ref": "main", "commit": commit["id"], "path": "README.md", "id": "e".repeat(40), "size": 40,
                "binary": false, "truncated": false, "text": format!("# {r}\n\n{}\n", repo["description"].as_str().unwrap_or_default()), "language": "Markdown" });
            match rest {
                [] => Ok(repo),
                ["branches"] => Ok(json!([{ "name": "main", "commit": commit, "conflictOf": null }])),
                ["tree"] => Ok(json!({ "ref": "main", "commit": commit["id"], "path": "", "entries": [
                    { "name": "README.md", "path": "README.md", "kind": "file", "mode": "100644", "id": "e".repeat(40), "size": 40 }] })),
                ["readme"] | ["blob"] => Ok(readme),
                ["last"] => Ok(json!({ "README.md": commit })),
                ["paths"] => Ok(json!(["README.md"])),
                ["runs"] => Ok(json!({ "schema": 1, "runs": [] })),
                ["releases"] => Ok(json!({ "schema": 1, "releases": [{ "tag": "v1.0", "commit": commit["id"], "name": "Winter",
                    "notes": "Soups for the cold months.", "prerelease": false, "created": now() - 86400,
                    "assets": [{ "name": "recipes.pdf", "oid": "f".repeat(64), "size": 81_920, "url": format!("https://git.invalid/{o}/{r}.git/info/lfs/objects/{}", "f".repeat(64)) }] }] })),
                ["packages"] => Ok(json!({ "schema": 1, "packages": [{ "kind": "npm", "name": "@ann/soups", "version": "1.0.0", "published": now() - 86400,
                    "files": [{ "name": "soups-1.0.0.tgz", "oid": "e".repeat(64), "size": 2_048, "url": null }] }] })),
                ["commits"] => Ok(json!({ "commits": [commit], "next": null })),
                ["commit", _] => Ok(json!({ "commit": { "message": "Pea soup, the winter one", "id": commit["id"], "summary": commit["summary"],
                    "author": commit["author"], "committer": commit["committer"], "parents": [] }, "files": [], "truncated": false })),
                _ => Err("Not found".into()),
            }
        }
        _ => Err("Not found".into()),
    }
}

static BOXES: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn boxes() -> std::sync::MutexGuard<'static, Vec<Value>> {
    let mut b = BOXES.lock().unwrap_or_else(|e| e.into_inner());
    if b.is_empty() {
        b.push(json!({ "id": "box-7f3a", "name": "home1", "added": 1_796_000_000, "up": true }));
        b.push(json!({ "id": "box-c21e", "name": "cabin", "added": 1_796_100_000, "up": false }));
        b.push(json!({ "id": "box-90bd", "name": "attic", "added": 1_796_200_000, "up": true, "leaving": true }));
    }
    b
}

// the control Worker as the walk's world has it: a box this device added
// by its code, and the fleet's joined boxes as an admin sees them
static JOINED: std::sync::Mutex<Vec<Value>> = std::sync::Mutex::new(Vec::new());
static FLEET_BOXES: std::sync::Mutex<Option<(bool, Vec<Value>)>> = std::sync::Mutex::new(None);
// the fleet's boxes as last read, as the app keeps them
static ADMIN_KEPT: std::sync::Mutex<Option<Value>> = std::sync::Mutex::new(None);
const WALK_BOX: &str = "f209c1751e57d3c451286af649fe5b85ca69083aa43c5f33de37101fb382235a";
const WALK_BOX2: &str = "3b91d2aa07c4e5f6a8b9c0d1e2f3a4b5c6d7e8f9a0b1c2d3e4f5a6b7c8d9e0f1";

fn control(action: &Value) -> Result<Value, String> {
    let mut joined = JOINED.lock().unwrap_or_else(|e| e.into_inner());
    if joined.is_empty() {
        joined.push(json!({ "key": WALK_BOX, "added": now() - 3 * 86400, "lifecycle": "active", "seen": now() - 40, "release": 14, "placed": 2 }));
    }
    let mut fleet = FLEET_BOXES.lock().unwrap_or_else(|e| e.into_inner());
    let (published, boxes) = fleet.get_or_insert_with(|| (false, vec![
        json!({ "key": WALK_BOX, "lifecycle": "active", "owner": "david", "problem": null }),
        json!({ "key": WALK_BOX2, "lifecycle": "active", "owner": "ann", "problem": null }),
    ]));
    let key = action["key"].as_str().unwrap_or_default();
    match action["do"].as_str().unwrap_or_default() {
        "joined" => Ok(json!(*joined)),
        "claim" => {
            let code: String = action["code"].as_str().unwrap_or_default().chars().filter(|c| c.is_ascii_alphanumeric()).collect();
            if code.len() != 8 {
                return Err("no box is showing that code".into());
            }
            let b = json!({ "key": WALK_BOX2, "added": now(), "lifecycle": "active", "seen": 0, "release": 0, "placed": 0 });
            joined.push(b.clone());
            Ok(b)
        }
        "change" => {
            let to = match action["change"].as_str().unwrap_or_default() {
                "pause" => "paused",
                "resume" => "active",
                "retire" => "retired",
                _ => return Err("pause, resume or retire".into()),
            };
            let b = joined.iter_mut().find(|b| b["key"] == key).ok_or("not a box this device added")?;
            b["lifecycle"] = json!(to);
            Ok(b.clone())
        }
        "publishKey" => {
            *published = true;
            Ok(json!("9c1f"))
        }
        "adminBoxes" => {
            let v = json!({ "published": *published, "boxes": *boxes });
            *ADMIN_KEPT.lock().unwrap_or_else(|e| e.into_inner()) = Some(v.clone());
            Ok(v)
        }
        "adminBoxesKept" => Ok(ADMIN_KEPT.lock().unwrap_or_else(|e| e.into_inner()).clone().unwrap_or(Value::Null)),
        "removeBox" => {
            boxes.iter_mut().filter(|b| b["key"] == key).for_each(|b| b["lifecycle"] = json!("removed"));
            Ok(Value::Null)
        }
        other => Err(format!("{other:?}: not a control action")),
    }
}

fn rename_box(id: &str, name: &str) -> Result<Value, String> {
    let mut b = boxes();
    let found = b.iter_mut().find(|x| x["id"] == id).ok_or("no such box")?;
    found["name"] = json!(name);
    Ok(found.clone())
}

fn set_setting(name: String, value: Value) -> Result<Value, String> {
    if let Some(done) = crate::walk_crash::set(&name, &value) {
        return done;
    }
    if name == "terminalHere" {
        crate::walk_computers::TERMINAL_HERE.store(value == true, Ordering::SeqCst);
        return Ok(json!({}));
    }
    // by the settings' own rule
    if name == "newComputer" {
        commonty_app_core::settings::Settings::default().set(&name, &value)?;
        *crate::walk_computers::NEW.lock().unwrap_or_else(|e| e.into_inner()) = value;
        return Ok(json!({}));
    }
    if name == "space" {
        world().space = value.as_str().map(String::from);
        return Ok(json!({"space": value}));
    }
    if name == "walk" {
        verdict(&value);
    }
    // a step's measurement, for the log beside its name
    if name == "walk-note" {
        eprintln!("walk:   {}", value.as_str().unwrap_or_default());
        return Ok(json!({}));
    }
    if name == "walk-step" {
        // a step's: its name and whether it held; a layout's: a string
        if let Some(held) = value["held"].as_bool() {
            STEP_HELD.store(held, std::sync::atomic::Ordering::SeqCst);
        }
        let mut seen = STEP.0.lock().unwrap_or_else(|e| e.into_inner());
        *seen = value.as_str().or(value["step"].as_str()).map(String::from);
        STEP.1.notify_all();
        return Ok(json!({}));
    }
    if name == "walk-world" {
        // played before the world is held: a drag takes seconds, and the page
        // asks for its photos meanwhile
        #[cfg(target_os = "linux")]
        if let Some(acts) = value["hand"].as_array() {
            crate::frametest::hand(&acts.iter().filter_map(|a| a.as_str()).collect::<Vec<_>>())?;
        }
        let mut w = world();
        w.empty = value["empty"].as_bool().unwrap_or(w.empty);
        w.sync_holds = value["syncHolds"].as_bool().unwrap_or(w.sync_holds);
        w.guest = value["guest"].as_bool().unwrap_or(w.guest);
        w.no_account = value["noAccount"].as_bool().unwrap_or(w.no_account);
        w.needs_pin = value["needsPin"].as_bool().unwrap_or(w.needs_pin);
        w.needs_lock = value["needsLock"].as_bool().unwrap_or(w.needs_lock);
        w.update_ready = value["updateReady"].as_bool().unwrap_or(w.update_ready);
        w.camera = value["camera"].as_bool().unwrap_or(w.camera);
        if let Some(t) = value.get("recoveryTest") {
            w.recovery_test = t.clone();
        }
        w.compared = value["compared"].as_bool().unwrap_or(w.compared);
        w.tv = value["tv"].as_bool().unwrap_or(w.tv);
        if let Some(on) = value["photosImport"].as_bool() {
            walk_import(on);
        }
        if value["photosArrive"].as_bool() == Some(true) {
            walk_arrive();
        }
        crate::walk_movies::set(&value);
        crate::walk_music::set(&value);
        crate::walk_projects::set(&value);
        crate::walk_games::set(&value);
        crate::walk_org::set(&value);
        crate::walk_people::set(&value);
        crate::walk_pages::set(&value);
        crate::walk_crash::world(&value);
        if let Some(on) = value["photosOpenFails"].as_bool() {
            PHOTOS_OPEN_FAILS.store(on, Ordering::SeqCst);
        }
        if let Some(on) = value["photosMonthsLate"].as_bool() {
            MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner()).0 = on;
        }
        if value["photosMonthsCome"].as_bool() == Some(true) {
            MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner()).1 += 1;
            MONTHS_LATE.1.notify_all();
        }
        if let Some(on) = value["photosCold"].as_bool() {
            let mut c = PHOTOS_COLD.lock().unwrap_or_else(|e| e.into_inner());
            c.0 = on;
            c.1.clear();
        }
        if value["agentAskPhotos"].as_bool() == Some(true) {
            AGENT_PHOTOS.lock().unwrap_or_else(|e| e.into_inner()).0 = true;
            if let Some(app) = APP.get() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
                }
            }
        }
        let card = value["agentAskCard"].as_str().map(|site| commonty_agent::proto::Risk::GiveDetails { name: "Everyday".into(), site: site.into(), inside: value["agentCardOn"].as_str().map(str::to_string), card: true, pin: false,
            gives: ["number", "expiry date", "security code"].map(String::from).into() });
        let card = card.or_else(|| value["agentAskPasskey"].as_str().map(|site| commonty_agent::proto::Risk::PinNewPasskey { login: "Bank".into(), site: site.into() }));
        if value["agentAsk"].as_bool() == Some(true) || value["agentAskPin"].as_bool() == Some(true) || card.is_some() {
            match value["agentAskPin"].as_bool() {
                Some(true) => AGENT_PIN.store(true, Ordering::SeqCst),
                _ if card.is_some() => *AGENT_CARD.lock().unwrap_or_else(|e| e.into_inner()) = card,
                _ => AGENT.lock().unwrap_or_else(|e| e.into_inner()).1 = true,
            }
            if let Some(app) = APP.get() {
                if let Some(w) = app.get_webview_window("main") {
                    let _ = w.eval("window.dispatchEvent(new CustomEvent('commonty-agent'));");
                }
            }
        }
        if let Some(ms) = value["gitSlow"].as_u64() {
            w.git_slow_ms = ms;
        }
        // every request to the git world's boxes this slow
        if let Some(ms) = value["gitBoxSlow"].as_u64() {
            commonty_app_git::gitworld::BOX_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
        }
        // the app started again: nothing of Git's kept in memory
        if value["gitCold"].as_bool() == Some(true) {
            commonty_git::app::forget_all(u64::MAX);
        }
        if let Some(ms) = value["netSlow"].as_u64() {
            w.net_slow_ms = ms;
        }
        if let Some(ms) = value["statusSlow"].as_u64() {
            w.status_slow_ms = ms;
        }
        if let Some(n) = value["uploadsWaiting"].as_u64() {
            w.uploads = (n, value["uploadsError"].as_str().map(String::from));
        }
        if let Some(on) = value["photosEdited"].as_bool() {
            *SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner()) = (on, None);
        }
        if let Some(on) = value["photosMany"].as_bool() {
            PHOTOS_MANY.store(on, Ordering::SeqCst);
        }
        if let Some(on) = value["photosNoPlaces"].as_bool() {
            PHOTOS_NO_PLACES.store(on, Ordering::SeqCst);
        }
        if let Some(on) = value["photosNoTiles"].as_bool() {
            PHOTOS_NO_TILES.store(on, Ordering::SeqCst);
        }
        // the controller's computer list not answering, or failing
        if let Some(on) = value["computersHang"].as_bool() {
            crate::walk_computers::LIST_HANGS.store(on, Ordering::SeqCst);
        }
        if let Some(e) = value.get("computersFail") {
            *crate::walk_computers::LIST_FAILS.lock().unwrap_or_else(|e| e.into_inner()) = e.as_str().map(String::from);
        }
        // the CPU the box says: a share, or "unknown"; null is its own again
        if let Some(c) = value.get("computersCpu") {
            *crate::walk_computers::CPU.lock().unwrap_or_else(|e| e.into_inner()) =
                if c.is_null() { None } else if c == "unknown" { Some(Value::Null) } else { Some(c.clone()) };
        }
        // a computer's box, alone, this slow to answer
        if let Some(ms) = value["computersBoxSlow"].as_u64() {
            crate::walk_computers::BOX_MS.store(ms, Ordering::SeqCst);
        }
        // the app connected to the boxes only this much later
        if let Some(ms) = value["computersConnect"].as_u64() {
            *crate::walk_computers::CONNECTS.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now() + Duration::from_millis(ms));
        }
        // Developer settings' programs list not answering
        if let Some(on) = value["agentHang"].as_bool() {
            AGENT_HANGS.store(on, Ordering::SeqCst);
        }
        // no terminal program on this computer
        if let Some(on) = value["noTerminal"].as_bool() {
            crate::walk_computers::NO_TERMINAL.store(on, Ordering::SeqCst);
        }
        // the next change to a computer refused by the controller
        if let Some(on) = value["computerRefuses"].as_bool() {
            crate::walk_computers::REFUSES.store(on, Ordering::SeqCst);
        }
        // stock git pushes through the walk's own agent, as through the app's
        if let Some(repo) = value["gitPush"].as_str() {
            walk_git()?.push_example(repo)?;
            commonty_git::app::tell_moved(repo);
        }
        if let Some(repo) = value["gitBranch"].as_str() {
            walk_git()?.push_branch(repo, "beans")?;
            commonty_git::app::tell_moved(repo);
        }
        if let Some(repo) = value["gitPart"].as_str() {
            walk_git()?.push_part(repo)?;
            commonty_git::app::tell_moved(repo);
        }
        if let Some(repo) = value["gitTaller"].as_str() {
            walk_git()?.push_taller(repo, "taller")?;
            commonty_git::app::tell_moved(repo);
        }
        // a large one, with 5000 commits and 131 models kept as Git LFS objects; WALK_GIT_MB
        // makes it as large as people have
        if let Some(repo) = value["gitLarge"].as_str() {
            let mb = std::env::var("WALK_GIT_MB").ok().and_then(|m| m.parse().ok()).unwrap_or(24);
            let began = std::time::Instant::now();
            walk_git()?.push_large(repo, mb, 5000, 131)?;
            eprintln!("walk:   {repo}: {mb} MB and 131 models pushed in {} s", began.elapsed().as_secs());
            commonty_git::app::tell_moved(repo);
        }
        // bytes a second the git world's boxes send together
        if let Some(rate) = value["gitBoxRate"].as_u64() {
            commonty_app_git::gitworld::BOX_RATE.store(rate, std::sync::atomic::Ordering::Relaxed);
        }
        // the large part of what is read held back, until it is let go
        if let Some(on) = value["gitHold"].as_bool() {
            use commonty_app_git::gitworld::BOX_GATE;
            if on { BOX_GATE.shut(commonty_git::early::MOST) } else { BOX_GATE.open() }
        }
        // whether this device has the whole copy
        if let Some(repo) = value["gitWhole"].as_str() {
            return Ok(json!({ "whole": !walk_git()?.local().cold(repo) }));
        }
        if let Some(n) = value["filesAlone"].as_u64() {
            w.files_alone = n as usize;
        }
        if let Some(n) = value["appsAlone"].as_u64() {
            w.apps_alone = n as usize;
        }
        if let Some(wrong) = value["clockWrong"].as_bool() {
            w.clock_wrong = wrong;
        }
        if let Some(off) = value["offline"].as_bool() {
            w.offline = off;
            // as the app tells it when a service stops answering
            if let Some(app) = APP.get() {
                crate::tell::online(app, off);
            }
        }
        return Ok(json!({}));
    }
    if name == "filesApps" {
        world().files_apps = value == true;
        return Ok(status_now()["settings"].clone());
    }
    Ok(json!({ "background": true, "autostart": true, "idleMinutes": 15, "cacheMb": 200 }))
}

// the longest a step's check waits to hold
const STEP_MOST: Duration = Duration::from_secs(30);
// the step the page last reported, and a wakeup when it does
static STEP: (Mutex<Option<String>>, std::sync::Condvar) = (Mutex::new(None), std::sync::Condvar::new());
// whether the step last reported held
static STEP_HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
// the last error Git gave the walk's page, for a step that did not hold
static GIT_ERROR: Mutex<Option<String>> = Mutex::new(None);
// steps in a row that did not hold, and the first of them: at FAILED_MOST
// the walk stops, a broken section costing minutes, not the whole timeout
const FAILED_MOST: usize = 5;

fn step_seen(name: &str, most: Duration) -> bool {
    let start = std::time::Instant::now();
    let mut seen = STEP.0.lock().unwrap_or_else(|e| e.into_inner());
    while seen.as_deref() != Some(name) {
        let left = most.saturating_sub(start.elapsed());
        if left.is_zero() {
            return false;
        }
        seen = STEP.1.wait_timeout(seen, left).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
    }
    true
}

/// `WALK_FAR_SEEKS=n`, for finding what stops the player: after the Movies
/// steps that seek, n more far seeks of a playing film (the player's steps
/// in a loop, in one window), each timed from the seek to the picture; the
/// page says its count every 25 into the log (the walk's note lines), and
/// this thread asks it every 10 s, so a page that stopped answering is said
/// at once, whatever its process is doing. Ends the walk when done (2).
fn far_seeks(win: &tauri::WebviewWindow, n: u32) {
    // `WALK_BACK_SEEKS=n`: the short path instead: a seek whose stream begins
    // while a long piece is being appended, then the bar on and back before
    // the next stream has begun (PlayerSeekWhileAppending, then
    // PlayerSeekBackWhileStarting)
    let js = if std::env::var_os("WALK_BACK_SEEKS").is_some() { format!(
        "(async () => {{ const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), note = (m) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: m }}); \
           const st = window.__far = {{ i: 0, stuck: 0, slow: 0, max: 0, done: false }}; \
           const landed = async (to) => {{ const t0 = performance.now(); while (v.seeking || v.readyState < 3 || Math.abs(v.currentTime - to) > 12) {{ if (performance.now() - t0 > 20000) return -1; await pause(20); }} return performance.now() - t0; }}; \
           const away = () => {{ const b = v.buffered, gaps = []; let from = 0; for (let i = 0; i < b.length; i++) {{ gaps.push([from, b.start(i)]); from = b.end(i); }} gaps.push([from, v.duration]); const g = gaps.sort((x, y) => (y[1] - y[0]) - (x[1] - x[0]))[0]; return (g[0] + g[1]) / 2; }}; \
           for (let i = 0; i < {n}; i++) {{ const sb = window.__sb; if (v.paused) await v.play().catch(() => {{}}); \
             await __w.world({{ convertHold: true }}); const to = away(); v.currentTime = to; await pause(300); while (sb.updating) await pause(1); \
             const piece = window.__piece, times = Math.max(2, Math.min(60, Math.floor(24e6 / piece.byteLength))), big = new Uint8Array(piece.byteLength * times); for (let k = 0; k < times; k++) big.set(new Uint8Array(piece), k * piece.byteLength); window.__append.call(sb, big); \
             await __w.world({{ convertHold: false }}); const a = await landed(to); await pause(200 + (i * 137) % 900); \
             await __w.world({{ convertHold: true }}); const back = v.currentTime; v.currentTime = away(); await pause(300); v.currentTime = back; await pause((i * 97) % 700); await __w.world({{ convertHold: false }}); const c = await landed(back); await pause(150); \
             st.i = i + 1; for (const ms of [a, c]) {{ if (ms < 0) st.stuck++; else {{ if (ms > 3000) st.slow++; st.max = Math.max(st.max, ms); }} }} \
             if (a < 0 || c < 0) await note(`round ${{i + 1}} did not land in 20 s (${{Math.round(a)}}, ${{Math.round(c)}}; seeking ${{v.seeking}}, ready ${{v.readyState}}): ${{(window.__movies.trace ?? []).slice(-14).join(' | ')}}`); \
             if ((i + 1) % 10 === 0) await note(`back seeks ${{i + 1}} of {n}: ${{st.stuck}} stuck, ${{st.slow}} over 3 s, slowest ${{Math.round(st.max)}} ms`); }} \
           st.done = true; }})().catch((e) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: `back seeks threw ${{e}}` }}))"
    ) } else { format!(
        "(async () => {{ const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), note = (m) => window.__TAURI__.core.invoke('set_setting', {{ name: 'walk-note', value: m }}); \
           const st = window.__far = {{ i: 0, stuck: 0, slow: 0, max: 0, done: false }}; \
           const landed = (to) => new Promise((res) => {{ const t0 = performance.now(); const tick = () => {{ if (!v.seeking && v.readyState >= 3 && Math.abs(v.currentTime - to) < 12) res(performance.now() - t0); else if (performance.now() - t0 > 20000) res(-1); else setTimeout(tick, 20); }}; tick(); }}); \
           if (v.paused) await v.play().catch(() => {{}}); \
           for (let i = 0; i < {n}; i++) {{ const d = v.duration, at = v.currentTime; \
             const to = at < d / 2 ? d * (0.62 + (i * 0.037) % 0.3) : d * (0.05 + (i * 0.041) % 0.3); \
             v.currentTime = to; const ms = await landed(to); st.i = i + 1; \
             if (ms < 0) {{ st.stuck++; await note(`far seek ${{i + 1}} to ${{to.toFixed(1)}} did not land in 20 s (seeking ${{v.seeking}}, ready ${{v.readyState}}, at ${{v.currentTime.toFixed(1)}})`); }} \
             else {{ if (ms > 3000) st.slow++; st.max = Math.max(st.max, ms); }} \
             if ((i + 1) % 25 === 0) await note(`far seeks ${{i + 1}} of {n}: ${{st.stuck}} stuck, ${{st.slow}} over 3 s, slowest ${{Math.round(st.max)}} ms`); \
             await pause(((i * 7) % 3) * 40); \
             if (i % 3 === 2) {{ v.pause(); await pause(30 + (i * 11) % 50); }} \
             if (v.paused) await v.play().catch(() => {{}}); }} \
           st.done = true; }})()"
    ) };
    let _ = win.eval(js);
    let start = std::time::Instant::now();
    loop {
        std::thread::sleep(Duration::from_secs(10));
        *STEP.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let _ = win.eval("window.__TAURI__.core.invoke('set_setting', { name: 'walk-step', value: window.__far?.done ? 'far-done' : 'far-ping' })");
        let said = {
            let mut seen = STEP.0.lock().unwrap_or_else(|e| e.into_inner());
            let t = std::time::Instant::now();
            while seen.is_none() && t.elapsed() < Duration::from_secs(25) {
                seen = STEP.1.wait_timeout(seen, Duration::from_secs(25)).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
            }
            seen.clone()
        };
        match said.as_deref() {
            None => {
                eprintln!("walk: far seeks not reported after {} s: the page stopped answering", start.elapsed().as_secs());
                // the stacks are taken meanwhile (check-native-ui.sh)
                std::thread::sleep(Duration::from_secs(90));
                crate::testexit::end(3);
            }
            Some("far-done") => {
                eprintln!("walk: far seeks done in {} s", start.elapsed().as_secs());
                crate::testexit::end(2);
            }
            _ => {}
        }
    }
}

// One step: what to do in the page, the screenshot's name, and what must be
// on the page after
struct Step {
    name: &'static str,
    act: &'static str,
    expect: &'static str,
    // why the check holds before the act too, for what an act must leave as
    // it is; "" for a check the act makes true (walk_look.js)
    still: &'static str,
}

const fn s(name: &'static str, act: &'static str, expect: &'static str) -> Step {
    Step { name, act, expect, still: "" }
}

const fn still(name: &'static str, act: &'static str, expect: &'static str, why: &'static str) -> Step {
    Step { name, act, expect, still: why }
}

// small page helpers the steps use: click by text or selector, up to Home from
// however deep in and an app opened there, type, and the world changed
// the page's layout check (walk_layout.js)
const LAYOUT: &str = include_str!("walk_layout.js");
// when a step is looked at, and what it may not be (walk_look.js)
const LOOK: &str = include_str!("walk_look.js");
// a person's pointer, wheel and keys on Photos (walk_photos.js)
const HANDS: &str = include_str!("walk_photos.js");

/// What Monty remembers in the walk: two notes, until they are deleted
fn memory(action: &Value) -> Value {
    static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if action["do"] == "memory_delete_all" { GONE.store(true, Ordering::SeqCst); }
    let notes = if GONE.load(Ordering::SeqCst) { vec![] } else { vec![json!({ "id": "1", "text": "Tea, not coffee" }), json!({ "id": "2", "text": "The box is in the closet" })] };
    json!({ "on": true, "notes": notes })
}

// `work`: how long the page itself needs for `f`, in ms of its thread on a CPU:
// the clock also counts what a busy machine keeps it waiting (78 ms alone, 186
// with builds beside it, 2026-12-26). Read while the page stands still (a
// request it waits for) with what came before laid out, so nothing it does
// before or after is in it; the clock where the thread cannot be read. -1 if `f` says no
const HELPERS: &str = "window.__w = {\
  click(sel, text) { const all = [...document.querySelectorAll(sel)]; const e = text ? all.find((x) => x.textContent.trim() === text) || all.find((x) => x.textContent.includes(text)) : all[0];\
    if (!e) { window.__errors.push('walk: nothing to click: ' + sel + ' ' + (text || '')); return; } e.click(); },\
  async home(app) { for (let i = 0; i < 4 && !document.querySelector('.home-page .app'); i++) { this.click('c-header .home'); await new Promise((r) => setTimeout(r, 300)); } this.click('.home-page .app', app); },\
  type(sel, v) { const e = document.querySelector(sel); if (!e) { window.__errors.push('walk: no field ' + sel); return; }\
    e.value = v; e.dispatchEvent(new Event('input', { bubbles: true })); },\
  /* a tool of the PDF viewer's bar: its symbol, or in a narrow window its place in the menu of its group */\
  async tool(name) { const seen = (s) => [...document.querySelectorAll('.pdfv-tools ' + s)].filter((b) => b.offsetWidth); const one = seen('button').find((b) => b.ariaLabel === name); if (one) { one.click(); return; }\
    for (const g of seen('button[aria-haspopup=menu]')) { g.click(); await new Promise((d) => setTimeout(d, 60)); const it = [...document.querySelectorAll('.c-menu button')].find((b) => b.querySelector('.words').textContent === name); if (it) { it.click(); return; } g.click(); await new Promise((d) => setTimeout(d, 60)); }\
    window.__errors.push('walk: no tool ' + name); },\
  /* a text of the shared editor: what was typed in it comes in as from the keyboard */\
  words(sel) { return document.querySelector(sel)?.text?.me.value; },\
  write(sel, v) { const t = document.querySelector(sel)?.text?.me; if (!t) { window.__errors.push('walk: no text ' + sel); return; } t.value = v.slice(0, -1); t.focus(); document.execCommand('insertText', false, v.slice(-1)); },\
  cpu() { const r = new XMLHttpRequest(); r.open('GET', (/Android/.test(navigator.userAgent) ? 'http://photo.localhost' : 'photo://localhost') + '/walk/g/cpu', false); r.send(); return JSON.parse(r.responseText)?.main ?? 0; },\
  work(f) { document.body.offsetHeight; const from = this.cpu(); const t = performance.now(); const ok = f(); const wall = performance.now() - t; const cpu = (this.cpu() - from) / 1e6;\
    window.__work = `${wall.toFixed(1)} on the clock`; return ok ? (cpu > 0 ? Math.min(wall, cpu) : wall) : -1; },\
  world(v) { return window.__TAURI__.core.invoke('set_setting', { name: 'walk-world', value: v }); },\
  import(path) { return import(new URL(path, location.href).href); },\
  kept(name) { window.__kept = null; const poll = setInterval(async () => { if (![...document.querySelectorAll('.c-toast .words')].some((t) => t.textContent === 'Saved ' + name)) return;\
      clearInterval(poll); window.__kept = await window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_saved' } }); }, 100); },\
  menu(item) { this.click('c-header .me'); this.click('c-header [role=menuitem]', item); },\
  filter(text) { document.querySelector('.pj-chips-clear button')?.click(); const f = document.querySelector('.pj-filter'); f.value = text; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); document.activeElement?.blur(); },\
  /* filtered, and `then` done on the rows the filter gave, not on those before them */\
  async filtered(text, then) { const rows = () => [...document.querySelectorAll('.pj-list:not(.away) .pj-row')].map((r) => r.dataset.id).join(), wait = async (ok) => { for (let i = 0; i < 500 && !ok(); i++) await new Promise((done) => setTimeout(done, 20)); };\
    await wait(rows); const was = rows(); this.filter(text); await wait(() => rows() && rows() !== was); then(); },\
  chain(...acts) { document.querySelector('.c-veil .c-popup-x')?.click(); acts.forEach((a, i) => setTimeout(() => (typeof a === 'string' ? document.dispatchEvent(new KeyboardEvent('keydown', { key: a, bubbles: true })) : typeof a === 'function' ? a() : this.click(...a)), 100 + i * 400)); },\
  exported(name, press, before) { window.__saved = window.__opened = window.__acts = null; const ask = (what) => window.__TAURI__.core.invoke('pages', { action: { do: what } });\
    const poll = setInterval(async () => { const t = [...document.querySelectorAll('.c-toast')].at(-1); if (t?.querySelector('.words').textContent !== 'Saved ' + name) return;\
      clearInterval(poll); window.__acts = t.textContent; window.__toasts = document.querySelectorAll('.c-toast.acts').length; [...t.querySelectorAll('button')].find((b) => b.textContent === press)?.click(); window.__saved = await ask('walk_saved'); setTimeout(async () => { window.__opened = await ask('walk_opened'); }, 300); }, 100);\
    if (before) { document.querySelector('.pages-screen .pmenu-open').click(); this.click('.pmenu button', 'Export'); document.querySelector('.pexport input[value=' + before + ']').click(); } },\
  popped(title) { return document.querySelector('.c-veil .c-popup h2')?.textContent === title; },\
  /* a click on something that comes in its own time: waited for, then clicked */\
  async press(sel, text) { for (let i = 0; i < 1000 && ![...document.querySelectorAll(sel)].some((x) => !text || x.textContent.includes(text)); i++) await new Promise((done) => setTimeout(done, 20)); this.click(sel, text); },\
  homeWithout(...off) { return window.__home.filter((n) => !off.includes(n)).join(); },\
  homeGitAt(i) { const l = window.__home.filter((n) => n !== 'Git'); l.splice(i, 0, 'Git'); return l.join(); },\
  openRepo(name) { window.__repo = -1; const t = performance.now(); const shown = () => document.querySelector('c-repohead .repo')?.textContent === name && [...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md';\
    const o = new MutationObserver(() => { if (shown()) { window.__repo = performance.now() - t; o.disconnect(); } }); o.observe(document.body, { childList: true, subtree: true }); this.click('.git-home .repo-row .rname', name); },\
  async largeTabs(name) { const got = {}, wait = (ms) => new Promise((r) => setTimeout(r, ms));\
    for (const tab of ['Issues', 'Pull requests', 'Commits', 'Branches', 'Tags', 'Releases', 'Packages', 'Actions', 'Activity', 'Images', 'Settings', 'Code']) {\
      const t = performance.now(); this.click('c-repohead .tabs a', tab); got[tab] = -1;\
      while (performance.now() - t < 2500) { await wait(20); const main = document.querySelector('.git-page'); if (document.querySelector('c-repohead .tabs a[aria-selected=true]')?.textContent.startsWith(tab) && main?.textContent.trim() && !main.textContent.includes('Loading…')) { got[tab] = Math.round(performance.now() - t); break; } } }\
    got.whole = (await this.world({ gitWhole: name })).whole; window.__tabs = got; },\
  openLarge(name) { const t = performance.now(), l = window.__large = {}, at = { files: () => document.querySelectorAll('.tree-card .frow .fname').length === 9, commit: () => document.querySelector('.tree-card .last-bar .cmsg')?.textContent === 'Build 4999', readme: () => document.querySelector('.readme .md h1')?.textContent === 'Workshop' };\
    const o = new MutationObserver(() => { for (const [k, there] of Object.entries(at)) if (!(k in l) && there()) l[k] = Math.round(performance.now() - t); if (Object.keys(l).length === 3) { o.disconnect(); this.world({ gitWhole: name }).then((w) => { l.whole = w.whole; }); } });\
    o.observe(document.body, { childList: true, subtree: true, characterData: true }); this.click('.git-home .repo-row .rname', name); },\
};";

// Restart on a computer's page, after its reset is through: the pill as
// the click leaves it, the busy button, and each word the pill says after
const COMPUTER_RESTART: &str = "setTimeout(() => { const pill = () => document.querySelector('.cp-one .cp-pill')?.textContent; window.__cp = { said: [pill()] };\
  new MutationObserver(() => { const p = pill(); if (p && p !== window.__cp.said.at(-1)) window.__cp.said.push(p); }).observe(document.querySelector('.cp-page'), { childList: true, subtree: true, characterData: true });\
  __w.click('.cp-acts button', 'Restart'); window.__cp.clicked = pill(); window.__cp.busy = document.querySelector('.cp-acts button[aria-busy=true]')?.textContent; }, 1600)";

// The Photos scroll (PhotosScrollLoad): `run` scrolls the grid N frames
// from `from`, the first half at a wheel's pace and the rest a fling (a
// set distance each frame, so the work is the same however fast the
// machine), and gives back what the grid did meanwhile (photos.js,
// tileStats), how often anything asked the page where an element of Photos
// is (each such read lays the page out again if it changed), the web
// process's main-thread CPU time a frame (walkCpu) and the frames' gaps
// What the steps of "a conversion asked for ahead" use (PlayerPrepared*): counting the conversions
// the walk's device runs, resting the pointer on the bar, jumping, opening the film again
const PREP_KIT: &str = "window.__prep = { wait: (ms) => new Promise((r) => setTimeout(r, ms)),\
  ask: (a) => window.__TAURI__.core.invoke('movies', { action: { space: null, ...a } }),\
  counts() { return this.ask({ do: 'convertCounts' }); },\
  bar: () => document.querySelector('.mv-player .mv-seek'),\
  away(not = -999) { const v = __mv.v(); const loaded = (t) => { for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) - 3 <= t && t < v.buffered.end(i) + 3) return true; return false; }; return [20, 60, 100, 140, 170].find((t) => !loaded(t) && Math.abs(t - v.currentTime) > 10 && Math.abs(t - not) > 20) ?? 170; },\
  rest(to) { const bar = this.bar(), r = bar.getBoundingClientRect(); bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: r.left + (to / __mv.v().duration) * r.width, clientY: r.top + 4 })); },\
  go(to) { const bar = this.bar(); bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); },\
  async landed(to, most = 8000) { const v = __mv.v(), t0 = performance.now(); while (performance.now() - t0 < most) { if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - to) < 3) return performance.now() - t0; await this.wait(30); } return -1; },\
  async reopen() { document.querySelector('.mv-player .mv-p-top button')?.click(); await this.wait(700); __mv.card('.mv-shelf').click(); await this.wait(900); [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play' || b.textContent.startsWith('Resume')).click(); await this.wait(3000); } };";
const SCROLL_KIT: &str = "window.__scroll = { inv: (d) => window.__TAURI__.core.invoke('photos', { action: { do: d } }),\
  reads() { let n = 0; const undo = []; const ours = (e) => e instanceof Element && (e.closest('.ph-page') || e.matches?.('.ph-scroll'));\
    const wrap = (proto, k) => { const d = Object.getOwnPropertyDescriptor(proto, k); if (!d) return; undo.push(() => Object.defineProperty(proto, k, d));\
      if (d.get) Object.defineProperty(proto, k, { ...d, get() { if (ours(this)) n++; return d.get.call(this); } });\
      else if (typeof d.value === 'function') Object.defineProperty(proto, k, { ...d, value(...a) { if (ours(this)) n++; return d.value.apply(this, a); } }); };\
    for (const k of ['clientWidth', 'clientHeight', 'clientTop', 'clientLeft', 'scrollTop', 'scrollLeft', 'scrollHeight', 'scrollWidth', 'getBoundingClientRect', 'getClientRects']) wrap(Element.prototype, k);\
    for (const k of ['offsetWidth', 'offsetHeight', 'offsetTop', 'offsetLeft', 'offsetParent', 'innerText']) wrap(HTMLElement.prototype, k);\
    return { count: () => n, stop: () => undo.forEach((f) => f()) }; },\
  async run(from, N) { const m = await import('./screens/photos/photos.js'); const sc = document.querySelector('.ph-scroll'); sc.scrollTop = from; await new Promise((r) => setTimeout(r, 600));\
    const s0 = { ...m.tileStats }; const c0 = await this.inv('walkCpu'); const reads = this.reads(); const gaps = []; let y = from, n = 0, last = 0;\
    await new Promise((done) => { const step = (t) => { if (n) gaps.push(t - last); last = t; n++; y += n <= N / 2 ? 40 : 120; sc.scrollTop = y; if (n < N) requestAnimationFrame(step); else done(); }; requestAnimationFrame(step); });\
    const read = reads.count(); reads.stop(); const c1 = await this.inv('walkCpu'); const d = Object.fromEntries(Object.keys(s0).map((k) => [k, m.tileStats[k] - s0[k]])); d.inFlightMost = m.tileStats.inFlightMost;\
    const imgs = [...sc.querySelectorAll('.ph-tile img')].length;\
    return { n, end: sc.scrollTop - from, gaps, read, imgs, ...d, cpu: c0 && c1 ? (c1.main - c0.main) / 1e6 / N : null }; },\
};";
// a few frames far down with the grid made to decode as <img> (what a
// window without bitmaps does), which must show in the counts: the step
// proves each time that it would catch that. Kept to one screen's tiles and
// let settle: with 60 frames of them (120 to 230 tiles), PhotoOpen after
// took 34 and 61 ms on CI, not 12 to 28. Then the long scroll from the top,
// which leaves the grid as the steps after it expect
const SCROLL_LOAD: &str = "(async () => { window.__sl = null; window.__walkTilesByImage = true;\
  let back; try { back = await window.__scroll.run(40000, 4); } finally { window.__walkTilesByImage = false; } await new Promise((r) => setTimeout(r, 1500));\
  const r = await window.__scroll.run(0, 300); window.__sl = { r, back }; })()";
// Judged on counts, which are the same on every machine: tiles decoded, none
// an <img> in the grid (a canvas keeps its pixels; an <img> is decoded again
// as it paints), at most one draw a frame, the page asked where its elements
// are no more than the three reads of each draw, at most 6 decodes at once,
// no video read ahead in a fling; and the <img> way caught. CPU time and
// frame gaps are said, not judged: they are the machine's (2026-12-19: 5.32
// and 6.73 ms on two runners at once, against a 6.5 ms limit; 2026-12-24,
// the page decoding: 8.5 ms and gaps p50 21, p95 36, against the worker's
// 6.5 ms and p50 21, p95 41)
const SCROLL_LOAD_OK: &str = "=(() => { const x = window.__sl; if (!x) return false; const { r, back } = x; const g = [...r.gaps].sort((a, b) => a - b); const q = (f) => g[Math.min(g.length - 1, Math.floor(g.length * f))].toFixed(1);\
  window.__note = `${r.n} frames to ${Math.round(r.end)} px: ${r.decodes} tiles decoded, ${r.imgs} <img> tiles, ${r.draws} draws, ${r.read} layout reads, ${r.inFlightMost} decodes at most at once, ${r.videosAhead} videos read ahead; as <img>: ${back.imgs} <img>; main thread ${r.cpu === null ? 'not read' : r.cpu.toFixed(2) + ' ms'} CPU a frame, gaps p50 ${q(0.5)} p95 ${q(0.95)} max ${g[g.length - 1].toFixed(1)} ms`;\
  return r.end > 20000 && r.decodes > 0 && r.imgs === 0 && r.draws <= r.n + 2 && r.read <= 3 * r.draws + 6 && r.inFlightMost <= 6 && r.videosAhead === 0 && back.imgs > 0; })()";

// Two syncs in a row build the grid twice, and the month the first one asked
// for is answered last: the rows it was for are gone, and the tiles on
// screen keep their pictures. Then the grid as the steps after it expect
const LATE_MONTH: &str = "(async () => { window.__late = null; const wait = (ms) => new Promise((r) => setTimeout(r, ms));\
  const until = async (f) => { for (let i = 0; i < 1500 && !f(); i++) await wait(10); };\
  const { photos } = await import('./screens/photos/photos.js'); const sc = document.querySelector('.ph-scroll'); const s = sc.getBoundingClientRect();\
  const seen = () => [...document.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > s.top && r.top < s.bottom; });\
  const bare = () => seen().filter((t) => !t.firstElementChild).length;\
  sc.scrollTop = window.__photos.months[2] + 100; await until(() => seen().length && !bare());\
  await __w.world({ photosMonthsLate: true }); photos.changed(['photos']); await until(() => !seen().length); await wait(300);\
  await __w.world({ photosMonthsLate: false }); photos.changed(['photos']); await until(() => seen().length && !bare()); const before = bare();\
  await __w.world({ photosMonthsCome: true }); await wait(500); window.__late = { tiles: seen().length, before, after: bare() }; sc.scrollTop = 0; })()";

// Git opened from Home, timed until its list of repositories shows
const GIT_HOME_TIMED: &str = "(() => { window.__homeMs = -1; const t = performance.now(); __w.click('.home-page .app', 'Git'); const tick = () => { if (document.querySelector('.git-home .main-col .repo-row')) window.__homeMs = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()";

// the app started again, as far as Git goes: nothing kept in memory or in
// the page, then Git's home, which takes its fresh look of the list
const GIT_COLD: &str = "__w.world({ gitCold: true }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })";

// the sound that is heard is the file's: one tone (WALK_SOUND, 220 Hz) and
// nothing beside it. WebKit on Linux may leave a second out of a sound that is
// led through the page, as this listener does, and the person hears no gap: a
// silence is no fault, another sound is, and seconds four to six have no gap.
// That it starts at once is FILE_SOUND_TIME's, which nobody listens to
const FILE_SOUND: &str = r#"window.__heard = { right: 0, silent: 0, wrong: [], gaps: [], c: new AudioContext() };
import('./app.js').then(async (app) => {
  // listening already as the file is opened
  const c = window.__heard.c, on = c.createConstantSource(); on.offset.value = 0; on.connect(c.destination); on.start(); await c.resume();
  while (!(c.currentTime > 0.2)) await new Promise((r) => setTimeout(r, 20));
  // on each element as it is made: put in while one plays, it breaks the sound itself
  const h = window.__heard, make = document.createElement, heard = new Map();
  document.createElement = function (name, ...rest) {
    const e = make.call(this, name, ...rest);
    if (name === 'audio') {
      const n = c.createAnalyser();
      n.fftSize = 4096; n.smoothingTimeConstant = 0;
      c.createMediaElementSource(e).connect(n); n.connect(c.destination);
      heard.set(e, n);
    }
    return e;
  };
  app.go('file', { name: 'lullaby.m4a' });
  const look = () => {
    const a = document.querySelector('.fv-box audio[src]');
    h.n = heard.get(a);
    if (h.n) document.createElement = make;
    if (h.n && a?.currentTime > 0) {
      const t = new Float32Array(4096); h.n.getFloatTimeDomainData(t);
      // a block that came late to this listener, not to the person: Web Audio
      // hands on the one before it again, bit for bit, which 220 Hz never does
      const x = []; let late = 0;
      for (let k = 0; k < 4096; k += 128) {
        let again = k > 0 && t[k] !== 0;
        for (let i = k; again && i < k + 128; i++) again = t[i] === t[i - 128];
        if (again) late++; else for (let i = k; i < k + 128; i++) x.push(t[i]);
      }
      // what sounds, between silences: a tone is never nought for 32 samples
      const parts = []; let from = 0, gap = false;
      for (let i = 0, none = 0; i <= x.length; i++) {
        if (i < x.length && x[i] === 0) { none++; continue; }
        if (none >= 32) { gap = true; parts.push(x.slice(from, i - none)); from = i; }
        none = 0;
        if (i === x.length) parts.push(x.slice(from, i));
      }
      if (gap) { h.silent++; if (a.currentTime > 4) h.gaps.push(a.currentTime.toFixed(2)); }
      for (const y of parts) {
      // cut off by a silence, a few periods tell the tone; fewer do not
      if (y.length < 1024) continue;
      // the 220 Hz that fits best, and what is left without it
      let ss = 0, cc = 0, sc = 0, xs = 0, xc = 0, all = 0;
      const w = 2 * Math.PI * 220 / h.c.sampleRate;
      y.forEach((v, i) => { const p = Math.sin(w * i), q = Math.cos(w * i); ss += p * p; cc += q * q; sc += p * q; xs += v * p; xc += v * q; all += v * v; });
      const d = ss * cc - sc * sc, p = (xs * cc - xc * sc) / d, q = (xc * ss - xs * sc) / d;
      const loud = Math.hypot(p, q), beside = Math.sqrt(Math.max(0, all - p * xs - q * xc) / y.length);
      h.late = Math.max(h.late ?? 0, late);
      if (loud > 0.01 && beside < loud / 20) { h.right++; h.first ??= a.currentTime; h.most = Math.max(h.most ?? 0, beside / loud); }
      // an edge as it begins is none
      else if (a.currentTime > h.first + 0.1) h.wrong.push(`220 Hz at ${loud.toFixed(4)} and ${beside.toFixed(4)} beside it at ${a.currentTime.toFixed(2)} s`);
      }
    }
    if (!(a?.currentTime > 6)) setTimeout(look, 40);
  };
  look();
})"#;
const FILE_HEARD: &str = r#"=(() => {
  const a = document.querySelector('.fv-box audio'), h = window.__heard;
  if (a?.currentTime > 6 && h.first < 4 && h.late < 2 && !h.wrong.length && !h.gaps.length) { window.__note = `heard from ${h.first.toFixed(2)} s, silent in ${h.silent} looks, right ${h.right} times, at most ${(100 * h.most).toFixed(1)} % beside it, ${h.late} block late`; return true; }
  throw new Error(a ? `heard from ${h.first} s, right ${h.right} times, wrong ${h.wrong.length}: ${h.wrong.slice(0, 3).join('; ')}; silent ${h.silent} times, after 4 s at ${h.gaps.slice(0, 3).join()}; ${h.late} blocks late; error ${a.error?.code}, paused ${a.paused}, ready ${a.readyState}, at ${a.currentTime} of ${a.duration}, ${h.c?.state}` : `shows ${document.querySelector('.fv-stage')?.textContent}`);
})()"#;

// the same sound with nobody listening in: it starts at once, at its
// beginning, and keeps time for three seconds
const FILE_SOUND_TIME: &str = r#"window.__heard.c.close(); window.__sound = {};
import('./app.js').then((app) => {
  app.go('files');
  setTimeout(() => {
    const t = window.__sound, began = performance.now();
    app.go('file', { name: 'lullaby.m4a' });
    const look = () => {
      const a = document.querySelector('.fv-box audio[src]'), now = performance.now();
      if (a?.currentTime > 0) {
        t.wait ??= now - began; t.from ??= [now, a.currentTime];
        t.off = Math.max(t.off ?? 0, Math.abs((now - t.from[0]) / 1000 - (a.currentTime - t.from[1])));
        t.ran = a.currentTime - t.from[1];
      }
      if (!(t.ran > 3) && now - began < 20000) setTimeout(look, 40);
    };
    look();
  }, 300);
})"#;
const FILE_TIMED: &str = r#"=(() => {
  const t = window.__sound, said = `after ${Math.round(t?.wait)} ms, from ${t?.from?.[1].toFixed(2)} s, at most ${t?.off?.toFixed(2)} s off in ${t?.ran?.toFixed(1)} s`;
  if (t?.ran > 3 && t.wait < 2000 && t.from[1] < 0.5 && t.off < 0.5) { window.__note = said; return true; }
  throw new Error(said);
})()"#;

fn desktop() -> Vec<Step> {
    vec![
        s("Login", "", "c-field#name"),
        s("SecurityKey", "__w.click('.gate .out .link', 'Use a security key')", "c-field#key-pin"),
        s("Recovery", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => __w.click('.gate .out .link', 'Use your recovery key'), 300)", "c-field#recovery"),
        // a new computer shows its code, no username typed
        s("Approve", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => { __w.type('#signin-pin input', '123456'); __w.click('.gate .out .link', 'Show a code for a signed-in device'); }, 300)", ".approve-card canvas"),
        // the other device has an older app: the username typed
        s("ApproveOlder", "__w.click('.gate .approve-card .link', 'no device is waiting')", ".older:not([hidden]) c-field#older-name"),
        s("ApproveCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // or a signed-in device's code is typed here
        s("TypeCode", "__w.click('.gate .out .link', 'Cancel'); setTimeout(() => __w.click('.gate .out .link', 'Type a code from a signed-in device'), 300)", "c-field#device-code"),
        s("TypedCode", "__w.type('#device-code input', 'K7D2-P4X9-M2C8-QRTV'); __w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Continue')", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // a phone starts at scanning, and the camera opens at once
        s("Welcome", "__w.click('.gate .out .link', 'Cancel'); __w.world({ camera: true }).then(() => import('./app.js')).then((a) => a.refresh().then(() => a.go('welcome')))", "=document.querySelector('.gate .card-in c-button button')?.textContent === 'Scan a code from your computer' && !document.querySelector('c-field#name')"),
        s("Scanned", "__w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Scan a code from your computer')", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there'"),
        s("ScannedCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913'"),
        s("Join", "__w.click('.gate .out .link', 'Cancel'); __w.world({ camera: false }).then(() => import('./app.js')).then((a) => a.refresh().then(() => { a.go('login'); setTimeout(() => __w.click('.gate .out .link', 'Join with an invite'), 300); }))", "c-field#invite"),
        s("PickName", "__w.type('#invite input', 'K7D2P-4X9M2-C8QRT'); __w.click('.gate c-button button')", "c-field#new-name"),
        s("RecoveryShow", "__w.type('#new-name input', 'david'); __w.click('.gate c-button button')", "c-codebox code"),
        s("RecoveryCheck", "__w.click('.gate c-button button', \"I've saved it\")", "c-field#group-5"),
        s("RecoveryCheckWrong", "__w.type('#group-2 input', 'FGHJK'); __w.type('#group-5 input', 'AAAAA'); __w.type('#create-pin input', '123456'); __w.click('.gate c-button button', 'Create account')", "=[...document.querySelectorAll('.gate form c-notice')].some((n) => !n.hidden) && document.querySelector('c-field#group-2')"),
        s("PinSix", "__w.type('#create-pin input', '12a34567')", "=document.querySelector('#create-pin input').value === '123456' && document.querySelectorAll('#create-pin .cell').length === 6 && document.querySelectorAll('#create-pin .cell.on').length === 6"),
        s("PinShort", "__w.type('#group-2 input', 'fghjk'); __w.type('#group-5 input', 'yz012'); __w.type('#create-pin input', '12345'); __w.click('.gate c-button button', 'Create account')", "=document.querySelector('c-pin#create-pin') && !document.querySelector('.home-page') && document.querySelectorAll('#create-pin .cell').length === 6 && document.activeElement === document.querySelector('#create-pin input')"),
        s("Home", "__w.type('#group-2 input', 'FGHJK'); __w.type('#group-5 input', 'YZ012'); __w.type('#create-pin input', '123456'); __w.click('.gate c-button button', 'Create account')", ".home-page .apps"),
        // the call by which Android's page fetches a large answer goes through
        // the frame: Tauri answers it, here that nothing waits under the number
        s("HomeLargeAnswer", "window.__large = ''; window.__TAURI__.core.invoke('plugin:__TAURI_CHANNEL__|fetch', null, { headers: { 'Tauri-Channel-Id': '999999' } }).catch((e) => { window.__large = String(e); })", "=(window.__note = window.__large || 'no answer', window.__large === 'data not found')"),
        // every app's tile a colour of its own: no two within a clear distance
        s("HomeEvenRows", "", "=(() => { const rows = {}; for (const t of document.querySelectorAll('.home-page .app')) rows[t.offsetTop] = (rows[t.offsetTop] ?? 0) + 1; const n = Object.values(rows); window.__note = `rows of ${n.join(', ')}`; return n.length === 1 || (n[n.length - 1] > 1 && n[0] - n[n.length - 1] < n.length); })()"),
        s("HomeTileColours", "", "=(() => { const c = [...document.querySelectorAll('.home-page .tile')].map((t) => getComputedStyle(t).backgroundColor.match(/\\d+/g).slice(0, 3).map(Number)); window.__note = `${c.length} tiles`; return c.length >= 4 && c.every((a, i) => c.every((b, j) => i === j || Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]) > 40)); })()"),
        // the guides, from the menu: there at once, searched, a link followed, and back
        s("Docs", "window.__docs = -1; window.__at = document.querySelector('c-header').opt('service', ''); const t = performance.now(); new MutationObserver((_, o) => { if (document.querySelector('.doc-page h1')) { window.__docs = performance.now() - t; o.disconnect(); } }).observe(document.getElementById('view'), { childList: true, subtree: true }); __w.menu('Docs')", "=(window.__note = `the first page in ${Math.round(window.__docs)} ms`) && window.__docs >= 0 && document.querySelectorAll('.doc-list .leaf').length >= 3 && document.querySelector('.doc-list .leaf.on')"),
        // the page has the window's whole width: the sidebar, the text and its headings
        s("DocsWidth", "", "=(() => { const r = (q) => document.querySelector(q).getBoundingClientRect(); const side = r('.doc-side'), text = r('.doc-page'), heads = r('.doc-heads'); window.__note = `sidebar ${Math.round(side.width)}, text ${Math.round(text.width)}, headings ${Math.round(heads.width)}`; return side.left === 0 && text.left - side.right < 48 && text.width >= 640 && heads.left - text.right < 48 && innerWidth - heads.right < 48 && document.querySelectorAll('.doc-heads a').length === document.querySelectorAll('.doc-page .md :is(h2, h3)').length; })()"),
        // folders open and close by a press and by the arrow keys
        s("DocsFolders", "__w.click('.doc-list .leaf .name', 'Apps'); { const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); document.querySelector('.leaf[data-path=\"Apps/Files\"]').focus(); key('ArrowRight'); key('ArrowRight'); window.__in = document.activeElement.dataset.path; key('ArrowLeft'); window.__out = document.activeElement.dataset.path; } __w.click('.doc-list .leaf .name', 'Start here')", "=window.__in === 'apps/files/index' && window.__out === 'Apps/Files' && document.querySelector('.leaf[data-path=\"Apps/Files\"]').ariaExpanded === 'true' && document.querySelector('.leaf[data-path=\"Start here\"]').ariaExpanded === 'false'"),
        s("DocsSearch", "__w.type('.doc-side input', 'recovery key')", "=(() => { const all = [...document.querySelectorAll('.doc-found')]; return all.length > 2 && new Set(all.map((r) => r.dataset.page)).size === all.length && all.every((r) => { const t = r.querySelector('.title'), x = r.querySelector('.text'); return t.scrollWidth <= t.clientWidth && x.getBoundingClientRect().height <= 2 * parseFloat(getComputedStyle(x).lineHeight) + 1 && r.querySelector('mark'); }) && all[0].querySelector('.place').textContent === 'Start here'; })()"),
        // a guide found, a link on it, and back to it
        s("DocsSearchOpen", "__w.click('.doc-found')", "=document.querySelector('.doc-page h1')?.textContent === document.querySelector('.doc-found.on .title')?.textContent && document.querySelector('.doc-page h1').textContent === 'Your recovery key'"),
        s("DocsSearchLink", "__w.click('.doc-link', 'Sign in on another device')", "=document.querySelector('.doc-page h1')?.textContent === 'Sign in on another device'"),
        s("DocsSearchBack", "__w.click('.doc-side c-button button')", "=document.querySelector('.doc-page h1')?.textContent === 'Your recovery key' && document.querySelector('.doc-found.on')"),
        // Down, Up and Enter from the box
        s("DocsSearchKeys", "{ const i = document.querySelector('.doc-side input'); i.focus(); const key = (k) => i.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); __w.type('.doc-side input', 'recovery key'); key('ArrowDown'); key('ArrowDown'); key('ArrowDown'); key('ArrowUp'); window.__second = document.querySelectorAll('.doc-found')[1].dataset.page; key('Enter'); }", "=document.querySelector('.doc-found.at')?.dataset.page === window.__second && document.querySelector('.doc-found.on')?.dataset.page === window.__second && document.activeElement === document.querySelector('.doc-side input')"),
        s("DocsLink", "__w.type('.doc-side input', ''); __w.click('.doc-list .leaf .name', 'Install the app'); __w.click('.doc-link', 'Sign in on another device')", "=document.querySelector('.doc-page h1')?.textContent === 'Sign in on another device' && document.querySelector('.doc-list .leaf.on')?.dataset.path === 'start-here/add-a-device'"),
        s("DocsBack", "__w.click('.doc-side c-button button'); setTimeout(() => __w.click('.doc-side c-button button'), 100); setTimeout(() => __w.click('.doc-side c-button button'), 200); setTimeout(() => __w.click('.doc-side c-button button'), 300); setTimeout(() => __w.click('.doc-side c-button button'), 400)", "=!document.querySelector('.docs-page') && document.querySelector('c-header')"),
        // opened again, the folders are as they were left
        s("DocsRemembers", "__w.menu('Docs')", "=document.querySelector('.leaf[data-path=\"Apps/Files\"]')?.ariaExpanded === 'true' && document.querySelector('.leaf[data-path=\"Apps/Photos\"]')?.ariaExpanded === 'false'"),
        s("DocsLeft", "__w.click('.doc-side c-button button')", "=!document.querySelector('.docs-page') && document.querySelector('.home-page .apps')"),
        s("Mail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        // all mail kept on this device, and let go of
        s("MailKeep", "document.querySelector('.folders c-keep button').click()", "=document.querySelector('.folders c-keep.kept')?.textContent.startsWith('Downloaded')"),
        s("MailLetGo", "document.querySelector('.folders c-keep button').click()", "=document.querySelector('.folders c-keep')?.textContent.startsWith('Download') && !document.querySelector('.folders c-keep.kept')"),
        s("MailRead", "{ const r = document.querySelector('.mail .msg'); r.dataset.kept = '1'; r.click() }", "=document.querySelector('.reader .text-body') && document.querySelector('.mail .msg[data-kept].on:not(.unread)')"),
        // a PDF that came with it, over the mail in the viewer every app has; leaving Mail lets go of it
        s("MailPdf", "{ const b = [...document.querySelectorAll('.file-chip')].find((c) => c.textContent.includes('lease.pdf')).querySelector('c-button button'); b.click(); b.click(); }", "=document.querySelectorAll('.file-over').length === 1 && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.fv-bar .name')?.textContent === 'lease.pdf' && document.querySelector('.fv-bar .count').textContent === '2 of 5' && (window.__note = [...document.querySelectorAll('.pdfv-tools button')].filter((b) => b.offsetWidth && b.ariaLabel).map((b) => b.ariaLabel).join()) === 'Contents,Comments,Zoom out,Zoom in,Print,More'"),
        // what is read in a mail can stand side by side too, and nothing under More changes it
        s("MailPdfTwo", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__two = null; const more = async () => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); await wait(200); return [...document.querySelectorAll('.c-menu button')].map((b) => b.textContent.trim()).join('|'); }, p = document.querySelector('.pdfv-pages'); const seen = [await more()]; __w.click('.c-menu button', 'Two pages side by side'); await wait(400); seen.push(p.dataset.two, p.children[0].offsetTop === p.children[1].offsetTop); await more(); __w.click('.c-menu button', 'Two pages side by side'); await wait(400); seen.push(p.dataset.two); window.__two = seen; window.__note = JSON.stringify(seen); })()", "=window.__two && window.__two[0].startsWith('Two pages side by side|Small pages at the side|Full screen') && window.__two[0].split('|').length === 3 && window.__two.slice(1).join() === 'pair,true,'"),
        s("MailPdfLeft", "window.__pdf = Number(new URL(document.querySelector('.pdfv-tile').src).pathname.split('/')[1]); __w.click('c-header .home'); setTimeout(() => { const i = window.__TAURI__.core.invoke; i('pdf', { action: { do: 'info', session: window.__pdf } }).then(() => { window.__let = 'still open'; }, () => { window.__let = 'closed'; }); __w.click('.home-page .app', 'Mail'); }, 600)", "=window.__pdf > 0 && window.__let === 'closed' && !document.querySelector('.pdfv') && document.querySelector('.mail .msg')"),
        s("MailHtml", "__w.click('.mail .msg', 'Your order has shipped')", ".html-body iframe#mail-html"),
        s("MailLink", "__w.click('.mail .msg', 'Box is plugged in'); setTimeout(() => __w.click('.text-body .link'), 600)", ".ask-open"),
        s("MailWords", "", "=document.querySelector('.mail .msg .start')?.checkVisibility() && document.querySelector('.mail .msg .start').textContent.startsWith('Here are the ones from the lake')"),
        // a conversation: one row with its number, the earlier message above
        still("MailConversation", "__w.click('.mail .msg', 'Box is plugged in')", "=[...document.querySelectorAll('.mail .msg .many')].map((n) => n.textContent).join() === '2' && document.querySelector('.turn-head')?.textContent.includes('Did the box arrive?')", "MailLink opened it: a click on the open message keeps it"),
        // answered under it, with its text quoted, and sent: the message stays
        s("MailReply", "__w.click('.cmdbar .cmd', 'Reply')", "=document.querySelector('.reader .reply textarea')?.checkVisibility() && document.querySelector('.reader .text-body')?.checkVisibility()"),
        s("MailQuote", "__w.click('.reply button', 'Quote')", "=((t) => t.includes('sam wrote:') && t.includes('> It') && t.includes('in the closet now'))(document.querySelector('.reply textarea')?.value ?? '')"),
        s("MailReplySent", "__w.click('.reply .send button')", "=!document.querySelector('.reply') && document.querySelector('.reader .text-body') && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.trim().startsWith('Sent'))"),
        // its other files in the same viewer, one after the other, each with its Save; Back is to the message
        s("MailPicture", "__w.click('.mail .msg', 'Photos from the weekend'); setTimeout(() => __w.click('.file-chip button', 'View'), 600)", "=document.querySelector('.file-over c-preview')?.dataset.state === 'done' && document.querySelector('.fv-stage').dataset.kind === 'picture' && document.querySelector('.fv-bar [aria-label=Save]').offsetWidth > 0"),
        s("MailSheet", "document.querySelector('.fv-bar .next button').click(); setTimeout(() => document.querySelector('.fv-bar .next button').click(), 700)", "=document.querySelector('.file-over c-preview')?.dataset.state === 'done' && document.querySelector('.pv-sheet .over')?.textContent.includes('$1,250.00')"),
        s("MailDocument", "document.querySelector('.fv-bar .next button').click()", "=document.querySelector('.file-over c-preview')?.dataset.state === 'done' && document.querySelector('.fv-stage').dataset.kind === 'document' && document.querySelector('.file-over').textContent.includes('Annual report')"),
        s("MailCode", "document.querySelector('.fv-bar .next button').click()", "=document.querySelector('.file-over c-code')?.textContent.includes('import shutil') && document.querySelector('.fv-bar .next button').disabled"),
        s("MailFileShut", "document.querySelector('.fv-bar [aria-label=Back]').click()", "=!document.querySelector('.fv') && document.querySelector('.reader h2')?.textContent.includes('Photos')"),
        // J, and ? for the list of keys
        s("MailKeyNext", "document.activeElement?.blur(); window.__key = (key) => document.body.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); window.__key('j')", "=document.querySelector('.mail .msg.on')?.textContent.includes('Your order has shipped')"),
        s("MailKeys", "window.__key('?')", ".mail-keys dd"),
        // two labelled at once: the first, opened, has the label
        s("MailLabelTwo", "window.__done = false; window.__key('Escape'); setTimeout(() => { [...document.querySelectorAll('.mail .msg .pick')].slice(0, 2).forEach((p) => p.click()); setTimeout(() => { __w.click('.pick-bar button[aria-label=Label]'); setTimeout(() => { __w.click('.c-menu button', 'boxes'); setTimeout(() => { __w.click('.pick-bar button[aria-label=\"Clear selection\"]'); __w.click('.mail .msg', 'Photos from the weekend'); window.__done = true; }, 500) }, 400) }, 400) }, 400)", "=window.__done && document.querySelector('.reader h2')?.textContent.includes('Photos') && [...document.querySelectorAll('.reader .tags > *')].some((t) => t.textContent.trim() === 'boxes')"),
        // two picked, archived as one, and back by Undo
        s("MailPicked", "[...document.querySelectorAll('.mail .msg .pick')].slice(0, 2).forEach((p) => p.click())", "=document.querySelector('.pick-bar')?.checkVisibility() && document.querySelectorAll('.msg.picked').length === 2"),
        s("MailArchived", "window.__n = document.querySelectorAll('.mail .msg').length; __w.click('.pick-bar button[aria-label=Archive]')", "=document.querySelectorAll('.mail .msg').length === window.__n - 2 && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('2 archived'))"),
        s("MailArchiveUndo", "__w.click('.c-toast:last-child button', 'Undo')", "=document.querySelectorAll('.mail .msg').length === window.__n"),
        s("MailCompose", "__w.click('.cmdbar .new button')", ".compose textarea"),
        // typed, left for Home, and Mail brings it back where it was
        s("MailDraftKept", "{ const t = document.querySelector('.compose textarea'); t.value = 'half a sentence'; t.dispatchEvent(new Event('input')); setTimeout(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Mail'), 500) }, 600) }", "=document.querySelector('.compose textarea')?.value === 'half a sentence'"),
        s("MailDrafts", "__w.click('.compose-bar button', 'Close'); setTimeout(() => __w.click('.folder', 'Drafts'), 600)", ".mail .msg.draft"),
        // discarded, and taken back
        s("MailDraftUndo", "__w.click('.mail .msg.draft'); setTimeout(() => { __w.click('.compose-bar button', 'Discard'); setTimeout(() => __w.click('.c-toast:last-child button', 'Undo'), 600) }, 600)", "=document.querySelector('.compose textarea')?.value === 'half a sentence'"),
        s("MailAddresses", "setTimeout(() => { __w.click('.compose-bar button', 'Discard'); setTimeout(() => { __w.click('.folder', 'Inbox'); setTimeout(() => __w.click('.folder.manage'), 300) }, 600) }, 600)", ".addresses .addr-row"),
        // Photos (photos.md, Browsing): David's targets, as failing checks
        s("Photos", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 300)", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0"),
        s("PhotosFirstPaint", "", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms (opened at ${Math.round(window.__photos.opened)}, ${window.__photos.asked} tiles asked, read ahead at ${Math.round(window.__photos.ahead)}, longest frame gap ${Math.round(window.__photos.gap)})`) && window.__photos.first < 100"),
        // the grid uses the whole window: its scroll bar at the window's
        // right edge and bottom, the photos inside it, clear of the bar
        s("PhotosEdge", "", "=(() => { const sc = document.querySelector('.ph-scroll'); const r = sc.getBoundingClientRect(); const tiles = [...sc.querySelectorAll('.ph-tile')].map((t) => t.getBoundingClientRect().right); const right = Math.max(...tiles); window.__note = `scroller ${Math.round(r.left)}-${Math.round(r.right)} of ${innerWidth}, bottom ${Math.round(r.bottom)} of ${innerHeight}, photos end at ${Math.round(right)}`; return r.right >= innerWidth - 1 && r.bottom >= innerHeight - 1 && right <= r.right - 12 && document.querySelector('#view').scrollHeight <= document.querySelector('#view').clientHeight; })()"),
        // camera raw files show their own pictures, never a marked tile
        s("PhotosRaw", "", "=(() => { const sc = document.querySelector('.ph-scroll'); const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); const i = parseInt(t.dataset.id.slice(32), 16); return r.bottom > v.top && r.top < v.bottom && i % 41 === 7 && i % 37 !== 5; }); const drawn = on.filter((t) => !t.classList.contains('none') && (t.querySelector('canvas')?.width ?? t.querySelector('img')?.naturalWidth) > 0); window.__note = `${on.length} raw files on screen, ${drawn.length} with their own picture`; return on.length > 0 && drawn.length === on.length; })()"),
        // a fling at 50 photos a second for two seconds: no tile on screen
        // without its picture, and drawing never takes a frame
        s("PhotosFling", "(() => { window.__flung = false; window.__photos.blank = 0; window.__photos.drawMax = 0; const sc = document.querySelector('.ph-scroll'); const per = 50 / (sc.querySelectorAll('.ph-row')[0].children.length || 6) * sc.querySelector('.ph-tile').offsetHeight; const t0 = performance.now(); const step = () => { const t = performance.now() - t0; sc.scrollTop = t * per / 1000; if (t < 2000) requestAnimationFrame(step); else window.__flung = true; }; requestAnimationFrame(step); })()", "=(window.__note = `${window.__photos.blank} blank, longest draw ${window.__photos.drawMax.toFixed(1)} ms`) && window.__flung && window.__photos.blank === 0 && window.__photos.drawMax < 16"),
        // a long scroll through thousands of photos, judged on what the
        // grid did, the same on every machine (SCROLL_LOAD_OK)
        s("PhotosScrollLoad", SCROLL_LOAD, SCROLL_LOAD_OK),
        // each tile's canvas in memory, never on the GPU: those draw nothing
        // once the grid is shown again after the viewer (photos.js, cropOf).
        // This step sees the canvas's kind alone, not what is painted: on
        // Xvfb's software GL both kinds paint. That every tile is painted
        // after the viewer shows only on a GPU, looked at by hand (2026-12-24)
        s("PhotosTilesInMemory", "", "=(() => { const all = [...document.querySelectorAll('.ph-tile canvas')]; const gpu = all.filter((c) => c.getContext('2d')?.getContextAttributes?.().willReadFrequently !== true).length; window.__note = `${all.length} tiles, ${gpu} drawn on the GPU`; return all.length > 8 && gpu === 0; })()"),
        s("PhotosLateMonth", LATE_MONTH, "=(() => { const x = window.__late; if (!x) return false; window.__note = `${x.tiles} tiles on screen, ${x.before} without a picture before the late answer, ${x.after} after`; return x.tiles > 8 && x.before === 0 && x.after === 0; })()"),
        // a plain click on the photo on screen farthest from its middle, the
        // last the grid gets ready: no hover, as on a phone. Its picture was
        // decoded before the tap (`had`), and the tap comes once the grid has
        // made ready what it shows (asked since it last moved or changed
        // size, nothing left to decode). The layout checks between steps
        // resize the window, and the grid readied nothing after a resize:
        // every open was cold, 11-49 ms by what the device had fitted (58
        // once on CI, 2026-12-20)
        s("PhotoOpen", "(async () => { window.__gridReady = false; for (let i = 0; i < 2000; i++) { const p = window.__photos; if (p.aheadAt > p.scrolledAt && p.aheadAt > p.resizedAt && p.readying() === 0) { window.__gridReady = true; break; } await new Promise((done) => setTimeout(done, 10)); } const sc = document.querySelector('.ph-scroll').getBoundingClientRect(); const mx = (sc.left + sc.right) / 2, my = (sc.top + sc.bottom) / 2; const seen = [...document.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.top >= sc.top && r.bottom <= sc.bottom; }); const far = (t) => { const r = t.getBoundingClientRect(); return Math.hypot((r.left + r.right) / 2 - mx, (r.top + r.bottom) / 2 - my); }; seen.sort((a, b) => far(b) - far(a))[0].click(); })()", "=(window.__note = `open ${Math.round(window.__photoShown)} ms (${JSON.stringify(window.__photoPhases ?? {})})${window.__gridReady ? '' : ', the grid never got ready'}`) && window.__gridReady && window.__photoPhases?.had === 'decoded' && window.__photoShown >= 0 && window.__photoShown < 50 && document.querySelector('.ph-stage img') && document.querySelector('.ph-info .ph-fact')"),
        // the arrows come as the pointer moves, and go on to the next photo
        s("PhotoArrows", "(async () => { window.__arrows = -1; const m = await import('./app.js'); m.go('photo', { view: 'timeline', month: 202512, id: (202512).toString(16).padStart(32, '0') + (20).toString(16).padStart(32, '0') }); while (document.querySelectorAll('.ph-step:not([hidden])').length < 2 || !document.querySelector('.ph-stage img')) await new Promise((done) => setTimeout(done, 10)); const rest = document.querySelectorAll('.ph-left.awake').length; document.querySelector('.ph-stage').dispatchEvent(new PointerEvent('pointermove', { pointerType: 'mouse', bubbles: true })); window.__arrows = document.querySelectorAll('.ph-left.awake .ph-step').length - rest; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true })); })()", "=window.__arrows === 2 && document.querySelector('.ph-stage img') && document.querySelector('.ph-info .ph-fact')"),
        // zoomed where it was double-clicked: the original's own pixels, one
        // for one, in pieces, none larger than one; 0 fits it again
        s("PhotoZoom", "(async () => { window.__zoomed = ''; const b = document.querySelector('.ph-stage').getBoundingClientRect(); document.querySelector('.ph-stage').dispatchEvent(new MouseEvent('dblclick', { clientX: b.left + b.width / 2, clientY: b.top + b.height / 2, bubbles: true })); const pieces = () => [...document.querySelectorAll('.ph-deep img')]; for (let i = 0; i < 500 && !(document.querySelector('.ph-much')?.textContent === '100 %' && pieces().length > 1 && pieces().every((p) => p.naturalWidth > 0)); i++) await new Promise((done) => setTimeout(done, 10)); window.__zoomed = `${document.querySelector('.ph-much')?.textContent}, ${pieces().length > 1 && pieces().every((p) => p.naturalWidth > 0 && p.naturalWidth <= 513) ? 'pieces' : 'no pieces'}, ${((off) => (off < 0.05 ? 'one for one' : `not one for one: ${off.toFixed(3)} of a pixel off`))(Math.max(...pieces().map((p) => { const r = p.getBoundingClientRect(), d = devicePixelRatio, on = (n) => Math.abs(n - Math.round(n)); return Math.max(Math.abs(r.width * d - p.naturalWidth), Math.abs(r.height * d - p.naturalHeight), on(r.left * d), on(r.top * d)); })))}`; document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); })()", "=(window.__note = window.__zoomed) === '100 %, pieces, one for one' && document.querySelector('.ph-much').textContent === 'Fit' && (() => { const p = document.querySelector('.ph-pic').getBoundingClientRect(), t = document.querySelector('.ph-stage').getBoundingClientRect(); return p.width <= t.width + 1 && p.height <= t.height + 1; })()"),
        // all the way in by Ctrl and the wheel, then dragged across: the
        // window holds the pieces in sight and no more, and never stands still
        s("PhotoZoomFar", "(async () => { window.__far = null; const st = document.querySelector('.ph-stage'), r = st.getBoundingClientRect(), at = { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true, cancelable: true }, much = () => parseInt(document.querySelector('.ph-much').textContent.replace(/\\D/g, '')) || 0, frame = () => new Promise(requestAnimationFrame), pieces = () => [...document.querySelectorAll('.ph-deep img')]; let last = performance.now(), gap = 0, most = 0; const beat = async () => { await frame(); const n = performance.now(); gap = Math.max(gap, n - last); last = n; most = Math.max(most, pieces().length); }; for (let i = 0; i < 200 && much() < 400; i++) { st.dispatchEvent(new WheelEvent('wheel', { ...at, deltaY: -20, ctrlKey: true })); await beat(); } const far = much(); const touch = (type, x, y) => st.dispatchEvent(new PointerEvent(type, { ...at, clientX: at.clientX + x, clientY: at.clientY + y, pointerId: 1, pointerType: 'mouse', button: 0 })); for (let k = 0; k < 6; k++) { touch('pointerdown', 300, 0); for (let i = 1; i <= 30; i++) { touch('pointermove', 300 - 20 * i, 0); await beat(); } touch('pointerup', -300, 0); } for (let i = 0; i < 500 && !(pieces().length && pieces().every((p) => p.naturalWidth > 0)); i++) await beat(); window.__far = { far, most, gap: Math.round(gap), sharp: pieces().length > 0 && pieces().every((p) => p.naturalWidth > 0 && p.naturalWidth <= 513), still: document.querySelector('.ph-stage').classList.contains('zoomed') }; document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); })()", "=(window.__note = JSON.stringify(window.__far)) && window.__far?.far >= 400 && window.__far.sharp && window.__far.still && window.__far.most <= 40 && window.__far.gap < 250 && !document.querySelector('.ph-stage.zoomed')"),
        // left before its original is there: said at once, and again when it is
        s("PhotoZoomLeft", "(async () => { window.__told = null; const { viewer } = await import('./shared/photo/viewer.js'); const told = []; let answer = null; const v = viewer({ actions: [], step() {}, again: async () => null, original: () => new Promise((done) => { answer = done; }), letGo: (id) => told.push(id) }); v.root.style.cssText = 'position: fixed; inset: 0; visibility: hidden'; document.body.append(v.root); const img = new Image(); img.src = document.querySelector('.ph-stage img').src; await img.decode(); v.show('a', img); const r = v.stage.getBoundingClientRect(); v.stage.dispatchEvent(new MouseEvent('dblclick', { clientX: r.left + r.width / 2, clientY: r.top + r.height / 2, bubbles: true })); for (let i = 0; i < 300 && !answer; i++) await new Promise(requestAnimationFrame); v.leave(); const first = told.length; answer?.({ w: 4000, h: 3000, url: () => '' }); await new Promise((done) => setTimeout(done, 50)); v.root.remove(); window.__told = [first, told.length]; })()", "=(window.__note = `said ${window.__told}`) && String(window.__told) === '1,2'"),
        // a touchpad's pinch, as the window gets it (PINCHES): the photo is
        // twice as large, on its bar too, and the page is as it was
        #[cfg(target_os = "linux")]
        s("PhotoPinch", PINCH, PINCHED),
        #[cfg(target_os = "linux")]
        s("PhotoPinchBar", PINCH, PINCHED),
        // the details are under the photo, which fills the window
        s("PhotoDetails", "document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })); window.__fit = !document.querySelector('.ph-stage.zoomed') && document.querySelector('.ph-stage').clientWidth === innerWidth; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'i', bubbles: true }))", "=(() => { const f = document.querySelector('.ph-info .ph-fact')?.getBoundingClientRect(); const says = [...document.querySelectorAll('.ph-info .ph-fact')].map((r) => [...r.children].map((c) => c.textContent).join(': ')).join('; '); window.__note = says; return window.__fit && document.querySelector('.ph-viewer').scrollTop > 8 && f && f.top < innerHeight && ['Lens: NIKKOR Z DX 16-50mm f/3.5-6.3 VR, 35 mm (52 mm on 35 mm film)', 'Exposure: 1/125 s, f/6.3, ISO 400', 'Size: 6048 x 4024, 24 megapixels, 27.4 MB', 'Place: Near New York (40.7100, -74.0000)'].every((t) => says.includes(t)) && !says.includes('program'); })()"),
        // kept on this device from the viewer, and let go of again
        s("PhotoKeep", "document.querySelector('.ph-bar button[aria-label=\"Keep on this device\"]').click()", "=!!document.querySelector('.ph-bar .ph-act.here[aria-label=\"On this device. Stop keeping it\"]')"),
        s("PhotoLetGo", "document.querySelector('.ph-bar .ph-act.here').click()", "=!!document.querySelector('.ph-bar button[aria-label=\"Keep on this device\"]') && !document.querySelector('.ph-bar .ph-act.here')"),
        // a video from the grid: playing from this device's opening seconds
        // at full quality, then a seek past them, to what the network brings
        s("VideoOpen", "__w.click('.ph-act[aria-label=Back]'); setTimeout(() => { const t = [...document.querySelectorAll('.ph-tile')].find((x) => x.querySelector('.ph-dur')); t.scrollIntoView({ block: 'center' }); setTimeout(() => t.click(), 400); }, 600)", "=(window.__note = `video starts ${Math.round(window.__videoStarted)} ms (${JSON.stringify(window.__videoPhases ?? {})}), ${document.querySelector('.ph-stage video')?.videoWidth}x${document.querySelector('.ph-stage video')?.videoHeight}, turned ${document.querySelector('.ph-stage video')?.dataset.turned ?? 'by the window'} ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && ((v) => v.videoHeight > v.videoWidth || ['90', '270'].includes(v.dataset.turned))(document.querySelector('.ph-stage video'))"),
        s("VideoSeek", "(() => { window.__seeked = -1; window.__seekedAt = -1; const v = document.querySelector('.ph-stage video'); if (!v) return; const t = performance.now(); v.addEventListener('seeked', () => { window.__seeked = performance.now() - t; window.__seekedAt = v.currentTime; }, { once: true }); v.currentTime = 6; })()", "=(window.__note = `seek ${Math.round(window.__seeked)} ms, landed at ${window.__seekedAt?.toFixed(2)}`) && window.__seeked >= 0 && Math.abs(window.__seekedAt - 6) < 1"),
        // Music (music.md, The screens): the library drawn from this device
        // in one call (first paint under 100 ms), an album, Play on a song
        // (the player answers under 200 ms), pause, Queue and Lyrics, and
        // Music in Settings with its way back
        s("Music", "window.__music = { first: -1, play: -1, answered: 0, before: -1 }; import('./app.js').then((m) => m.go('music'))", "=document.querySelectorAll('.mu-qt').length >= 2 && document.querySelectorAll('.mu-card').length >= 4 && window.__music.first >= 0"),
        s("MusicFirstPaint", "", "=(window.__note = `first paint ${Math.round(window.__music.first)} ms after ${window.__music.before} answers`) && window.__music.first >= 0 && window.__music.before === 1"),
        s("MusicAlbum", "[...document.querySelectorAll('.mu-qt')].find((b) => b.lastElementChild.textContent === 'Night Ferry').click()", "=document.querySelector('.mu-hero h1')?.textContent === 'Night Ferry' && document.querySelectorAll('.mu-table tbody tr').length === 3 && !document.querySelector('.mu-table tr.now')"),
        // an album kept on this device, and let go of
        s("MusicKeep", "document.querySelector('.mu-actions c-keep button').click()", "=document.querySelector('.mu-actions c-keep.kept')?.textContent.startsWith('Downloaded')"),
        s("MusicLetGo", "document.querySelector('.mu-actions c-keep button').click()", "=document.querySelector('.mu-actions c-keep')?.textContent.startsWith('Download') && !document.querySelector('.mu-actions c-keep.kept')"),
        s("MusicPlay", "document.querySelector('.mu-table tbody tr').click()", "=(window.__note = `play starts ${Math.round(window.__music.play)} ms`) && window.__music.play >= 0 && window.__music.play < 200 && document.querySelector('.mu-table tr.now .n')?.textContent === '1' && document.querySelector('.mu-now > span:last-child b')?.textContent === 'Harbour Lights' && document.querySelector('.mu-ctl.big').getAttribute('aria-label') === 'Pause'"),
        s("MusicPause", "window.__big = document.querySelector('.mu-ctl.big'); window.__big.click(); window.__lbl = window.__big.getAttribute('aria-label')", "=window.__lbl === 'Play' && document.querySelector('.mu-ctl.big').getAttribute('aria-label') === 'Play'"),
        // the white button keeps a dark symbol under the pointer, and the bar leaves it be while the poll runs
        s("MusicPauseUnderPointer", "window.__hov = [...document.styleSheets].flatMap((x) => [...x.cssRules]).find((r) => r.selectorText && r.selectorText.includes('.mu-ctl.big:hover'))", "=window.__hov && window.__hov.style.color !== '' && window.__hov.style.color !== window.__hov.style.backgroundColor && (window.__t ??= performance.now()) && performance.now() - window.__t > 2500 && window.__big.isConnected && window.__big === document.querySelector('.mu-ctl.big')"),
        // a button of the bar held down is the same one when it is let go of, though the bar changed meanwhile
        // the line of the song's place takes a press beside it as well
        s("MusicSeekWide", "", "=[...document.querySelectorAll('.mu-bar .mu-seek')].every((n) => { const r = n.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return [-9, 0, 9].every((d) => document.elementFromPoint(x, y + d) === n); }) && document.querySelectorAll('.mu-bar .mu-seek').length > 0"),
        s("MusicHeldButton", "window.__held = document.querySelector('.mu-bar [aria-label=Next]'); window.__held.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); document.querySelector('.mu-bar [aria-label=Shuffle]').click(); setTimeout(() => { window.__stayed = window.__held.isConnected; window.dispatchEvent(new PointerEvent('pointerup')); }, 700)", "=window.__stayed === true && !window.__held.isConnected && Boolean(document.querySelector('.mu-bar [aria-label=Next]'))"),
        // the seconds are written in place: no node comes or goes in the bar while a song only plays on
        s("MusicSecondsInPlace", "window.__nodes = null; { const p = document.querySelector('.mu-ctl.big'); if (p.ariaLabel === 'Play') p.click(); setTimeout(() => { let n = 0; const see = new MutationObserver((l) => { n += l.length; }); see.observe(document.querySelector('.mu-page'), { childList: true, subtree: true }); setTimeout(() => { see.disconnect(); window.__nodes = n; if (window.__lbl === 'Play') p.isConnected ? p.click() : document.querySelector('.mu-ctl.big').click(); }, 2300); }, 600); }", "=window.__nodes === 0"),
        s("MusicHeldButtonAfter", "{ const b = document.querySelector('.mu-bar [aria-label=Shuffle]'); window.__shuffled = b.ariaPressed; b.click(); }", "=document.querySelector('.mu-ctl.big').getAttribute('aria-label') === window.__lbl && document.querySelector('.mu-bar [aria-label=Shuffle]').ariaPressed !== window.__shuffled"),
        s("MusicQueue", "document.querySelector('.mu-tab [aria-label=Queue]').click()", "=document.querySelectorAll('.mu-panel-over .mu-q').length === 3 && document.querySelector('.mu-panel-over .mu-q.now > span:last-child b')?.textContent === 'Harbour Lights'"),
        s("MusicLyrics", "document.querySelector('.mu-tab [aria-label=Lyrics]').click()", "=[...document.querySelectorAll('.mu-panel-over p')].some((p) => p.textContent === 'We left at dusk')"),
        // Queue and Lyrics close by their own button, a press outside, and Esc
        s("MusicLyricsAgain", "document.querySelector('.mu-tab [aria-label=Lyrics]').click()", "=!document.querySelector('.mu-panel-over')"),
        s("MusicQueueEsc", "document.querySelector('.mu-tab [aria-label=Queue]').click(); window.__open = Boolean(document.querySelector('.mu-panel-over')); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=window.__open === true && !document.querySelector('.mu-panel-over')"),
        // the press that closes the queue does that alone: the song under it does not play
        s("MusicQueueUnder", "import('./app.js').then((m) => m.go('music', { view: { kind: 'songs' } })); setTimeout(() => { const press = (n) => { n.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); n.dispatchEvent(new MouseEvent('click', { bubbles: true, cancelable: true, detail: 1 })); }; const now = () => document.querySelector('.mu-now b').textContent, row = (i) => document.querySelectorAll('.mu-table tbody tr')[i]; press(row(0)); window.__under = [now()]; document.querySelector('.mu-tab [aria-label=Queue]').click(); window.__under.push(Boolean(document.querySelector('.mu-panel-over'))); press(row(1)); window.__under.push(Boolean(document.querySelector('.mu-panel-over')), now() === window.__under[0]); press(row(1)); window.__under.push(now() !== window.__under[0]); import('./app.js').then((m) => m.go('music', { view: { kind: 'album', id: 'a1' } })); setTimeout(() => { document.querySelector('.mu-table tbody tr').click(); window.__under.push(true); }, 500); }, 500)", "=window.__under?.slice(1).join() === 'true,false,true,true,true'"),
        s("MusicQueueOutside", "document.querySelector('.mu-tab [aria-label=Queue]').click(); window.__open = document.querySelector('.mu-panel-over') ? 'queue' : ''; document.querySelector('.mu-main').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))", "=window.__open === 'queue' && !document.querySelector('.mu-panel-over')"),
        s("MusicLyricsOutside", "document.querySelector('.mu-tab [aria-label=Lyrics]').click(); window.__open = document.querySelector('.mu-panel-over') ? 'lyrics' : ''; document.querySelector('.mu-side').dispatchEvent(new PointerEvent('pointerdown', { bubbles: true }))", "=window.__open === 'lyrics' && !document.querySelector('.mu-panel-over')"),
        s("MusicSettings", "__w.menu('Music settings')", "=document.querySelector('.aset[data-app=music] .aset-head h1')?.textContent === 'Music settings' && document.querySelector('.aset-head c-button button')?.textContent.trim() === '← Music' && !!document.querySelector('.aset c-row') && !document.querySelector('.settings') && document.querySelector('.aset').textContent.includes('songs, 3 in Trash') && !document.querySelector('.aset').textContent.includes('days')"),
        s("MusicBack", "__w.click('.aset-head c-button button')", "=document.querySelector('.mu-page') && document.querySelector('.mu-now > span:last-child b')?.textContent === 'Harbour Lights'"),
        // a row's number is a play button (on focus, here), and a pause button on the song that sounds; one press each
        s("MusicRowPlay", "{ const r = document.querySelectorAll('.mu-table tbody tr')[1]; r.focus(); window.__shown = getComputedStyle(r.querySelector('.mu-pc')).display; r.querySelector('.mu-pc').click(); window.__title = document.querySelector('.mu-now > span:last-child b').textContent; window.__row = r; }", "=window.__shown !== 'none' && window.__title === 'Rope and Rail' && window.__row.classList.contains('now') && window.__row.classList.contains('playing') && getComputedStyle(window.__row.querySelector('.mu-pc')).display !== 'none'"),
        s("MusicRowPause", "window.__row.querySelector('.mu-pc').click(); window.__after = window.__row.classList.contains('playing')", "=window.__after === false && window.__row.querySelector('.mu-pc').getAttribute('aria-label').startsWith('Play') && document.querySelector('.mu-ctl.big').getAttribute('aria-label') === 'Play'"),
        // the Internet Archive: pictures of its own, a press that shows at once
        s("MusicArchive", "document.querySelector('.mu-add').click(); [...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === 'Internet Archive…').click()", "=document.querySelector('.mu-podcast input[type=search]')"),
        s("MusicArchiveSearch", "const i = document.querySelector('.mu-podcast input[type=search]'); i.value = 'ferry'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelectorAll('.mu-podcast .mu-card .mu-art img').length === 2"),
        s("MusicArchiveItem", "document.querySelector('.mu-podcast .mu-card').click()", "=document.querySelectorAll('.mu-table tbody tr').length === 3 && document.querySelectorAll('.mu-table .mu-art img').length === 3 && document.querySelector('.mu-hero .mu-art img')?.naturalWidth > 0"),
        s("MusicArchivePlay", "{ window.__row = null; const r = document.querySelectorAll('.mu-table tbody tr')[1]; r.dispatchEvent(new PointerEvent('pointerenter')); r.querySelector('.mu-pc').click(); window.__title = document.querySelector('.mu-now > span:last-child b').textContent; window.__row = r; }", "=window.__title === 'Fog at the pier' && window.__row.classList.contains('playing') && document.querySelector('.mu-now .mu-art img')"),
        // an item its makers gave freely opens as a record: its plus makes a playlist of it
        s("MusicArchiveFree", "import('./app.js').then((m) => m.go('music', { view: { kind: 'archiveitem', id: 'r2' } }))", "=document.querySelector('.mu-record .mu-hero h1')?.textContent === 'Mango Season' && document.querySelectorAll('.mu-table tbody tr').length === 4 && document.querySelector('.mu-actions c-iconbutton, .mu-actions [aria-label=\"Add Mango Season to a playlist\"]')"),
        // search: names from this device at each letter, over the results; Enter takes the one lit, arrows move it, Esc closes
        s("MusicSuggest", "window.__typed = (t) => { const f = document.querySelector('c-header').searchField; f.focus(); f.value = t; f.dispatchEvent(new Event('input', { bubbles: true })); }; window.__key = (k) => document.querySelector('c-header').searchField.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));  import('./app.js').then((m) => m.go('music', { view: { kind: 'home' } })); setTimeout(() => window.__typed('night'), 400)", "=[...document.querySelectorAll('.mu-sug .what b')].map((b) => b.textContent)[0] === 'Night Ferry' && document.querySelector('.mu-sug.on .what b').textContent === 'Night Ferry' && document.querySelector('.mu-results .own .mu-open > b')?.textContent === 'Night Ferry' && document.querySelector('c-header').searchField.getAttribute('aria-expanded') === 'true'"),
        s("MusicSuggestEsc", "window.__open = false; window.__typed('night'); setTimeout(() => { window.__open = Boolean(document.querySelector('.mu-sugs')); window.__key('Escape'); }, 500)", "=window.__open === true && !document.querySelector('.mu-sugs') && document.querySelector('.mu-results') && document.querySelector('c-header').searchField.value === 'night'"),
        s("MusicSuggestArrows", "window.__typed('la'); setTimeout(() => { window.__key('ArrowDown'); window.__lit = document.querySelector('.mu-sug.on')?.id; window.__key('ArrowUp'); }, 500)", "=window.__lit === 'mu-sug-1' && document.querySelector('.mu-sug.on')?.id === 'mu-sug-0'"),
        // Enter at once after the last letter: the list for those letters is the one taken from
        s("MusicSuggestEnter", "window.__typed('nigth'); window.__key('Enter')", "=document.querySelector('.mu-hero h1')?.textContent === 'Night Ferry' && !document.querySelector('.mu-sugs') && document.querySelector('c-header').searchField.value === ''"),
        s("MusicSuggestPlay", "window.__typed('mango'); setTimeout(() => document.querySelector('.mu-sug .mu-ctl').click(), 500)", "=document.querySelector('.mu-now small')?.textContent === 'Tamarind Club' && !document.querySelector('.mu-sugs')"),
        s("MusicSearchAll", "window.__typed('kite'); window.__key('Enter')", "=document.querySelector('.mu-results .records .mu-open > b')?.textContent === 'Rooftop Arithmetic' && !document.querySelector('.mu-results .records.old')"),
        // one's own music alone: the catalogues' records are not there, nor are their names
        s("MusicSearchOwn", "window.__typed('kite'); window.__key('Enter'); [...document.querySelectorAll('.mu-main .mu-scope .mu-chip')].find((b) => b.textContent === 'Your music').click(); setTimeout(() => { window.__typed('mango'); }, 300)", "=document.querySelector('.mu-main .mu-scope .on')?.textContent === 'Your music' && document.querySelector('.mu-results .mu-empty')?.textContent === 'Nothing found for “mango”.' && !document.querySelector('.mu-results .records .mu-card') && !document.querySelector('.mu-sug')"),
        s("MusicSearchOwnFound", "window.__typed('rope')", "=[...document.querySelectorAll('.mu-results .own b')].some((b) => b.textContent === 'Rope and Rail')"),
        s("MusicSearchEverything", "document.querySelector('c-header').searchField.blur(); window.__typed(''); setTimeout(() => { [...document.querySelectorAll('.mu-sugs .mu-chip')].find((b) => b.textContent === 'Everything').click(); setTimeout(() => window.__typed('kite'), 300); }, 500)", "=document.querySelector('.mu-results .records .mu-open > b')?.textContent === 'Rooftop Arithmetic'"),
        // one letter is only for the suggestions: nothing was looked for, so nothing is said to be missing
        s("MusicSearchLetter", "window.__none = false; window.__typed('zzzz'); (function none() { if (!document.querySelector('.mu-results .mu-empty')) return setTimeout(none, 50); window.__none = true; window.__typed('z'); })()", "=window.__none && Boolean(document.querySelector('.mu-results')) && !document.querySelector('.mu-results .mu-empty')"),
        s("MusicSearchNothing", "window.__typed('zzzz'); window.__key('Enter')", "=document.querySelector('.mu-results .mu-empty')?.textContent === 'Nothing found for “zzzz”.'"),
        // before a letter: what was searched for, forgotten one by one or all, and the genres
        s("MusicRecent", "document.querySelector('c-header').searchField.blur(); window.__typed('')", "=[...document.querySelectorAll('.mu-sug .what b')].map((b) => b.textContent).join() === 'zzzz,kite,Mango Season,Night Ferry' && document.querySelectorAll('.mu-sugs .mu-chips:not(.mu-scope) .mu-chip').length === 2 && !document.querySelector('.mu-sug.on')"),
        s("MusicRecentForget", "window.__typed(''); setTimeout(() => document.querySelector('.mu-sug .mu-ctl').click(), 500)", "=[...document.querySelectorAll('.mu-sug .what b')].map((b) => b.textContent).join() === 'kite,Mango Season,Night Ferry'"),
        s("MusicRecentClear", "window.__typed(''); setTimeout(() => document.querySelector('.mu-sughead .mu-link').click(), 500)", "=!document.querySelector('.mu-sug') && document.querySelectorAll('.mu-sugs .mu-chips:not(.mu-scope) .mu-chip').length === 2"),
        s("MusicGenre", "window.__typed(''); setTimeout(() => document.querySelector('.mu-sugs .mu-chips:not(.mu-scope) .mu-chip').click(), 500)", "=document.querySelector('.mu-h1')?.textContent === 'Jazz' && !document.querySelector('.mu-sugs')"),
        // `+`: a playlist or a folder of playlists, never an upload; each change on the page at once
        s("MusicPlus", "window.__pick = (t) => [...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === t).click(); window.__name = (t) => { const f = document.querySelector('.c-popup c-field'); f.value = t; document.querySelector('.c-popup form').requestSubmit(); }; window.__side = () => [...document.querySelectorAll('.mu-items b')].filter((b) => !b.closest('.mu-art')).map((b) => b.textContent).join(); document.querySelector('.mu-chip').click(); document.querySelector('.mu-plus').click()", "=[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join() === 'New playlist,New folder' && document.activeElement.textContent === 'New playlist'"),
        s("MusicPlusEsc", "if (!document.querySelector('.c-menu')) document.querySelector('.mu-plus').click(); window.__open = document.querySelector('.c-menu') ? 'plus' : ''; document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))", "=window.__open === 'plus' && !document.querySelector('.c-menu')"),
        s("MusicNewFolder", "document.querySelector('.mu-plus').click(); window.__pick('New folder'); window.__name('Quiet')", "=window.__side() === 'Quiet,Sunday morning' && !document.querySelector('.c-popup')"),
        s("MusicNewList", "document.querySelector('.mu-folder c-iconbutton').click(); window.__pick('New playlist here'); window.__name('Late trains')", "=document.querySelector('.mu-hero h1')?.textContent === 'Late trains' && window.__side() === 'Quiet,Late trains,Sunday morning' && document.querySelector('.mu-item.in.on b')"),
        s("MusicMoveList", "[...document.querySelectorAll('.mu-item')].find((b) => b.textContent.includes('Sunday morning')).click(); document.querySelector('.mu-actions c-iconbutton').click(); window.__pick('Move to a folder…'); window.__pick('Quiet')", "=document.querySelectorAll('.mu-item.in').length === 2"),
        // a song's own menu, on an album and in a playlist
        s("MusicSongAdd", "document.querySelectorAll('.mu-more')[1].click(); window.__pick('Add to a playlist…'); window.__pick('Late trains')", "=[...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('Added to Late trains')) && [...document.querySelectorAll('.mu-item.in small')].map((b) => b.textContent)[0] === 'Playlist · 1 song'"),
        s("MusicSongTake", "document.querySelectorAll('.mu-more')[0].click(); window.__pick('Remove from this playlist')", "=document.querySelectorAll('.mu-table tbody tr').length === 1 && document.querySelector('.mu-hero .by').textContent === '1 song'"),
        s("MusicFolderShut", "document.querySelector('.mu-folder .mu-item').click()", "=window.__side() === 'Quiet' && document.querySelector('.mu-folder .mu-item').getAttribute('aria-expanded') === 'false'"),
        s("MusicFolderGone", "document.querySelector('.mu-folder c-iconbutton').click(); window.__pick('Remove folder')", "=window.__side() === 'Late trains,Sunday morning'"),
        s("MusicListRename", "document.querySelector('.mu-actions c-iconbutton').click(); window.__pick('Rename…'); window.__name('Sunday')", "=document.querySelector('.mu-hero h1').textContent === 'Sunday'"),
        s("MusicListDelete", "document.querySelector('.mu-actions c-iconbutton').click(); window.__pick('Delete…'); document.querySelector('.c-popup .danger').click()", "=window.__side() === 'Late trains' && document.querySelector('.mu-home')"),
        // a song to Trash from its own menu, and back from there
        s("MusicSongTrash", "import('./app.js').then((m) => m.go('music', { view: { kind: 'album', id: 'a1' } })); setTimeout(() => { document.querySelectorAll('.mu-more')[2].click(); window.__pick('Move to Trash'); window.__rows = document.querySelectorAll('.mu-table tbody tr').length; }, 500)", "=window.__rows === 2 && document.querySelectorAll('.mu-table tbody tr').length === 2 && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('The Fog Rolls In moved to Trash')) && !document.querySelector('.mu-side .mu-trash').hidden"),
        s("MusicTrash", "document.querySelector('.mu-side .mu-trash').click()", "=document.querySelector('.mu-h1')?.textContent === 'Trash' && [...document.querySelectorAll('.mu-gonerow > span:not(.mu-art) b')].map((b) => b.textContent).join() === 'The Fog Rolls In'"),
        // emptied only by a yes to the question: Cancel leaves it as it is
        s("MusicTrashAsk", "document.querySelector('.mu-trashtop c-button button').click(); window.__asked = document.querySelector('.c-popup-text').textContent; [...document.querySelectorAll('.c-popup-foot button')].find((b) => b.textContent === 'Cancel').click(); window.__left = document.querySelectorAll('.mu-gonerow').length; document.querySelector('.mu-trashtop c-button button').click()", "=window.__asked.startsWith('1 song will be deleted for good') && window.__left === 1 && document.querySelector('.c-popup-foot .danger')?.textContent === 'Empty Trash'"),
        s("MusicTrashKeep", "[...document.querySelectorAll('.c-popup-foot button')].find((b) => b.textContent === 'Cancel').click()", "=!document.querySelector('.c-popup') && document.querySelectorAll('.mu-gonerow').length === 1"),
        s("MusicTrashBack", "document.querySelector('.mu-gonerow c-button button').click()", "=document.querySelector('.mu-gone .mu-empty')?.textContent === 'Trash is empty.'"),
        s("MusicTrashGone", "(async () => { const { invoke, go } = await import('./app.js'); await invoke('music', { action: { do: 'remove', track: (await invoke('music', { action: { do: 'open' } })).songs[0].id } }); await go('music', { view: { kind: 'trash' } }); await new Promise((ok) => setTimeout(ok, 500)); window.__had = document.querySelectorAll('.mu-gonerow').length; document.querySelector('.mu-trashtop c-button button').click(); document.querySelector('.c-popup-foot .danger').click(); })()", "=window.__had === 1 && !document.querySelector('.c-popup') && document.querySelector('.mu-gone .mu-empty')?.textContent === 'Trash is empty.' && document.querySelector('.mu-trashtop c-button').hidden"),
        s("MusicTrashEmpty", "import('./app.js').then((m) => m.go('music', { view: { kind: 'album', id: 'a1' } }))", "=document.querySelectorAll('.mu-table tbody tr').length === 3 && document.querySelector('.mu-side .mu-trash').hidden"),
        // a radio from a song's menu, from a record and from Home, and the mix: a queue of the person's own and of records
        s("MusicSongRadio", "document.querySelectorAll('.mu-more')[1].click(); window.__pick('Start radio'); window.__title = document.querySelector('.mu-now > span:last-child b').textContent; setTimeout(() => document.querySelector('.mu-tab [aria-label=Queue]').click(), 400)", "=window.__title === 'Rope and Rail' && [...document.querySelectorAll('.mu-q')].length === 4 && document.querySelector('.mu-q.now b, .mu-q.now span:last-child b')?.closest('.mu-q').textContent.includes('Rope and Rail')"),
        s("MusicRadioJump", "document.querySelectorAll('.mu-q')[2].click()", "=document.querySelector('.mu-now > span:last-child b')?.textContent === 'Small Hours' && document.querySelectorAll('.mu-q').length === 4"),
        s("MusicRecordRadio", "import('./app.js').then((m) => m.go('music', { view: { kind: 'record', source: 'made', id: 'r2' } })); setTimeout(() => [...document.querySelectorAll('.mu-actions .mu-btn')].find((b) => b.textContent === 'Radio').click(), 500)", "=document.querySelector('.mu-now .of')?.textContent === 'Mango Season' && document.querySelectorAll('.mu-table .mu-more').length === 4"),
        s("MusicMix", "document.querySelector('.mu-nav').click(); [...document.querySelectorAll('.mu-home .mu-card')].find((c) => c.textContent.includes('Your mix')).querySelector('.mu-go').click()", "=document.querySelector('.mu-now .of')?.textContent === 'Fence Line' && [...document.querySelectorAll('.mu-home h2')].slice(0, 2).map((h) => h.textContent).join() === 'Keep listening,Popular songs'"),
        s("MusicHomeSong", "window.__song = [...document.querySelectorAll('.mu-home .mu-shelf')].find((x) => x.querySelector('h2').textContent === 'Popular songs').querySelectorAll('.mu-card')[1]; window.__song.querySelector('.mu-open').click()", "=document.querySelector('.mu-now .of')?.textContent === 'Letters to a Lighthouse' && document.querySelector('.mu-now > span:last-child b').textContent === window.__song.querySelector('.mu-open > b').textContent"),
        // a record saved is with one's own albums, on Home and in the search; and no longer once taken away
        s("MusicRecordSave", "import('./app.js').then((m) => m.go('music', { view: { kind: 'record', source: 'made', id: 'r2' } })); setTimeout(() => { [...document.querySelectorAll('.mu-actions .mu-btn')].find((b) => b.textContent === 'Save').click(); [...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Albums').click(); }, 600)", "=document.querySelector('.mu-actions .mu-btn')?.textContent === 'Saved' && window.__side().split(',').includes('Mango Season') && document.querySelector('.mu-record .mu-shelf h2')?.textContent === 'More by Tamarind Club'"),
        s("MusicSavedHome", "document.querySelector('.mu-nav').click()", "=[...document.querySelectorAll('.mu-home h2')].map((h) => h.textContent).includes('Saved')"),
        s("MusicSavedGone", "[...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Mango Season')).click(); setTimeout(() => document.querySelector('.mu-actions .mu-btn').click(), 400)", "=document.querySelector('.mu-actions .mu-btn')?.textContent === 'Save' && !window.__side().split(',').includes('Mango Season')"),
        // an old address with the tab leads to the app's own page, and no app has a tab in Commonty's Settings
        s("MusicOldLink", "import('./app.js').then((m) => m.go('settings', { tab: 'music' }))", "=!!document.querySelector('.aset[data-app=music]')"),
        s("MusicOldBack", "__w.click('.aset-head c-button button')", "=!!document.querySelector('.mu-page')"),
        s("SettingsNoAppTabs", "import('./app.js').then((m) => m.go('settings', { tab: 'account' }))", "=!!document.querySelector('.settings c-sidenav') && ['Movies', 'Music', 'Pages', 'Passwords', 'Dictation'].every((n) => ![...document.querySelectorAll('.settings c-sidenav button')].some((b) => b.textContent.includes(n)))"),
        // Settings remembers the tab it was last on: back on Account, then Home
        s("MusicSettingsReset", "import('./app.js').then((m) => { m.go('settings', { tab: 'account' }); setTimeout(() => m.go('home'), 300); })", "=document.querySelector('.home-page')"),
        // a person's first look: nothing in the library, and Home full of records all the same
        s("MusicFirstLook", "__w.world({ musicEmpty: true }).then(() => import('./app.js')).then((m) => m.go('music', { view: { kind: 'home' } }))", "=[...document.querySelectorAll('.mu-home h2')].map((h) => h.textContent).join() === 'Keep listening,Popular songs,Popular,New,Jazz' && document.querySelectorAll('.mu-card .mu-go').length >= 20 && document.querySelector('.mu-home .mu-art img')?.naturalWidth > 0 && !document.querySelector('.mu-start')"),
        // from the first visit: the mix and radios of what is popular, before anything was played
        s("MusicFirstMix", "window.__cards = [...document.querySelector('.mu-home .mu-shelf').querySelectorAll('.mu-card')].map((c) => c.querySelector('.mu-open > b').textContent)", "=window.__cards[0] === 'Your mix' && window.__cards.length >= 4 && window.__cards.slice(1).every((t) => t.endsWith(' radio')) && document.querySelector('.mu-home .mu-shelf small').textContent === 'From what is popular'"),
        // the same, and what follows up to the end of the records, with letters far wider than ours: a phone's
        // own font may be, and with the buttons a phone always shows. A name gives way and widens no card, a button
        // stays in the window (looked at in every size)
        s("MusicWideLetters", "window.__wide = new CSSStyleSheet(); window.__wide.replaceSync(`:root { --sans: 'DejaVu Sans', Verdana, sans-serif; } * { letter-spacing: .14em !important; } .mu-go, .mu-table .mu-more { opacity: 1 !important; }`); document.adoptedStyleSheets = [...document.adoptedStyleSheets, window.__wide]", "=getComputedStyle(document.querySelector('.mu-home .mu-card b')).letterSpacing !== 'normal' && new Set([...document.querySelectorAll('.mu-home .mu-card.plays')].map((c) => Math.round(c.getBoundingClientRect().width))).size === 1"),
        // a record opens with its songs, plays from the one pressed, and is in the queue by its names
        s("MusicRecord", "document.querySelectorAll('.mu-home .mu-shelf')[2].querySelector('.mu-open').click()", "=document.querySelector('.mu-hero h1')?.textContent === 'Rooftop Arithmetic' && document.querySelectorAll('.mu-table .mu-pc').length === 4"),
        s("MusicRecordPlay", "document.querySelectorAll('.mu-table .mu-pc')[1].click()", "=document.querySelectorAll('.mu-table tbody tr')[1].classList.contains('now') && document.querySelectorAll('.mu-table tr.now').length === 1 && document.querySelector('.mu-now small')?.textContent === 'Kite Assembly' && document.querySelector('.mu-now .mu-art img')?.naturalWidth > 0"),
        s("MusicRecordQueue", "document.querySelector('.mu-tab [aria-label=Queue]').click()", "=document.querySelectorAll('.mu-panel-over .mu-q').length === 4"),
        s("MusicRecordJump", "document.querySelectorAll('.mu-panel-over .mu-q')[3].click()", "=document.querySelectorAll('.mu-table tbody tr')[3].classList.contains('now')"),
        // a card's menu: the whole record after the song that plays
        s("MusicRecordNext", "window.__pick2 = (t) => [...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === t).click(); window.__was = document.querySelectorAll('.mu-panel-over .mu-q').length; document.querySelector('.mu-actions c-iconbutton:last-of-type button').click(); setTimeout(() => window.__pick2('Play next'), 200)", "=document.querySelectorAll('.mu-panel-over .mu-q').length === window.__was + 3 && document.querySelectorAll('.mu-table tbody tr')[3].classList.contains('now')"),
        s("MusicMaker", "document.querySelector('.mu-hero .mu-link').click()", "=document.querySelector('.mu-h1')?.textContent === 'Kite Assembly' && document.querySelectorAll('.mu-main .mu-go').length === 8"),
        s("MusicRowAll", "[...document.querySelectorAll('.mu-nav')][0].click(); setTimeout(() => document.querySelector('.mu-home .mu-link').click(), 100)", "=document.querySelector('.mu-h1')?.textContent === 'Popular' && document.querySelectorAll('.mu-main .mu-go').length === 8"),
        s("MusicRecordEnd", "document.adoptedStyleSheets = document.adoptedStyleSheets.filter((x) => x !== window.__wide); import('./app.js').then((m) => m.go('home'))", "=document.querySelector('.home-page')"),
        // an account with no music of its own: a song of Home plays, goes into a new playlist from the plus beside
        // it, others from a record's rows and the whole record; the playlist plays, loses one, and keeps the rest
        s("MusicFreshPlay", "window.__choose = (t) => { const b = [...document.querySelectorAll('.c-menu button')].find((x) => x.querySelector('.words').textContent === t); if (!b) throw new Error(`no ${t} in the menu`); b.click(); }; import('./app.js').then((m) => m.go('music', { view: { kind: 'home' } })); setTimeout(() => document.querySelectorAll('.mu-home .mu-shelf')[1].querySelector('.mu-go').click(), 500)", "=document.querySelector('.mu-now b').textContent === 'Dusk 2' && document.querySelector('.mu-ctl.big').ariaLabel === 'Pause' && !!document.querySelector('.mu-keep')"),
        // the card of what plays pauses it and goes on with it; what is said for a moment stands over the bar
        s("MusicFreshCard", "(async () => { const go = document.querySelectorAll('.mu-home .mu-shelf')[1].querySelector('.mu-go'), big = () => document.querySelector('.mu-ctl.big').ariaLabel, sees = () => ['.i-play', '.i-pause'].map((q) => getComputedStyle(go.querySelector(q)).display === 'none' ? '' : q).join(''), said = []; said.push(go.ariaLabel, sees(), getComputedStyle(go).opacity); go.click(); said.push(big(), sees()); go.click(); said.push(big()); (await import('./app.js')).toast('Added to Evening'); await new Promise((ok) => setTimeout(ok, 400)); said.push(document.querySelector('.c-toast').getBoundingClientRect().bottom <= document.querySelector('.mu-bar').getBoundingClientRect().top); const other = document.querySelector('.mu-main'), no = new MouseEvent('contextmenu', { bubbles: true, cancelable: true }); other.dispatchEvent(no); said.push(no.defaultPrevented); window.__said = said.join(); document.querySelector('.c-toast button').click(); })()", "=(window.__note = window.__said) === 'Pause Dusk 2,.i-pause,1,Play,.i-play,Pause,true,true'"),
        // a menu is as dark as the page, and its words are light on it
        s("MusicMenuDark", "document.querySelector('.mu-libhead button').click(); const n = document.querySelector('.c-menu'), light = (c) => c.match(/[0-9.]+/g).slice(0, 3).reduce((a, b) => a + Number(b), 0) / 3; window.__menu = [light(getComputedStyle(n).backgroundColor), light(getComputedStyle(n.querySelector('button')).color)]; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))", "=window.__menu[0] < 90 && window.__menu[1] > 200 && !document.querySelector('.c-menu')"),
        s("MusicFreshKeep", "document.querySelector('.mu-keep button').click(); window.__choose('New playlist…')", "=document.querySelector('.c-popup h2, .c-popup .c-popup-title')?.textContent === 'New playlist'"),
        s("MusicFreshKept", "document.querySelector('.c-popup c-field').value = 'Evening'; __w.click('.c-popup c-button button', 'Create')", "=[...document.querySelectorAll('.mu-side .mu-item')].some((b) => b.textContent.includes('Evening') && b.textContent.includes('1 song')) && !document.querySelector('.c-popup')"),
        s("MusicFreshRow", "import('./app.js').then((m) => m.go('music', { view: { kind: 'record', source: 'made', id: 'r2' } })); setTimeout(() => { document.querySelectorAll('.mu-table .mu-more')[1].click(); window.__choose('Add to a playlist…'); window.__choose('Evening'); }, 500)", "=[...document.querySelectorAll('.mu-side .mu-item')].some((b) => b.textContent.includes('2 songs'))"),
        s("MusicFreshRecord", "document.querySelector(`.mu-actions c-iconbutton button[aria-label$='to a playlist']`).click(); window.__choose('Evening')", "=[...document.querySelectorAll('.mu-side .mu-item')].some((b) => b.textContent.includes('6 songs'))"),
        s("MusicFreshList", "[...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Evening')).click()", "=document.querySelectorAll('.mu-table tbody tr').length === 6 && document.querySelector('.mu-table tbody tr').classList.contains('now') && document.querySelector('.mu-table .mu-art img')?.naturalWidth > 0 && document.querySelector('.mu-hero .mu-art img')?.naturalWidth > 0"),
        s("MusicFreshListPlay", "document.querySelectorAll('.mu-table .mu-pc')[2].click()", "=document.querySelectorAll('.mu-table tbody tr')[2].classList.contains('playing') && document.querySelector('.mu-now b').textContent === document.querySelectorAll('.mu-table tbody tr')[2].querySelector('b').textContent && document.querySelector('.mu-lead.by')?.textContent === 'Tamarind Club'"),
        s("MusicFreshTake", "document.querySelectorAll('.mu-table tbody tr')[1].dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true })); window.__menu = [...document.querySelectorAll('.c-menu .words')].map((w) => w.textContent).join(); window.__choose('Remove from this playlist')", "=window.__menu === 'Play next,Add to queue,Start radio,Add to a playlist…,Remove from this playlist' && document.querySelectorAll('.mu-table tbody tr').length === 5 && document.querySelectorAll('.mu-table tbody tr')[1].classList.contains('now')"),
        // off the network the first time: the songs of this computer are what there is
        // Home while it fills: a row has its place before it comes, a press held keeps its card, and the
        // record just played, or rows the catalogue has in another order, are there at the next visit
        s("MusicComing", r#"(async () => { const rest = (ms) => new Promise((r) => setTimeout(r, ms)), app = await import('./app.js'), place = (t) => { const h = [...document.querySelectorAll('.mu-home .mu-shelf h2')].find((x) => x.textContent === t); return h ? Math.round(h.closest('.mu-shelf').getBoundingClientRect().top) : null; }, all = ['Keep listening', 'Popular songs', 'Popular', 'New'], come = async (n) => { await __w.world({ musicComing: n }); window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['music'] } })); await rest(400); return all.map(place); }; app.go('music', { view: { kind: 'songs' } }); await __w.world({ musicComing: 0 }); window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['music'] } })); await rest(400); app.go('music', { view: { kind: 'home' } }); await rest(400); const c = window.__come = { waits: document.querySelectorAll('.mu-home .mu-coming').length, one: await come(1), two: await come(2) }; const card = [...document.querySelectorAll('.mu-home .mu-shelf')].find((x) => x.querySelector('h2').textContent === 'Popular').querySelector('.mu-card'); card.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); c.held = await come(3); window.dispatchEvent(new PointerEvent('pointerup')); await rest(300); c.all = all.map(place); c.same = card.isConnected; c.after = await come(4); c.lately = place('Played lately'); const names = () => [...document.querySelectorAll('.mu-home .mu-card b')].map((b) => b.textContent).join(); c.names = names(); await come(5); c.kept = names() === c.names; app.go('music', { view: { kind: 'songs' } }); await rest(300); app.go('music', { view: { kind: 'home' } }); await rest(400); c.next = place('Played lately') !== null; c.renewed = names() !== c.names; c.left = document.querySelectorAll('.mu-coming').length; await __w.world({ musicComing: 3 }); window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['music'] } })); await rest(300); c.done = true; })()"#,
            "=(() => { const c = window.__come; if (!c?.done) return false; const y = c.all; return c.waits === 4 && c.one[0] === y[0] && c.one[1] === null && c.one[2] === y[2] && c.two[2] === y[2] && c.two[3] === y[3] && c.held[1] === null && c.held[2] === y[2] && y.every((v) => v !== null) && c.same && c.after.join() === y.join() && c.lately === null && c.kept && c.renewed && c.next && c.left === 0; })()"),
        s("MusicEmpty", "__w.world({ musicEmpty: true, musicOffline: true }).then(() => import('./app.js')).then((m) => m.go('music', { view: { kind: 'home' } }))", "=document.querySelector('.mu-start h2')?.textContent === 'Add your music' && !document.querySelector('.mu-card') && !document.querySelector('.mu-panel-over') && document.querySelector('.mu-prog').textContent === '' && document.querySelector('.mu-ctl.big').disabled && document.querySelector('.mu-ask button')?.getAttribute('aria-checked') === 'false'"),
        s("MusicAddMenu", "document.querySelector('.mu-start .mu-play').click()", "=[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent)[0] === 'Add songs…'"),
        s("MusicFirstSongs", "if (!document.querySelector('.c-menu')) document.querySelector('.mu-start .mu-play').click(); document.querySelector('.c-menu button').click()", "=document.querySelectorAll('.mu-qt').length >= 2 && !document.querySelector('.mu-start') && !document.querySelector('.c-menu')"),
        // the frame round a dialog's field stands whole inside what scrolls
        s("MusicImportFrame", "(document.querySelector('.mu-add') ?? document.querySelector('.mu-plus')).click(); setTimeout(() => [...document.querySelectorAll('[role=menuitem]')].find((b) => b.textContent === 'Import a playlist…').click(), 200)", "=(() => { const t = document.querySelector('.mu-modal .mu-paste'); if (!t || document.activeElement !== t) return false; const r = t.getBoundingClientRect(); for (let p = t.parentElement; p; p = p.parentElement) { if (getComputedStyle(p).overflowY === 'visible') continue; const q = p.getBoundingClientRect(); if (r.left - q.left < 4 || q.right - r.right < 4 || r.top - q.top < 4) return false; } return true; })()"),
        s("MusicImportClosed", "document.querySelector('.mu-modal-head button').click()", "=!document.querySelector('.mu-modal')"),
        // A page changes only where something changed: a long playlist, scrolled and playing, while a sync
        // ends, a change comes from another device, a dialog is open, a song is taken out and the next begins.
        // `__steady(doing)`: what of the page was put away meanwhile
        // a playlist of 5,000 songs: only the rows near the window are drawn, at its start, middle and end, each song in its place, and one pressed there is marked
        s("MusicLongList", r#"window.__long = null; (async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), app = await import('./app.js'), told = () => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['music'] } })); await __w.world({ musicMany: 5000 }); told(); await wait(400); app.go('music', { view: { kind: 'playlist', id: 'many' } }); await wait(500); const main = document.querySelector('.mu-main'), rows = () => [...main.querySelectorAll('tbody tr[data-id]')], no = (r) => Number(r.querySelector('.num').textContent), round = []; for (const r of rows()) { if (r.dataset.id === round[0]) break; round.push(r.dataset.id); } const mid = () => { const e = main.getBoundingClientRect(); return document.elementFromPoint(e.left + e.width / 2, e.top + e.height * .6)?.closest('tr[data-id]'); }, look = () => ({ drawn: rows().length, at: mid() ? no(mid()) : 0, right: rows().every((r) => r.dataset.id === round[(no(r) - 1) % round.length]) }), to = async (y) => { main.scrollTop = y; await wait(250); return look(); }; const c = { high: main.scrollHeight, first: look() }; c.middle = await to(main.scrollHeight / 2); const press = mid(); press.click(); await wait(300); c.now = press.isConnected && press.classList.contains('now'); c.last = await to(main.scrollHeight); c.end = no(rows().at(-1)); c.moved = Math.abs(main.scrollHeight - c.high); c.back = await to(0); await __w.world({ musicMany: 0 }); window.__note = JSON.stringify(c); window.__long = c; })()"#,
            "=(() => { const c = window.__long; return c && [c.first, c.middle, c.last, c.back].every((x) => x.right && x.drawn > 20 && x.drawn < 200) && c.first.at < 30 && c.back.at < 30 && Math.abs(c.middle.at - 2500) < 30 && c.now && c.last.at > 4970 && c.end === 5000 && c.moved < 40; })()"),
        s("MusicSteadyOpen", r#"window.__steady = async (doing) => { const page = document.querySelector('.mu-page'), main = page.querySelector('.mu-main'), body = page.querySelector('.mu-body'); main.scrollTop = 900; const top = main.scrollTop, rows = [...main.querySelectorAll('tbody tr')], art = [...body.querySelectorAll('.mu-art')]; let gone = 0; const see = new MutationObserver((l) => { for (const r of l) gone += r.removedNodes.length; }); see.observe(body, { childList: true, subtree: true }); await doing(); await new Promise((r) => setTimeout(r, 1000)); see.disconnect(); window.__kept = { gone, top: main.scrollTop - top, rows: rows.filter((x) => !x.isConnected).length, art: art.filter((x) => !x.isConnected && x.closest('tr')?.isConnected !== false).length }; window.__note = JSON.stringify(window.__kept); }; window.__told = () => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['music'] } })); __w.world({ musicLong: true, musicOffline: false }).then(() => import('./app.js')).then((m) => m.go('music', { view: { kind: 'playlist', id: 'long' } })); setTimeout(() => { [...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Albums').click(); document.querySelectorAll('.mu-table .mu-pc')[4].click(); document.querySelector('.mu-main').scrollTop = 900; }, 800)"#,
          "=document.querySelectorAll('.mu-table tbody tr').length === 60 && document.querySelector('.mu-main').scrollTop === 900 && document.querySelectorAll('.mu-table tr.playing').length >= 1 && [...document.querySelectorAll('.mu-side .mu-item img')].filter((i) => i.naturalWidth > 0).length === 3"),
        // a song added here, then syncs that bring nothing new: nothing is drawn
        s("MusicSteadySync", "window.__kept = null; document.querySelectorAll('.mu-more')[8].click(); window.__pick('Add to a playlist…'); window.__pick('Long evening'); setTimeout(() => window.__steady(async () => { for (let i = 0; i < 3; i++) { window.__told(); await new Promise((r) => setTimeout(r, 200)); } }), 500)",
          "=window.__kept && document.querySelectorAll('.mu-table tbody tr').length === 61 && window.__kept.gone === 0 && window.__kept.top === 0"),
        s("MusicSteadyElsewhere", "window.__kept = null; window.__steady(() => __w.world({ musicElsewhere: 2 }).then(window.__told))",
          "=window.__kept && window.__side().split(',').includes('Mango Season') && window.__kept.gone === 0 && window.__kept.top === 0"),
        s("MusicSteadyDialog", "window.__kept = null; document.querySelector('.mu-actions c-iconbutton').click(); window.__pick('Rename…'); document.querySelector('.c-popup c-field').value = 'Half typed'; window.__steady(() => __w.world({ musicElsewhere: 4 }).then(window.__told))",
          "=window.__kept && window.__side().split(',').includes('Fence Line') && window.__kept.gone === 0 && window.__kept.top === 0 && document.querySelector('.c-popup c-field')?.value === 'Half typed' && document.querySelector('.c-popup').contains(document.activeElement)"),
        // a song taken out: its row goes, the others stay and are counted again
        s("MusicSteadyTake", "document.querySelector('.c-popup-x')?.click(); window.__kept = null; window.__steady(async () => { document.querySelectorAll('.mu-table .mu-more')[12].click(); window.__pick('Remove from this playlist'); })",
          "=window.__kept && document.querySelectorAll('.mu-table tbody tr').length === 60 && window.__kept.rows === 1 && window.__kept.art === 0 && window.__kept.top === 0 && [...document.querySelectorAll('.mu-table .num')].every((n, i) => n.textContent === String(i + 1))"),
        // a row pressed after that plays what it says, not what stood there before
        s("MusicSteadyPlay", "window.__row = document.querySelectorAll('.mu-table tbody tr')[12]; window.__row.click()", "=document.querySelector('.mu-now > span:last-child b').textContent === window.__row.querySelector('.mu-rowtitle > span:last-child b').textContent && window.__row.querySelector('.mu-rowtitle > span:last-child b').textContent === 'Small Hours'"),
        s("MusicSteadyNext", "window.__kept = null; window.__steady(async () => { document.querySelector('.mu-ctls [aria-label=Next]').click(); })", "=window.__kept && document.querySelector('.mu-now > span:last-child b').textContent === 'Late Tram' && window.__kept.gone === 0 && window.__kept.top === 0"),
        // a record's page with its cover, and the sidebar's, while a change comes
        s("MusicSteadyRecord", "window.__kept = null; [...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Rooftop Arithmetic')).click(); setTimeout(() => window.__steady(() => __w.world({ musicElsewhere: 6 }).then(window.__told)), 700)",
          "=window.__kept && window.__side().split(',').includes('Kitchen Radio') && window.__kept.gone === 0 && document.querySelector('.mu-hero .mu-art img')?.naturalWidth > 0"),
        // the next song of the same record: the bar's cover stays
        s("MusicSteadyCover", "document.querySelector('.mu-table .mu-pc').click(); setTimeout(() => { window.__pic = document.querySelector('.mu-now .mu-art img'); document.querySelector('.mu-ctls [aria-label=Next]').click(); }, 700)",
          "=window.__pic && document.querySelectorAll('.mu-table tbody tr')[1].classList.contains('now') && document.querySelector('.mu-now .mu-art img') === window.__pic"),
        // a press in the bar beside the names opens the player over the page; there, a second press and Esc close it
        s("MusicPlayer", "{ window.__at = (q) => { const r = document.querySelector(q).getBoundingClientRect(); return document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2); }; window.__beside = () => { const r = document.querySelector('.mu-up').getBoundingClientRect(); return document.elementFromPoint(r.right - 3, r.top + 6); }; const open = () => document.querySelector('.mu-bar.open') !== null; window.__beside().click(); window.__open = [open()]; window.__beside().click(); window.__open.push(open()); window.__beside().click(); window.__open.push(open()); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); window.__open.push(open()); window.__beside().click() }",
          "=window.__open.join() === 'true,false,true,false' && document.querySelector('.mu-hub .mu-hubcover img')?.getBoundingClientRect().width > 200 && document.querySelector('.mu-body').inert && document.querySelector('.mu-right').getBoundingClientRect().bottom <= innerHeight && document.querySelector('.mu-lead.of').textContent === 'Rooftop Arithmetic'"),
        // what is known of the song, each part with something in it, and the page under it keeps its place
        s("MusicHub", "", "=(() => { const h = document.querySelector('.mu-hub'), parts = [...h.querySelectorAll('.mu-hubpart')], t = (q) => h.querySelector(q)?.textContent; window.__hub = [t('.mu-hubfrom'), t('h1'), t('.mu-lead.by'), t('.mu-lead.of'), ...parts.map((p) => p.firstChild.textContent)].join('|'); return parts.length >= 2 && parts.every((p) => p.lastChild.children.length > 0 && p.firstChild.textContent) && t('.mu-lead.by') === 'Kite Assembly' && t('.mu-lead.of') === 'Rooftop Arithmetic' && parts.some((p) => p.firstChild.textContent === 'More from Rooftop Arithmetic' && p.querySelectorAll('.mu-q').length === 3) && parts.some((p) => p.firstChild.textContent === 'More by Kite Assembly') && !/null|undefined/.test(h.textContent) && h.scrollWidth <= h.clientWidth && getComputedStyle(document.querySelector('.mu-body')).visibility === 'hidden'; })()"),
        // symbols in the order people know, each named and with a tip, none over another; what is on has the dot, repeat one its 1
        s("MusicSymbols", "{ const press = (n) => document.querySelector(`.mu-bar [aria-label^='${n}']`).click(); press('Shuffle'); press('Repeat'); setTimeout(() => press('Repeat'), 500); setTimeout(() => { window.__one = document.querySelector('.mu-ctls .i-repeat-one') !== null; }, 1000) }",
          "=(() => { const b = [...document.querySelectorAll('.mu-ctls button, .mu-right button')], at = b.map((x) => x.getBoundingClientRect()); window.__sym = b.map((x) => x.ariaLabel).join(); return window.__one && window.__sym === 'Shuffle,Previous,Pause,Next,Repeat one,Lyrics,Queue,Where it plays,Mute,Full screen' && b.every((x) => x.matches('.big') || (x.dataset.tip && !x.textContent)) && at.every((r, i) => !i || r.left >= at[i - 1].right - 1) && at.every((r) => r.right <= innerWidth && r.width >= 32) && getComputedStyle(document.querySelector('.mu-order'), '::after').width === '4px' && document.querySelector('.mu-loud c-slider input').getBoundingClientRect().width > 60; })()"),
        s("MusicSymbolsOff", "{ const press = (n) => document.querySelector(`.mu-bar [aria-label^='${n}']`).click(); press('Shuffle'); press('Repeat'); press('Mute'); window.__loud = [document.querySelector('.mu-loud button').ariaLabel, document.querySelector('.mu-loud c-slider').value, localStorage.getItem('commonty.music.volume')].join(); press('Unmute') }", "=window.__loud === 'Unmute,0,0' && document.querySelector('.mu-loud c-slider').value === 100 && !document.querySelector('.mu-order [aria-pressed=true]')"),
        // the names in it lead to their pages, and the player is away then
        s("MusicPlayerMaker", "window.__at('.mu-lead.by').click(); window.__shut = !document.querySelector('.mu-bar.open') && !document.querySelector('.mu-body').inert", "=window.__shut && document.querySelector('.mu-h1')?.textContent === 'Kite Assembly'"),
        s("MusicPlayerRecord", "window.__beside().click(); window.__at('.mu-lead.of').click()", "=!document.querySelector('.mu-bar.open') && document.querySelector('.mu-hero h1')?.textContent === 'Rooftop Arithmetic'"),
        // the same for a song of one's own, from the bar itself: its artist, and its album by the title and "Playing from"; the cover opens the player and closes it
        s("MusicPlayerOwn", "import('./app.js').then((m) => m.go('music', { view: { kind: 'songs' } })); setTimeout(() => { document.querySelector('.mu-table tbody tr').click(); setTimeout(() => { window.__from = document.querySelector('.mu-from-line').textContent; window.__at('.mu-lead.by').click(); }, 300); }, 500)", "=window.__from === 'Playing from Songs' && document.querySelector('.mu-hero .kind')?.textContent === 'Artist' && document.querySelector('.mu-hero h1').textContent === 'The Low Tide Choir' && !document.querySelector('.mu-bar.open')"),
        s("MusicPlayerAlbum", "{ const h = () => document.querySelector('.mu-hero h1')?.textContent, r = window.__led = []; window.__at('.mu-lead.title').click(); r.push(h()); document.querySelector('.mu-actions .mu-play').click(); document.querySelector('.mu-nav').click(); for (const at of [1, 2]) { window.__at('.mu-now .mu-art').click(); r.push(Boolean(document.querySelector('.mu-bar.open'))); } window.__at('.mu-lead.from').click(); r.push(h(), document.querySelector('.mu-from-line').textContent) }", "=window.__led.join() === 'Night Ferry,true,false,Night Ferry,Playing from Night Ferry' && !document.querySelector('.mu-bar.open')"),
        // a song of one's own: the songs that follow, its lyrics with the line sung now, the rest of its album; a press there plays it
        s("MusicHubOwn", "document.querySelector('.mu-actions .mu-play').click(); setTimeout(() => window.__beside().click(), 300)", "=(() => { const p = [...document.querySelectorAll('.mu-hubpart')].map((x) => `${x.firstChild.textContent} ${x.lastChild.children.length > 0}`).join(); return p.startsWith('Next true,Lyrics true,More from Night Ferry true') && document.querySelector('.mu-hubfrom').textContent === 'Playing from Night Ferry' && document.querySelectorAll('.mu-hublyrics p.now').length <= 1; })()"),
        s("MusicHubNext", "window.__title = document.querySelector('.mu-hub h1').textContent; document.querySelector('.mu-hubpart .mu-q').click()", "=document.querySelector('.mu-hub h1').textContent !== window.__title && document.querySelector('.mu-hub h1').textContent === document.querySelector('.mu-now .mu-lead.title').textContent && Boolean(document.querySelector('.mu-bar.open'))"),
        s("MusicHubShut", "document.querySelector('.mu-down button').click()", "=!document.querySelector('.mu-bar.open') && document.querySelector('.mu-hub').hidden && getComputedStyle(document.querySelector('.mu-body')).visibility === 'visible'"),
        // a playlist too, by the name it has now, and still after the player has answered; the mix leads Home
        s("MusicPlayerFrom", "[...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Playlists').click(); [...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Long evening')).click(); document.querySelectorAll('.mu-table .mu-pc')[4].click(); document.querySelector('.mu-nav').click(); setTimeout(() => { window.__from = document.querySelector('.mu-from-line').textContent; window.__at('.mu-lead.from').click(); }, 1100)", "=window.__from === 'Playing from Long evening' && document.querySelector('.mu-hero h1')?.textContent === 'Long evening'"),
        // left of every song a play button that is there without the pointer, then its cover; a playlist
        // and an artist have the cover of their first song that has one, in the sidebar too
        s("MusicRows", "[...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Playlists').click(); [...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Long evening')).click(); window.__left = (row, button, art, title) => { const r = [button, art, title].map((q) => row.querySelector(q)); if (r.includes(null) || !row.checkVisibility()) return false; const [b, a, t] = r.map((x) => x.getBoundingClientRect()); return r[0].checkVisibility({ opacityProperty: true, visibilityProperty: true }) && b.width > 0 && b.right <= a.left && a.right <= t.left; }",
            "=(() => { const rows = [...document.querySelectorAll('.mu-table tbody tr')]; return document.querySelector('.mu-hero h1')?.textContent === 'Long evening' && rows.length === 60 && rows.every((r) => window.__left(r, '.mu-pc', '.mu-art', '.mu-rowtitle > span:last-child')) && rows[3].querySelector('.mu-art img')?.naturalWidth > 0 && document.querySelector('.mu-hero .mu-art img')?.naturalWidth > 0 && [...document.querySelectorAll('.mu-side .mu-item')].find((b) => b.textContent.includes('Long evening')).querySelector('.mu-art img')?.naturalWidth > 0; })()"),
        // the queue as well, and a press on the song that plays there pauses it
        s("MusicQueueRows", "document.querySelectorAll('.mu-table .mu-pc')[3].click(); document.querySelector('.mu-tab [aria-label=Queue]').click(); window.__shows = () => ['.i-play', '.i-pause'].map((q) => document.querySelector(`.mu-q.now ${q}`).checkVisibility()).join(); window.__was = window.__shows(); document.querySelector('.mu-q.now').click()",
            "=(() => { const rows = [...document.querySelectorAll('.mu-panel-over .mu-q')]; return rows.length === 60 && rows.every((r) => window.__left(r, '.mu-qp', '.mu-art', ':scope > span:last-child')) && rows[3].classList.contains('now') && rows[3].querySelector('.mu-art img')?.naturalWidth > 0 && window.__was === 'false,true' && window.__shows() === 'true,false' && document.querySelector('.mu-ctl.big').ariaLabel === 'Play'; })()"),
        // the queue lies over neither the bar nor Monty, and nothing of the page shows through it, at every
        // size the walk looks at; over the open player too, where on a phone it covers the bar
        // the queue by hand: a song next and one last, taken out, moved by the arrows and by its handle; what plays goes on
        s("MusicQueueNext", "document.querySelector('.mu-tab [aria-label=Queue]').click(); window.__names = () => [...document.querySelectorAll('.mu-panel-over .mu-q > span:last-child b')].map((b) => b.textContent); window.__rows = [...document.querySelectorAll('.mu-table tbody tr')].map((r) => r.querySelector('.mu-rowtitle > span:last-child b').textContent); window.__was = document.querySelector('.mu-now .mu-lead.title')?.textContent; const pick = (row, label, then) => { document.querySelectorAll('.mu-table .mu-more')[row].click(); setTimeout(() => { window.__pick(label); setTimeout(then, 300); }, 200); }; pick(40, 'Play next', () => pick(50, 'Add to queue', () => { if (!document.querySelector('.mu-panel-over')) document.querySelector('.mu-tab [aria-label=Queue]').click(); }))",
            "=(() => { const n = window.__names(), at = [...document.querySelectorAll('.mu-panel-over .mu-q')].findIndex((q) => q.classList.contains('now')); return n.length === 62 && at === 3 && n[4] === window.__rows[40] && n[61] === window.__rows[50] && document.querySelector('.mu-now .mu-lead.title').textContent === window.__was; })()"),
        s("MusicQueueMoved", "window.__moves = []; (async () => { const rest = () => new Promise((r) => setTimeout(r, 350)), row = (i) => document.querySelectorAll('.mu-qrow')[i], at = () => [...document.querySelectorAll('.mu-qrow')].findIndex((q) => q.querySelector('.now')); const song = window.__names()[4], kept = row(20); row(4).querySelector('.mu-qmove button').focus(); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true })); await rest(); window.__moves.push(window.__names()[5] === song, document.activeElement.closest('.mu-qrow') === row(5)); const h = row(5).querySelector('.mu-qmove'), to = row(2).getBoundingClientRect(), go = (t, y, on) => on.dispatchEvent(new PointerEvent(t, { bubbles: true, cancelable: true, button: 0, clientX: 5, clientY: y })); go('pointerdown', h.getBoundingClientRect().top + 5, h); go('pointermove', to.top + 4, window); window.__moves.push(document.querySelector('.held') === row(2)); go('pointerup', to.top + 4, window); await rest(); window.__moves.push(window.__names()[2] === song, at() === 4); row(2).querySelector('.mu-qout button').click(); await rest(); window.__moves.push(window.__names().length === 61, window.__names()[2] !== song, at() === 3, row(19) === kept); document.querySelectorAll('.mu-qrow')[60].querySelector('.mu-qout button').click(); await rest(); window.__moves.push(window.__names().length === 60); })()",
            "=(window.__note = window.__moves.join()) && window.__moves.length === 10 && window.__moves.every(Boolean) && document.querySelector('.mu-now .mu-lead.title').textContent === window.__was"),
        // a whole playlist into the queue, by its page's own menu
        s("MusicQueueWhole", "document.querySelector('.mu-actions c-iconbutton[aria-label^=More] button, .mu-actions [aria-label^=More]').click(); setTimeout(() => { window.__pick('Add to queue'); setTimeout(() => { window.__whole = document.querySelectorAll('.mu-panel-over .mu-q').length; document.querySelectorAll('.mu-table .mu-pc')[5].click(); setTimeout(() => document.querySelectorAll('.mu-table .mu-pc')[3].click(), 300); }, 400); }, 200)", "=window.__whole === 120 && document.querySelectorAll('.mu-table tbody tr')[3].classList.contains('now')"),
        // it opens where the music is
        s("MusicQueueOpensHere", "document.querySelectorAll('.mu-table .mu-pc')[44].click(); setTimeout(() => { document.querySelector('.mu-tab [aria-label=Queue]').click(); if (!document.querySelector('.mu-panel-over')) document.querySelector('.mu-tab [aria-label=Queue]').click(); const p = document.querySelector('.mu-panel-over').getBoundingClientRect(), n = document.querySelector('.mu-panel-over .mu-q.now').getBoundingClientRect(); window.__here = n.top >= p.top && n.bottom <= p.bottom && n.top < p.top + 160; document.querySelectorAll('.mu-table .mu-pc')[3].click(); setTimeout(() => { if (!document.querySelector('.mu-panel-over')) document.querySelector('.mu-tab [aria-label=Queue]').click(); }, 300); }, 400)", "=window.__here && document.querySelectorAll('.mu-panel-over .mu-q')[3]?.classList.contains('now')"),
        still("MusicQueueClear", "window.__clear = {}; window.__over = (a, b) => { const x = a.getBoundingClientRect(), y = b.getBoundingClientRect(); return y.width > 0 && Math.min(x.right, y.right) - Math.max(x.left, y.left) > 1 && Math.min(x.bottom, y.bottom) - Math.max(x.top, y.top) > 1; }; { const look = window.__layoutCheck; window.__layoutCheck = (...a) => { const p = document.querySelector('.mu-panel-over'); if (p && window.__clear) window.__clear[innerWidth] = [...[...document.querySelectorAll(innerWidth > 720 ? '.mu-bar, #monty .m-btn' : document.querySelector('.mu-bar.open') ? '.walk-nothing' : '.mu-bar, .mu-tabs')].filter((x) => window.__over(p, x)).map((x) => x.className), ...window.__through(p)].join(); return look(...a); }; } window.__through = (p) => { const r = p.getBoundingClientRect(), found = new Set(); for (let x = r.left + 12; x < r.right - 12; x += 20) for (let y = r.top + 12; y < r.bottom - 12; y += 20) { const e = document.elementFromPoint(x, y); if (e && !p.contains(e) && !e.closest('#monty, .c-tip')) found.add(e.className || e.localName); } return [...found]; }", "=document.querySelectorAll('.mu-panel-over .mu-q').length === 60 && document.querySelector('#monty .m-btn') !== null", "it only starts the measuring at every size: the next step reads it"),
        s("MusicQueueCleared", "window.__was = window.__clear; window.__clear = {}; document.querySelector('.mu-up').click(); if (!document.querySelector('.mu-panel-over')) document.querySelector('.mu-tab [aria-label=Queue]').click()", "=(window.__note = JSON.stringify(window.__was)) && [1440, 1024, 800, 640, 480, 390].every((w) => window.__was[w] === '') && document.querySelector('.mu-bar.open') && document.querySelectorAll('.mu-panel-over .mu-q').length === 60"),
        s("MusicQueueOverPlayer", "window.__was = window.__clear; window.__clear = null; for (let i = 0; i < 2; i++) document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=(window.__note = JSON.stringify(window.__was)) && [1440, 1024, 800, 640, 480, 390].every((w) => window.__was[w] === '') && !document.querySelector('.mu-bar.open') && !document.querySelector('.mu-panel-over')"),
        // a podcast's own picture, and another server's album's: in the sidebar, on its page and in its rows
        s("MusicPodcastCover", "[...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Podcasts').click(); document.querySelector('.mu-side .mu-item').click(); window.__drawn = (...q) => q.every((x) => document.querySelector(`${x} .mu-art img`)?.naturalWidth > 0)",
            "=document.querySelector('.mu-hero h1')?.textContent === 'Field Notes' && document.querySelectorAll('.mu-table tbody tr').length === 2 && window.__drawn('.mu-side .mu-item', '.mu-hero', '.mu-table tbody tr:last-child')"),
        s("MusicServerCover", "[...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Servers').click(); document.querySelector('.mu-side .mu-item').click(); setTimeout(() => { window.__card = window.__drawn('.mu-cards'); document.querySelector('.mu-cards .mu-card').click(); }, 800)",
            "=window.__card && document.querySelector('.mu-hero h1')?.textContent === 'Low Water' && window.__drawn('.mu-hero', '.mu-table tbody tr')"),
        // a server's link goes only by the question's own button: not by Cancel, which has the focus, Esc or a press beside it
        s("MusicServerKept", "(async () => { const rest = () => new Promise((r) => setTimeout(r, 300)), press = (t) => [...document.querySelectorAll('.mu-actions button')].find((b) => b.textContent === t).click(); window.__asked = []; document.querySelector('.mu-side .mu-item').click(); await rest(); for (const no of [() => document.activeElement.click(), () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), () => document.querySelector('.c-veil').dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))]) { press('Remove this server'); await rest(); window.__asked.push(document.querySelector('.c-popup h2')?.textContent, document.activeElement.textContent); no(); await rest(); window.__asked.push(document.querySelector('.c-popup') === null); } window.__done = true; })()",
            "=window.__done && window.__asked.join() === 'Remove Attic?,Cancel,true,Remove Attic?,Cancel,true,Remove Attic?,Cancel,true' && document.querySelector('.mu-hero h1')?.textContent === 'Attic' && document.querySelector('.mu-side .mu-item')?.textContent.includes('Attic')"),
        s("MusicServerRemoved", "window.__gone = false; [...document.querySelectorAll('.mu-actions button')].find((b) => b.textContent === 'Remove this server').click(); __w.click('.c-popup .danger'); setTimeout(() => { window.__gone = !document.querySelector('.c-popup') && document.querySelector('.mu-home') !== null && document.querySelector('.mu-side .mu-item') === null; [...document.querySelectorAll('.mu-side .mu-chip')].find((b) => b.textContent === 'Playlists').click(); }, 500)", "=window.__gone && document.querySelector('.mu-side .mu-item') !== null"),
        // what is about to be pressed is asked for ahead: a card and a song pointed at, an opened record, the next song
        s("MusicAhead", "import('./app.js').then((m) => m.go('music', { view: { kind: 'record', source: 'made', id: 'r2' } })); setTimeout(() => { document.querySelector('.mu-table tbody tr:nth-child(3)').dispatchEvent(new PointerEvent('pointerenter')); document.querySelector('.mu-table tbody tr').click(); }, 600); setTimeout(() => window.__TAURI__.core.invoke('music', { action: { do: 'catalogueWarm', tell: true } }).then((r) => { window.__ahead = r.asked; }), 2600)",
          "=window.__ahead?.includes('next') && window.__ahead.some((a) => /^r2 1/.test(a)) && window.__ahead.some((a) => /^r2 3/.test(a))"),
        // the keys: Space, the arrows and a keyboard's media keys; what is typed stays typed
        s("MusicKeys", "{ window.__key = (k, t) => (t ?? document.body).dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); const big = () => document.querySelector('.mu-ctl.big').ariaLabel, k = window.__key, r = window.__keys = [big()]; k(' '); r.push(big()); k(' '); r.push(big()); const find = document.querySelector('c-header input'); k(' ', find); r.push(big()); k('MediaPlay'); r.push(big()); k('MediaPlay'); r.push(big()); k('ArrowRight'); k('ArrowRight'); k('ArrowLeft'); r.push(document.querySelector('.mu-prog span').textContent); const rows = document.querySelectorAll('.mu-table tbody tr'); rows[0].focus(); k('ArrowDown', rows[0]); r.push(document.activeElement === rows[1]) }",
          "=window.__keys.join() === 'Pause,Play,Pause,Pause,Play,Pause,0:46,true' && document.querySelector('.mu-prog span').textContent === '0:46'"),
        s("MusicKeyNext", "window.__was = document.querySelector('.mu-now b').textContent; window.__key('MediaTrackNext')", "=document.querySelector('.mu-now b').textContent !== window.__was && document.querySelector('.mu-prog span').textContent === '0:41'"),
        // the whole width is used, at 1280 as at 2560: measured at each size the walk looks at, as part
        // of that look (an observer's frame could come after the next size on a slow machine)
        s("MusicWideHome", "window.__wide = {}; window.__measure = () => { const main = document.querySelector('.mu-main'); if (!main?.querySelector('.mu-cards .mu-card') || main.querySelector('.mu-hero')) return; \
             const row = main.querySelector('.mu-cards'), c = [...row.querySelectorAll('.mu-card')], w = c[0].getBoundingClientRect().width, art = c[0].querySelector('.mu-art').getBoundingClientRect(), go = c[0].querySelector('.mu-go').getBoundingClientRect(), s = getComputedStyle(row); \
             const fit = (row.clientWidth - parseFloat(s.paddingLeft) - parseFloat(s.paddingRight) + 8) / (w + 8), h = main.querySelector('h1, h2'), text = h.getBoundingClientRect().left + parseFloat(getComputedStyle(h).paddingLeft); \
             window.__wide[main.querySelector('.mu-home') ? 'home' : 'row'] ??= {}; window.__wide[main.querySelector('.mu-home') ? 'home' : 'row'][innerWidth] = { fit: innerWidth > 720 ? Math.abs(fit - Math.round(fit)) < .02 : true, n: Math.round(fit), w: Math.round(w), full: innerWidth - main.getBoundingClientRect().right <= 8, go: go.bottom <= art.bottom && go.right <= art.right, line: Math.abs(art.left - text) < 1 || innerWidth <= 720 }; }; if (!window.__looked) { const look = window.__looked = window.__layoutCheck; window.__layoutCheck = (...a) => { window.__measure(); return look(...a); }; } import('./app.js').then((m) => m.go('music', { view: { kind: 'home' } })); setTimeout(window.__measure, 400)", "=document.querySelectorAll('.mu-shelf').length > 4 && window.__wide.home"),
        s("MusicWideRow", "import('./app.js').then((m) => m.go('music', { view: { kind: 'row', source: 'made', key: 'popular', title: 'Popular' } })); setTimeout(window.__measure, 400)", "=document.querySelectorAll('.mu-podcast .mu-card').length > 5 && window.__wide.row"),
        s("MusicWideRecord", "import('./app.js').then((m) => m.go('music', { view: { kind: 'record', source: 'made', id: 'r3' } }))", "=document.querySelectorAll('.mu-table tbody tr').length > 1"),
        still("MusicWideMeasured", "0", "=(window.__note = JSON.stringify(window.__wide)) && ['home', 'row'].every((k) => [1280, 1440, 1600, 1920, 2560].every((w) => window.__wide[k][w]) && Object.values(window.__wide[k]).every((x) => x.w >= 130 && x.fit && x.full && x.go && x.line))", "the steps before were measured at every size as they were walked"),
        s("MusicLeft", "import('./app.js').then((m) => m.go('home'))", "=document.querySelector('.home-page')"),
        // Dictation (dictation.md, The app): the model it needs, a recording from the
        // page and one the shortcut started, what was said found again, a text
        // opened and changed, and Dictation in Settings with its way back
        s("Dictation", "import('./app.js').then((m) => m.go('dictation'))", "=[...document.querySelectorAll('.dic-model .dic-name')].map((n) => n.textContent).join() === 'Whisper small · 191 MB · from huggingface.co,Whisper base · 61 MB · from huggingface.co · optional,Qwen3-ASR 0.6B · 1.0 GB · from huggingface.co · optional' && document.querySelectorAll('.dic-row').length === 2 && document.querySelector('.dic-float').hidden"),
        // no speech model here: said before anything is recorded
        s("DictationNoModel", "document.querySelector('.dic-rec').click()", "=!document.querySelector('.dic-rec.live') && document.body.textContent.includes('Dictation needs its speech model first') && document.querySelectorAll('.dic-row').length === 2"),
        s("DictationModel", "__w.click('.dic-model c-button button', 'Download')", "=[...document.querySelectorAll('.dic-model .dic-name')].map((n) => n.textContent).join() === 'Qwen3-ASR 0.6B · 1.0 GB · from huggingface.co · optional' && !document.querySelector('.dic-hint')"),
        s("DictationRecord", "document.querySelector('.dic-rec').click()", "=document.querySelector('.dic-rec.live').getAttribute('aria-label') === 'Stop' && document.querySelector('.dic-modes').hidden && document.querySelector('.dic-heard').textContent === 'good morning' && !document.querySelector('.dic-float').hidden"),
        s("DictationSaid", "document.querySelector('.dic-rec').click()", "=!document.querySelector('.dic-rec.live') && document.querySelectorAll('.dic-row').length === 3 && document.querySelector('.dic-say').textContent === 'Good morning.' && document.querySelector('.dic-float').hidden"),
        // by the shortcut, with the page open: what was said is on it without a click
        s("DictationSaidElsewhere", "(async () => { const ask = (a) => window.__TAURI__.core.invoke('dictation', { action: a }); await ask({ do: 'start', mode: 'dictate' }); await ask({ do: 'stop' }); })()", "=document.querySelectorAll('.dic-row').length === 4 && !document.querySelector('.dic-rec.live')"),
        // typing goes on in the field while its answers come in
        s("DictationSearch", "document.querySelector('.dic-column c-search input').focus(); __w.type('.dic-column c-search input', 'ferry')", "=document.querySelectorAll('.dic-row').length === 1 && document.activeElement === document.querySelector('.dic-column c-search input')"),
        s("DictationShortcut", "window.__TAURI__.core.invoke('dictation', { action: { do: 'start', mode: 'dictate' } }).then(() => import('./app.js')).then((m) => m.go('home'))", "=document.querySelector('.home-page') && !document.querySelector('.dic-float').hidden && document.querySelector('.dic-fheard').textContent === 'good morning' && document.querySelector('.dic-float c-button').textContent === 'Stop'"),
        s("DictationShortcutStop", "__w.click('.dic-float c-button button', 'Stop')", "=document.querySelector('.dic-float').hidden"),
        s("DictationNotes", "import('./app.js').then((m) => m.go('dictationNotes'))", "=[...document.querySelectorAll('.dic-file .dic-name')].map((n) => n.textContent).join() === 'Travel,Shopping'"),
        s("DictationFolder", "__w.click('.dic-file', 'Travel')", "=[...document.querySelectorAll('.dic-file .dic-name')].map((n) => n.textContent).join() === 'Ferry' && document.querySelector('.dic-crumbs').textContent === 'NotesTravel'"),
        s("DictationText", "__w.click('.dic-file', 'Ferry')", "=document.querySelector('.dic-edit')?.value.startsWith('Seven') && document.querySelector('.dic-name-edit input').value === 'Ferry'"),
        s("DictationTyped", "__w.type('.dic-edit', 'Eight now.')", "=document.querySelector('.dic-tools [role=status]').textContent === 'Saved'"),
        s("DictationTextBack", "__w.click('.dic-tools c-button button', 'Notes')", "=!document.querySelector('.dic-edit') && document.querySelectorAll('.dic-file').length === 1"),
        s("DictationKept", "__w.click('.dic-file', 'Ferry')", "=document.querySelector('.dic-edit')?.value === 'Eight now.'"),
        s("DictationMeetings", "import('./app.js').then((m) => m.go('dictationMeetings'))", "=[...document.querySelectorAll('.dic-file .dic-name')].map((n) => n.textContent).join() === 'Your notes of a meeting that was not saved,Harbour plan'"),
        s("DictationNotesLeft", "__w.click('.dic-file', 'not saved')", "=document.querySelector('.dic-edit')?.value.includes('Ask about the pier')"),
        s("DictationNotesKept", "__w.click('.dic-tools c-button button', 'Meetings')", "=!document.querySelector('.dic-edit') && [...document.querySelectorAll('.dic-file .dic-name')].map((n) => n.textContent).sort().join() === 'Harbour plan,Meeting 9'"),
        s("DictationSettings", "__w.menu('Dictation settings')", "=document.querySelector('.aset[data-app=dictation] .aset-head h1')?.textContent === 'Dictation settings' && document.querySelector('.aset-head c-button button')?.textContent.trim() === '← Dictation' && document.querySelectorAll('.aset c-row').length >= 12 && document.querySelector('.aset c-field input').value === 'Ctrl+Alt+Space'"),
        // the faster of the two small speech models, chosen in the place of the other, and back
        s("DictationFaster", "{ const e = document.querySelector('.aset select[aria-label=\"Speech model\"]'); e.value = 'base'; e.dispatchEvent(new Event('change', { bubbles: true })); }", "=[...document.querySelectorAll('.aset c-row')].some((r) => r.textContent.includes('Whisper base: faster, with more mistakes'))"),
        s("DictationExact", "{ const e = document.querySelector('.aset select[aria-label=\"Speech model\"]'); e.value = 'small'; e.dispatchEvent(new Event('change', { bubbles: true })); }", "=[...document.querySelectorAll('.aset c-row')].some((r) => r.textContent.includes('Whisper small: speech, in 99 languages'))"),
        s("DictationSettingsBack", "__w.click('.aset-head c-button button')", "=document.querySelector('.dic-rec')"),
        // Settings opens on its last tab: the first, for the steps after
        s("DictationLeft", "import('./app.js').then((m) => { m.go('settings', { tab: 'account' }); setTimeout(() => m.go('home'), 300); })", "=document.querySelector('.home-page')"),
        // Movies (movies.md, Instant): the library drawn from this device,
        // a show opened in the ribbon, Play on its next episode, a seek
        s("Movies", "window.__movies = { first: -1, play: -1, seek: -1 }; import('./app.js').then((m) => m.go('movies'))", "=document.querySelector('.mv-hero') && document.querySelectorAll('.mv-card').length > 8 && window.__movies.first >= 0"),
        s("MoviesFirstPaint", "", "=(window.__note = `first paint ${Math.round(window.__movies.first)} ms`) && window.__movies.first < 100"),
        s("MoviesRibbon", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t').textContent === 'Severance').click()", "=document.querySelectorAll('.mv-title .mv-ep').length === 6 && document.querySelector('.mv-ep[aria-current=true] .n')?.textContent === '4'"),
        s("MoviesPlay", "setTimeout(() => [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Start over').click(), 500)", "=(window.__note = `play starts ${Math.round(window.__movies.play)} ms`) && window.__movies.play >= 0 && window.__movies.play < 300 && document.querySelector('.mv-player video').videoWidth > 0"),
        s("MoviesSeek", "(() => { window.__movies.seek = -1; document.querySelector('.mv-player video').currentTime = 2; })()", "=(window.__note = `seek ${Math.round(window.__movies.seek)} ms`) && window.__movies.seek >= 0 && window.__movies.seek < 100"),
        // a video without subtitles says so in the Subtitles menu
        s("MoviesNoCaptions", "document.querySelector('.mv-player [aria-label=Subtitles]').click()", "=(window.__note = document.querySelector('.mv-player .mv-menu')?.textContent) === 'No captions in this episode'"),
        s("MoviesClose", "document.querySelector('.mv-player .mv-p-top button').click()", "=!document.querySelector('.mv-player') && document.querySelector('.mv-title')"),
        // closed while a seek's bytes are still on their way: the window's
        // player is let go at once (2026-12-12: closed players kept their
        // decoders and sound output running, about 40 MB each)
        s("MoviesCloseMidRead", "(async () => { window.__mvClosed = null; [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Start over').click(); for (let i = 0; i < 500 && !(document.querySelector('.mv-player video')?.currentTime > 0.1); i++) await new Promise((r) => setTimeout(r, 10)); const v = document.querySelector('.mv-player video'); v.currentTime = 7; window.__mvClosed = v; document.querySelector('.mv-player .mv-p-top button').click(); })()", "=window.__mvClosed && !document.querySelector('.mv-player') && document.querySelector('.mv-title') && !window.__mvClosed.getAttribute('src') && window.__mvClosed.networkState === HTMLMediaElement.NETWORK_EMPTY"),
        s("MoviesSettings", "__w.menu('Movies settings')", "=document.querySelector('.aset[data-app=movies] .aset-head h1')?.textContent === 'Movies settings' && document.querySelectorAll('.aset c-row').length >= 5 && document.querySelector('.aset-head c-button button')?.textContent.trim() === '← Movies'"),
        s("MoviesSettingsBack", "__w.click('.aset-head c-button button')", "=!!document.querySelector('.mv-head')"),
        // Movies never blank (2026-12-11: an empty library stayed blank while
        // the client was out on a sync): TMDB slow then failing changes
        // nothing drawn and says nothing; a library slow to open shows its
        // head and Import at once and says it is waiting; one that does not
        // open says so, with Try again; an empty one offers Import
        s("MoviesTmdbDown", "__w.world({ tmdbDown: true }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); window.__movies = { first: -1, shell: -1, play: -1, seek: -1 }; window.__mvAt = performance.now(); return import('./app.js'); }).then((m) => m.go('movies'))", "=(window.__note = `first paint ${Math.round(window.__movies.first)} ms with TMDB down`) && performance.now() - window.__mvAt > 2500 && document.querySelector('.mv-hero') && document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-status') && !document.querySelector('.c-toast')"),
        s("MoviesSlowOpen", "__w.world({ tmdbDown: false, moviesOpenMs: 6000 }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); window.__movies = { first: -1, shell: -1, play: -1, seek: -1 }; __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=(window.__note = `head drawn in ${Math.round(window.__movies.shell)} ms, the library waited on`) && window.__movies.shell >= 0 && window.__movies.shell < 100 && window.__movies.first < 0 && [...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && document.querySelector('.mv-status')?.textContent === 'Still opening the library…'"),
        s("MoviesSlowOpened", "", "=document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-status') && window.__movies.first >= 0"),
        s("MoviesOpenFails", "__w.world({ moviesOpenMs: 0, moviesOpenFails: true, moviesEmpty: true }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=[...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && document.querySelector('.mv-status span')?.textContent === 'The library did not open: locked' && [...document.querySelectorAll('.mv-status button')].some((b) => b.textContent === 'Try again') && !document.querySelector('.mv-main c-empty')"),
        s("MoviesEmpty", "__w.world({ moviesOpenFails: false }).then(() => __w.click('.mv-status button', 'Try again'))", "=document.querySelector('.mv-main c-empty')?.textContent === 'Nothing here yetImport films and shows.' && [...document.querySelectorAll('.mv-head button')].some((b) => b.textContent === 'Import') && !document.querySelector('.mv-status') && !document.querySelector('.mv-card')"),
        s("MoviesFull", "__w.world({ moviesEmpty: false }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); return import('./app.js'); }).then((a) => a.go('movies'))", "=document.querySelectorAll('.mv-card').length > 8"),
        // an entry that did not come: said, the rest shown, and asked for
        // again by itself until it comes
        s("MoviesUnread", "__w.world({ moviesUnread: 1 }).then(() => import('./screens/movies/movies.js')).then((m) => { m.forgetSession(); __w.click('c-header .home'); setTimeout(() => import('./app.js').then((a) => a.go('movies')), 300); })", "=document.querySelector('.mv-status')?.textContent.startsWith('One entry could not be read yet. The rest of the library is up to date.') && document.querySelectorAll('.mv-card').length > 8"),
        s("MoviesUnreadCame", "__w.world({ moviesUnread: 0 })", "=!document.querySelector('.mv-status') && document.querySelectorAll('.mv-card').length > 8"),
        // Add to Movies (David 2026-12-14): a popup over the library, the
        // library drawn behind it, the header above the veil and working;
        // Esc closes it
        s("MoviesImportOpen", "__w.click('.mv-head button', 'Import')", "=(() => { const p = document.querySelector('.mv-pop'); if (!p || p.querySelector('h2')?.textContent !== 'Add to Movies') return false; const v = document.querySelector('.c-veil').getBoundingClientRect(), h = document.querySelector('c-header').getBoundingClientRect(), r = p.getBoundingClientRect(); const lib = document.querySelector('.mv-main'); return Math.abs(v.top - h.bottom) < 2 && getComputedStyle(lib).visibility === 'visible' && getComputedStyle(lib).filter.includes('blur') && lib.inert && document.elementFromPoint(h.left + h.width / 2, h.top + h.height / 2)?.closest('c-header') && Math.abs((r.left + r.right) / 2 - innerWidth / 2) < 4 && document.querySelector('.mv-drop')?.textContent.includes('Drop films or a show folder') && document.querySelector('.mv-pop .c-popup-foot')?.textContent.includes('Uploads keep going if you close this'); })()"),
        s("MoviesImportEsc", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))", "=!document.querySelector('.mv-pop') && !document.querySelector('.mv-main').inert"),
        s("MoviesImportPicked", "__w.click('.mv-head button', 'Import'); setTimeout(() => __w.click('.mv-drop button', 'Choose files'), 300)", "=document.querySelectorAll('.mv-import li').length === 2 && [...document.querySelectorAll('.mv-pop .c-popup-foot button')].some((b) => b.textContent === 'Add 2 films') && document.querySelector('.mv-import .file')?.textContent === 'Sintel.2010.1080p.mkv · 1.1 GB · Film'"),
        // added, then closed: the upload goes on, its progress on the covers
        s("MoviesImportAdding", "__w.click('.mv-pop .c-popup-foot button', 'Add 2 films')", "=!document.querySelector('.mv-pop') && document.querySelectorAll('.mv-shelf.adding .mv-card.adding .mv-progress i').length === 2"),
        s("MoviesImportProgress", "", "=(() => { const w = [...document.querySelectorAll('.mv-card.adding .mv-progress i')].map((i) => parseFloat(i.style.width)); return w.length === 2 && w.every((x) => x > 10); })()"),
        s("MoviesImportDone", "__w.world({ moviesArrived: true })", "=!document.querySelector('.mv-shelf.adding') && document.querySelectorAll('.mv-card').length > 8"),
        // a title's ribbon over the library: the same veil, below the header
        s("MoviesRibbonVeil", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click()", "=(() => { const v = document.querySelector('.mv-ribbon-wrap > .mv-veil')?.getBoundingClientRect(), h = document.querySelector('c-header').getBoundingClientRect(); return v && Math.abs(v.top - h.bottom) < 2 && getComputedStyle(document.querySelector('.mv-main')).visibility === 'visible' && getComputedStyle(document.querySelector('.mv-main')).filter.includes('blur') && document.querySelector('.mv-title'); })()"),
        s("MoviesRibbonEsc", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }))", "=!document.querySelector('.mv-title') && !document.querySelector('.mv-main').inert"),
        s("MoviesRibbonFilm", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click()", "=document.querySelector('.mv-title .mv-t-copy h2')?.textContent === 'Charade' && document.activeElement?.classList.contains('white') && Math.abs(document.querySelector('.mv-title').getBoundingClientRect().width - 880) < 2"),
        // kept on this device from its ribbon, listed under Downloads, and let go of there
        s("MoviesKeep", "document.querySelector('.mv-title c-keep button').click()", "=document.querySelector('.mv-title c-keep.kept')?.textContent.startsWith('Downloaded')"),
        s("MoviesRibbonClosed", "document.querySelector('.mv-t-close').click()", "=!document.querySelector('.mv-title')"),
        // and Movies' settings count it, for one who is in an organisation too
        s("MoviesKeptCounted", "import('./app.js').then((a) => a.go('settings', { tab: 'movies' }))", "=[...document.querySelectorAll('.aset c-row')].some((r) => r.textContent.includes('On this device') && r.textContent.includes('1 download '))"),
        s("MoviesKeptBack", "__w.click('.aset-head c-button button')", "=!!document.querySelector('.mv-head')"),
        s("MoviesDownloads", "__w.click('.mv-page .mv-btn, .mv-page button', 'Downloads')", "=[...document.querySelectorAll('.mv-dl-list li')].length === 1 && document.querySelector('.mv-dl-list li').textContent.includes('Charade') && document.querySelector('.mv-dl-list c-keep.kept')"),
        s("MoviesLetGo", "document.querySelector('.mv-dl-list c-keep button').click()", "=document.querySelector('.mv-dl-list c-keep')?.textContent.startsWith('Download') && !document.querySelector('.mv-dl-list c-keep.kept')"),
        s("MoviesDownloadsDone", "__w.click('.c-popup button', 'Done')", "=!document.querySelector('.mv-dl-list') && !document.querySelector('.mv-main').inert"),
        // a film removed comes back with Undo, and from Trash in Movies' settings
        s("MoviesRemoved", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click(); setTimeout(() => __w.click('.mv-title button', 'Remove from library'), 500)", "=!document.querySelector('.mv-title') && document.querySelectorAll('.mv-card').length > 6 && ![...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade') && [...document.querySelectorAll('.c-toast')].some((t) => t.textContent.includes('Charade moved to Trash') && t.textContent.includes('Undo'))"),
        s("MoviesRemoveUndone", "__w.click('.c-toast:last-child button', 'Undo')", "=Boolean([...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade'))"),
        s("MoviesRemovedAgain", "[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade').click(); setTimeout(() => __w.click('.mv-title button', 'Remove from library'), 500)", "=!document.querySelector('.mv-title') && document.querySelectorAll('.mv-card').length > 6 && ![...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade')"),
        s("MoviesTrash", "import('./app.js').then((a) => a.go('settings', { tab: 'movies' }))", "=[...document.querySelectorAll('.movies-trash c-row')].length === 1 && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Charade (1963)') && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Removed') && [...document.querySelectorAll('.movies-trash c-row')][0].scrollWidth <= [...document.querySelectorAll('.movies-trash c-row')][0].clientWidth"),
        s("MoviesTrashRestored", "__w.click('.movies-trash c-button button', 'Restore')", "=[...document.querySelectorAll('.movies-trash c-row')].length === 1 && [...document.querySelectorAll('.movies-trash c-row')][0].textContent.includes('Trash is empty')"),
        s("MoviesRestored", "import('./app.js').then((a) => a.go('movies'))", "=Boolean([...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Charade'))"),
        // The player, on a film as films come (WALK_MOVIE, Matroska with
        // AC-3, chapters and subtitles), rewrapped by ffmpeg here as the app
        // does it: what is here ahead shows on the bar, the controls and the
        // cursor go while it plays and come back, a click pauses and a
        // double click is the whole screen, paused shows a play button and
        // the controls, a pause holds, the sound mutes and keeps its level,
        // no TV shows nothing, subtitles show and leave the sound alone, and
        // where it stopped comes back as Continue watching and Resume
        s("PlayerOpen", r#"(() => { const q = (x) => document.querySelector(x); if (!window.__append) { window.__append = SourceBuffer.prototype.appendBuffer; SourceBuffer.prototype.appendBuffer = function (d) { window.__sb = this; window.__piece = d; return window.__append.call(this, d); }; } window.__mv = { p: () => q('.mv-player'), v: () => q('.mv-player video'), b: (l) => q(`.mv-player [aria-label="${l}"]`), card: (sel) => q(`${sel} .mv-card[data-id="00000000000000000000000000000009"]`) }; window.__movies.play = -1; __mv.card('.mv-shelf').click(); setTimeout(() => { [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play').click(); const t0 = performance.now(), log = window.__mvOpenLog = []; const look = () => { const v = __mv.v(); if (!v || log.length >= 40 || window.__movies.play >= 0) return; const b = v.buffered, r = []; for (let i = 0; i < b.length; i++) r.push(`${b.start(i).toFixed(3)}-${b.end(i).toFixed(1)}`); log.push(`${Math.round(performance.now() - t0)}:r${v.readyState}n${v.networkState}${v.paused ? 'p' : ''}${v.seeking ? 's' : ''}@${v.currentTime.toFixed(3)}[${r.join(',')}]f${v.getVideoPlaybackQuality?.().totalVideoFrames}v${v.webkitVideoDecodedByteCount}a${v.webkitAudioDecodedByteCount}`); setTimeout(look, 500); }; look(); }, 800); })()"#,
            r#"=(window.__note = `film starts ${Math.round(window.__movies.play)} ms (${JSON.stringify(window.__movies.stages ?? {})}), ${__mv.v()?.videoWidth}x${__mv.v()?.videoHeight} ${document.querySelector('.mv-player .mv-note')?.textContent ?? ''}${window.__movies.play < 0 || window.__movies.play > 1000 ? ' waited: ' + (window.__mvOpenLog ?? []).join(' ') : ''}`) && __mv.v()?.currentTime > 2 && !__mv.v().paused && __mv.v().videoWidth > 0 && __mv.b('Play on a TV').hidden && !document.querySelector('.mv-player .mv-note').textContent"#),
        s("PlayerBuffered", "", r#"=(() => { const w = (c) => parseFloat(document.querySelector(`.mv-bar .${c}`).style.width); window.__note = `played ${w('played').toFixed(1)}%, here ${w('buffered').toFixed(1)}%`; return w('buffered') > w('played') + 0.3; })()"#),
        // the bar at the top holds the way out, at the right, and no name: the film's is on its own pages
        s("PlayerBarHasNoName", "", r#"=(() => { const bar = document.querySelector('.mv-player .mv-p-top'), close = bar?.querySelector('button'), p = __mv.p().getBoundingClientRect(), c = close?.getBoundingClientRect(); window.__note = `bar says "${bar?.textContent.trim()}", button ${close?.getAttribute('aria-label')} at ${Math.round(c?.left ?? -1)} of ${Math.round(p.width)}`; return !!bar && bar.textContent.trim() === '' && close?.getAttribute('aria-label') === 'Close' && !bar.querySelector('b') && !!c && c.left > p.width / 2 && p.right - c.right < 60; })()"#),
        s("PlayerIdle", "", r#"=__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-controls')).opacity === '0' && getComputedStyle(__mv.p()).cursor === 'none' && !__mv.v().paused"#),
        s("PlayerWake", r#"window.__slept = false; (async () => { while (!__mv.p().classList.contains('idle')) await new Promise((r) => setTimeout(r, 50)); window.__slept = true; __mv.p().dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 400, clientY: 300 })); })()"#,
            r#"=window.__slept && !__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1'"#),
        s("PlayerClickPause", r#"(() => { window.__mvAt = performance.now(); __mv.v().click(); })()"#,
            r#"=performance.now() - window.__mvAt > 3600 && __mv.v().paused && __mv.p().classList.contains('paused') && !__mv.p().classList.contains('idle') && getComputedStyle(document.querySelector('.mv-big')).display !== 'none' && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1' && __mv.b('Play').querySelector('.i-play')"#),
        // a play from elsewhere (a player readied ahead starting, a stream
        // begun again) does not undo the person's pause
        s("PlayerPauseHolds", r#"(() => { window.__mvT = __mv.v().currentTime; __mv.v().play().catch(() => {}); })()"#,
            r#"=__mv.v().paused && Math.abs(__mv.v().currentTime - window.__mvT) < 0.3 && __mv.p().classList.contains('paused')"#),
        s("PlayerClickPlay", "document.querySelector('.mv-big').click()", r#"=!__mv.v().paused && !__mv.p().classList.contains('paused') && getComputedStyle(document.querySelector('.mv-big')).display === 'none'"#),
        // Space pauses whatever control was last used, never presses it again
        s("PlayerSpaceOnButton", r#"(() => { const b = __mv.b('On 10 seconds'); b.focus(); window.__mvT = __mv.v().currentTime; b.dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true })); })()"#,
            r#"=__mv.v().paused && Math.abs(__mv.v().currentTime - window.__mvT) < 3"#),
        s("PlayerSpacePlays", r#"__mv.b('On 10 seconds').dispatchEvent(new KeyboardEvent('keydown', { key: ' ', bubbles: true, cancelable: true }))"#, "=!__mv.v().paused"),
        // the bar dragged across the film and back, sixty moves a moment
        // apart: one seek at a time is made, the last where the bar was let
        // go, and the page keeps answering (seeks on the heels of seeks hung
        // the window's player now and then, GStreamer 1.24, 2026-12-17)
        s("PlayerScrub", r#"(async () => { const v = __mv.v(), bar = document.querySelector('.mv-player .mv-seek'), pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvBack = v.currentTime; window.__scrub = { moves: 0, overlaps: 0, open: false, seeks: 0, at: [] }; const sk = () => { if (window.__scrub.open) window.__scrub.overlaps++; window.__scrub.open = true; window.__scrub.seeks++; window.__scrub.at.push(Math.round(v.currentTime)); }, sd = () => { window.__scrub.open = false; window.__scrub.landed = performance.now(); }; v.addEventListener('seeking', sk); v.addEventListener('seeked', sd); for (let i = 0; i < 60; i++) { const f = i < 30 ? i / 30 : (60 - i) / 30; bar.value = String(Math.round(20 + f * (v.duration - 40))); bar.dispatchEvent(new Event('input', { bubbles: true })); window.__scrub.moves = i + 1; await pause(15 + (i * 7) % 30); } bar.value = String(Math.round(window.__mvBack)); bar.dispatchEvent(new Event('input', { bubbles: true })); await pause(3000); v.removeEventListener('seeking', sk); v.removeEventListener('seeked', sd); window.__scrub.done = true; })()"#,
            r#"=(window.__note = `${window.__scrub?.moves} moves, ${window.__scrub?.overlaps} seeks on seeks (${window.__scrub?.seeks} made: ${window.__scrub?.at?.slice(-4).join(' ')}; still seeking ${__mv.v().seeking}, ready ${__mv.v().readyState}), at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvBack?.toFixed(1)}; ${(window.__movies.trace ?? []).slice(-30).join(' | ')}`) && window.__scrub?.done && window.__scrub.overlaps === 0 && Math.abs(__mv.v().currentTime - window.__mvBack) < 6 && !__mv.v().paused"#),
        s("PlayerSeekPause", r#"(() => { const v = __mv.v(); window.__movies.seek = -1; window.__mvLen = v.duration; window.__mvTo = Math.min(v.duration - 30, v.currentTime + 70); v.currentTime = window.__mvTo; setTimeout(() => v.click(), 30); window.__mvAt = performance.now(); })()"#,
            r#"=(window.__note = `seek past what is here ${Math.round(window.__movies.seek)} ms, landed at ${__mv.v().currentTime.toFixed(1)} of ${__mv.v().duration.toFixed(1)}; ${(window.__movies.trace ?? []).slice(-20).join(' | ')}`) && performance.now() - window.__mvAt > 4000 && Math.abs(__mv.v().currentTime - window.__mvTo) < 1 && Math.abs(__mv.v().duration - window.__mvLen) < 1 && window.__movies.seek >= 0 && window.__movies.seek < 5000 && __mv.v().paused && !__mv.v().seeking && __mv.v().readyState >= 2"#),
        s("PlayerSeekPlay", "document.querySelector('.mv-big').click()", "=!__mv.v().paused && __mv.v().readyState >= 3"),
        // played on for eight seconds with the next pieces here: it never
        // waits for data, and the picture keeps its clock
        s("PlayerSmooth", r#"(() => { const v = __mv.v(); window.__mvSmooth = { at: v.currentTime, t: performance.now(), waiting: window.__mvStats.waiting }; })()"#,
            r#"=(() => { const v = __mv.v(), s = window.__mvSmooth, q = v.getVideoPlaybackQuality?.(); const ran = (performance.now() - s.t) / 1000, went = v.currentTime - s.at; window.__note = `${went.toFixed(2)} s played in ${ran.toFixed(2)} s, ${window.__mvStats.waiting - s.waiting} waits, frames ${q?.totalVideoFrames} dropped ${q?.droppedVideoFrames}`; return ran > 8 && went > ran - 1 && window.__mvStats.waiting === s.waiting; })()"#),
        // a seek on the bar past what is here (the middle of the longest
        // stretch not here), the pieces coming as from a box over a home's
        // Wi-Fi: it lands where asked, and the first picture there and one a
        // second and a half on are the film's own frames (PSNR against
        // ffmpeg's whole decode of them). Each stage is timed and said, and
        // the note never throws: a target that could not be found and a
        // check that threw once read as a bare "did not hold" (#319). A
        // fast runner may have the whole film here by then (CI: 56 of 60
        // scrub seeks landed at once, then 0.0-180.0 here): a stretch is
        // let go, as a window short of memory does, and the seek goes there.
        // The note says which frame matched best: the window shows the
        // frame two before the one at the time it reports (83 ms; the
        // rewrap's fragments are timed from their first picture, not their
        // first decoding), so the best of the frames around it is judged.
        // A window with its compositor gives a paused film's new picture up
        // to 0.3 s after it says the seek has landed (450 paused seeks,
        // three windows at once, none without one): read once it is given,
        // three seconds at most, and judged the same
        s("PlayerSeekClean", r#"(async () => { const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)), c = window.__mvClean = { stage: 'start', from: v.currentTime, t0: performance.now(), ms: {} }; const mark = (stage) => { c.stage = stage; c.ms[stage] = Math.round(performance.now() - c.t0); }; try { const len = v.duration; let spans = [[10, len - 30]]; for (let i = 0; i < v.buffered.length; i++) { const [a, b] = [v.buffered.start(i) - 5, v.buffered.end(i) + 5]; spans = spans.flatMap(([x, y]) => [[x, Math.min(y, a)], [Math.max(x, b), y]]).filter(([x, y]) => y - x > 1); } let span = spans.sort((p, q) => (q[1] - q[0]) - (p[1] - p[0]))[0]; if (!span && window.__sb && !window.__sb.updating) { const cut = c.from < len / 2 ? [len / 2, len - 10] : [10, len / 2]; c.evicted = cut.map((x) => x.toFixed(1)).join('-'); window.__sb.remove(cut[0], cut[1]); await new Promise((r) => window.__sb.addEventListener('updateend', r, { once: true })); span = [cut[0] + 5, cut[1] - 5]; } if (!span) { const r = []; for (let i = 0; i < v.buffered.length; i++) r.push(`${v.buffered.start(i).toFixed(1)}-${v.buffered.end(i).toFixed(1)}`); throw new Error(`no place past what is here (length ${len}, here ${r.join(',')}, ready ${v.readyState}, network ${v.networkState}, players ${document.querySelectorAll('video').length})`); } c.to = (span[0] + span[1]) / 2; const grab = async (k) => { const w = v.videoWidth, h = v.videoHeight, cv = document.createElement('canvas'); cv.width = w; cv.height = h; const g = cv.getContext('2d'); mark(`${k} drawing`); g.drawImage(v, 0, 0, w, h); for (const t0 = performance.now(); !g.getImageData(w >> 1, h >> 1, 1, 1).data[3] && performance.now() - t0 < 3000; ) { await pause(20); g.drawImage(v, 0, 0, w, h); } mark(`${k} drawn`); const d = g.getImageData(0, 0, w, h).data, y = new Uint8Array(w * h); mark(`${k} read`); for (let i = 0; i < w * h; i++) y[i] = Math.round(0.299 * d[4 * i] + 0.587 * d[4 * i + 1] + 0.114 * d[4 * i + 2]); let s = ''; for (let i = 0; i < y.length; i += 8192) s += String.fromCharCode(...y.subarray(i, i + 8192)); const at = v.currentTime; mark(`${k} asking`); return { at, ...(await window.__TAURI__.core.invoke('movies', { action: { space: null, do: 'walkFrame', gray: btoa(s), width: w, height: h, at } })) }; }; await __w.world({ boxLink: true }); mark('seek'); c.ev = []; const evs = ['seeking', 'seeked', 'timeupdate', 'waiting', 'playing', 'pause', 'play', 'canplay']; const on = (e) => { if (c.ev.length < 40) c.ev.push(`${Math.round(performance.now() - c.t0)}${e.type[0]}${e.type[1]}${v.currentTime.toFixed(2)}`); }; evs.forEach((e) => v.addEventListener(e, on)); setTimeout(() => evs.forEach((e) => v.removeEventListener(e, on)), 6000); const bar = document.querySelector('.mv-player .mv-seek'); __mv.b('Pause').click(); bar.value = String(Math.round(c.to)); bar.dispatchEvent(new Event('input', { bubbles: true })); while (v.seeking || v.readyState < 2 || Math.abs(v.currentTime - c.to) > 15) await pause(50); mark('landed'); c.land = { now: v.currentTime }; await pause(300); c.first = await grab('first'); mark('first'); __mv.b('Play').click(); await pause(1500); __mv.b('Pause').click(); await pause(300); c.later = await grab('later'); mark('later'); await __w.world({ boxLink: false }); __mv.b('Play').click(); mark('done'); } catch (e) { c.stage = `threw at ${c.stage}: ${e}`; __w.world({ boxLink: false }); } })()"#,
            r#"=(() => { const c = window.__mvClean, f = (r) => r ? `${r.psnr.toFixed(1)} dB at ${r.at.toFixed(2)}, best ${r.frame} frames off (${r.tried})` : 'none'; window.__note = c && `${c.evicted ? `all of it here, ${c.evicted} let go; ` : ''}${c.stage} (${Object.entries(c.ms).map(([k, x]) => k + ' ' + x).join(', ')}): from ${c.from?.toFixed(1)} to ${c.to?.toFixed(1)}, landed at ${c.land?.now?.toFixed(2)}, events ${(c.ev ?? []).join(' ')}, first picture ${f(c.first)}, 1.5 s on ${f(c.later)}`; return c?.stage === 'done' && c.first.psnr >= 30 && c.later.psnr >= 30 && !__mv.v().paused; })()"#),
        // jumps timed from the key or the bar to the new picture (the frame the window draws after it landed), five
        // of each, all said; judged are the ones the page holds to: a far jump after the pointer rested, 300 ms, and
        // a jump back inside what is loaded, 150 (the goals are 100 and 300; a far jump the pointer did not rest
        // for pays the conversion's start, and is said)
        s("PlayerJumpTimes", r#"(async () => { try { await __w.world({ moviesRtt: Number(new URLSearchParams(location.search).get('rtt') || window.__rtt || 0) }); const v = __mv.v(), p = __mv.p(), bar = document.querySelector('.mv-player .mv-seek'), pause = (ms) => new Promise((r) => setTimeout(r, ms));
            if (v.paused) { __mv.b('Play').click(); await pause(500); }
            const key = (k) => p.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }));
            const jump = (act, target) => new Promise((done) => { const t0 = performance.now(); act(); const tick = () => { if (!v.seeking && v.readyState >= 2 && Math.abs(v.currentTime - target) < 2.5) requestAnimationFrame(() => done(performance.now() - t0)); else if (performance.now() - t0 > 6000) done(6000); else requestAnimationFrame(tick); }; requestAnimationFrame(tick); });
            const med = (a) => [...a].sort((x, y) => x - y)[a.length >> 1];
            const out = {};
            const bars = (to) => () => { bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); };
            const log = (name, ms, to) => (window.__jumpLog ??= []).push(`${name}: ${ms} (to ${to.toFixed(1)}, at ${v.currentTime.toFixed(1)})${name === 'far forward' ? (window.__farStages = JSON.stringify(window.__movies.stages ?? {}), '') : ''}${ms > 1500 ? ' ' + (window.__movies.trace ?? []).slice(-16).join(' | ') : ''}`);
            // three rounds, each from a place of its own that nothing has loaded: on to it
            // (not timed), then a key ten seconds on and back (inside what is loaded), the bar
            // far on (past it), and the bar back to the place it was (what was played)
            const times = { 'near forward': [], 'near back': [], 'far forward': [], 'far after resting': [], 'far back': [] };
            // (the film is three minutes: a third round has no place of its own left to go far to)
            for (const [origin, away] of [[10, 130], [50, 165], [90, null]]) {
              await jump(bars(origin), origin); await pause(1800);
              const o = v.currentTime;
              let to = o + 10; let ms = Math.round(await jump(() => key('ArrowRight'), to)); times['near forward'].push(ms); log('near forward', ms, to);
              await pause(700); to = v.currentTime - 10; ms = Math.round(await jump(() => key('ArrowLeft'), to)); times['near back'].push(ms); log('near back', ms, to);
              if (away === null) continue;
              // the pointer rests on the bar where it will click: the stream is begun ahead
              const rest = (to) => { const r = bar.getBoundingClientRect(); bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: r.left + (to / v.duration) * r.width, clientY: r.top + 4 })); };
              await pause(700); to = away; ms = Math.round(await jump(bars(to), to)); times['far forward'].push(ms); log('far forward', ms, to);
              await pause(1200); const o2 = v.currentTime, w2 = Math.max(5, o2 - 40); rest(w2); await pause(1200); ms = Math.round(await jump(bars(w2), w2)); times['far after resting'].push(ms); log('far after resting', ms, w2);
              await pause(1200); to = o; ms = Math.round(await jump(bars(o), o)); times['far back'].push(ms); log('far back', ms, to);
            }
            for (const [k, t] of Object.entries(times)) out[k] = { times: t, median: med(t) };
            window.__jumps = out; } catch (e) { window.__jumpErr = String(e); } })()"#,
            r#"=(() => { const j = window.__jumps; window.__note = (window.__jumpErr ?? '') + (window.__jumpLog ?? []).join(' | '); if (!j) return false; window.__note = Object.entries(j).map(([k, x]) => `${k} ${x.median} ms (${x.times.join(' ')})`).join('; ') + `; far forward spent (ms from the ask): ${window.__farStages}`; return j['far after resting'].median <= 300 && j['near back'].median <= 150; })()"#),
        s("PlayerDoubleClick", r#"(() => { const p = __mv.p(), v = __mv.v(); window.__fs = 0; p.requestFullscreen = () => { window.__fs++; return Promise.resolve(); }; window.__mvWas = v.paused; v.click(); v.click(); v.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); })()"#,
            "=window.__fs === 1 && __mv.v().paused === window.__mvWas"),
        s("PlayerMute", "__mv.b('Mute').click()", "=__mv.v().muted && document.querySelector('.mv-sound .i-mute') && __mv.b('Sound on')"),
        s("PlayerVolume", r#"(() => { const r = document.querySelector('.mv-volume'); r.value = '0.4'; r.dispatchEvent(new Event('input', { bubbles: true })); r.dispatchEvent(new Event('change', { bubbles: true })); })()"#,
            r#"=!__mv.v().muted && Math.abs(__mv.v().volume - 0.4) < 0.01 && document.querySelector('.mv-sound .i-sound') && __mv.b('Mute')"#),
        // the film's own subtitles: a menu of its languages (no other
        // button), one chosen shows on the picture, and the sound goes on
        s("PlayerSubtitles", r#"(async () => { const v = __mv.v(); window.__mvSound = [v.muted, v.volume, v.webkitAudioDecodedByteCount ?? -1]; window.__mvCue = null; __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); const items = [...document.querySelectorAll('.mv-menu .item')]; window.__mvItems = items.map((i) => i.textContent).join(', '); items.find((i) => i.textContent === 'English').click(); const ask = (a) => window.__TAURI__.core.invoke('movies', { action: { space: null, ...a } }); const t = await ask({ do: 'title', id: '00000000000000000000000000000009' }); const n = t.videos[0].subs.indexOf('eng'); const r = await ask({ do: 'subtitle', video: t.videos[0].id, n }); const at = v.currentTime; const cue = r.vtt.split('\n\n').map((b) => b.split('\n')).filter((l) => l[0].includes('-->')).map((l) => ({ from: l[0].split(' --> ')[0].split(':').reduce((a, x) => a * 60 + Number(x), 0), text: l[1] })).find((c) => c.from > at + 4); __mv.b('Pause').click(); v.currentTime = cue.from + 0.3; window.__mvCue = cue.text; })().catch((e) => window.__errors.push('walk: ' + e))"#,
            r#"=(window.__note = `menu ${window.__mvItems}; shows ${document.querySelector('.mv-subs')?.textContent} at ${__mv.v().currentTime.toFixed(2)}, wants ${window.__mvCue}; sound decoded ${window.__mvSound?.[2]} then ${__mv.v().webkitAudioDecodedByteCount}`) && window.__mvCue && document.querySelector('.mv-subs')?.textContent === window.__mvCue && __mv.v().muted === window.__mvSound[0] && __mv.v().volume === window.__mvSound[1] && ![...document.querySelectorAll('.mv-player button')].some((b) => b.textContent === 'Aa') && __mv.b('Subtitles').ariaPressed === 'true'"#),
        s("PlayerSubtitleSize", r#"(() => { __mv.b('Subtitles').click(); setTimeout(() => document.querySelector('.mv-menu .sizes [aria-label=large]').click(), 300); })()"#,
            r#"=__mv.p().dataset.subs === 'large' && parseFloat(getComputedStyle(document.querySelector('.mv-subs span') || document.body).fontSize) > 30"#),
        // played on with them: the picture goes on, the sound as it was
        s("PlayerSubtitlesPlay", "document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); __mv.b('Play').click()",
            r#"=!__mv.v().paused && __mv.v().muted === window.__mvSound[0] && __mv.v().volume === window.__mvSound[1]"#),
        // what the file holds and this cannot read is in the menu, said, and not a choice
        s("PlayerCaptionsUnread", r#"(async () => { __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); const u = document.querySelector('.mv-menu .item.unread'); window.__mvUnread = [u?.textContent, u?.getAttribute('aria-disabled'), document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent]; u?.click(); await new Promise((r) => setTimeout(r, 200)); window.__mvUnread.push(!!document.querySelector('.mv-menu'), document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent); __mv.b('Subtitles').click(); })()"#,
            r#"=(window.__note = `unread ${JSON.stringify(window.__mvUnread)}`) && /French.*bzip2 compression/.test(window.__mvUnread?.[0] ?? '') && window.__mvUnread[1] === 'true' && window.__mvUnread[2] === 'English' && window.__mvUnread[3] === true && window.__mvUnread[4] === 'English' && !document.querySelector('.mv-menu')"#),
        // a jump while it plays: the line of where it lands, soon after
        s("PlayerCaptionsJump", r#"(() => { window.__capAt = performance.now(); __mv.v().currentTime = 100.4; })()"#,
            r#"=(() => { const v = __mv.v(), want = (t) => { const n = Math.floor(t / 2); return n >= 1 && n <= 89 && t - 2 * n < 1.8 ? `eng line ${n}` : ''; }; const got = document.querySelector('.mv-subs')?.textContent ?? ''; window.__note = `at ${v.currentTime.toFixed(2)} shows "${got}"`; return performance.now() - window.__capAt > 1200 && v.currentTime > 100 && v.currentTime < 108 && got !== '' && [0, 0.3, 0.5].some((d) => got === want(v.currentTime - d)); })()"#),
        // a subtitle read that answers slowly never holds the player: the controls
        // answer at once, and the lines come when it does
        s("PlayerCaptionsSlow", r#"(async () => { await __w.world({ subtitleLag: 3000 }); window.__capSlow = { t0: performance.now() }; __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'German').click(); const t = performance.now(); __mv.b('Pause').click(); window.__capSlow.paused = await new Promise((r) => { const tick = () => (__mv.v().paused ? r(performance.now() - t) : performance.now() - t > 1500 ? r(-1) : requestAnimationFrame(tick)); tick(); }); __mv.b('Play').click(); window.__capSlow.at = performance.now(); })()"#,
            r#"=(window.__note = `pause answered in ${Math.round(window.__capSlow?.paused)} ms; shows "${document.querySelector('.mv-subs')?.textContent}" ${Math.round(performance.now() - (window.__capSlow?.at ?? 0))} ms after`) && window.__capSlow?.paused >= 0 && window.__capSlow.paused < 400 && /^ger line/.test(document.querySelector('.mv-subs')?.textContent ?? '')"#),
        // refused (storage busy): said plainly in the player, playback goes on
        // untouched, and the next choice reads again
        s("PlayerCaptionsRefused", r#"(async () => { await __w.world({ subtitleLag: 0, subtitleRefused: true }); __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'English').click(); await new Promise((r) => setTimeout(r, 600)); window.__capRefused = { said: document.querySelector('.mv-note')?.textContent, playing: !__mv.v().paused && !__mv.v().error, line: document.querySelector('.mv-subs')?.textContent }; await __w.world({ subtitleRefused: false }); __mv.b('Subtitles').click(); await new Promise((r) => setTimeout(r, 300)); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'English').click(); })()"#,
            r#"=(window.__note = `refused: ${JSON.stringify(window.__capRefused)}; then "${document.querySelector('.mv-subs')?.textContent}"`) && /could not be loaded/.test(window.__capRefused?.said ?? '') && window.__capRefused.playing && window.__capRefused.line === '' && /^eng line/.test(document.querySelector('.mv-subs')?.textContent ?? '') && !document.querySelector('.mv-menu')"#),
        // a seek past what is here, its stream begun while a piece is still
        // being appended (a 1080p film's pieces append slowly): it lands and
        // plays. The stream's start is held until a long append is under
        // way; its abort's end was taken for the end of its removal, and the
        // offset set mid-removal threw, so the seek never landed (2026-12-17).
        // The stream playing goes on appending until the new one answers, so
        // the long append is made the moment the buffer is free
        s("PlayerSeekWhileAppending", r#"(async () => { const v = __mv.v(), sb = window.__sb, pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvTo = null; await __w.world({ convertHold: true }); window.__mvTo = Math.min(v.duration - 20, v.currentTime + 70); v.currentTime = window.__mvTo; await pause(300); while (sb.updating) await pause(1); const times = Math.max(2, Math.min(60, Math.floor(24e6 / window.__piece.byteLength))), big = new Uint8Array(window.__piece.byteLength * times); for (let i = 0; i < times; i++) big.set(new Uint8Array(window.__piece), i * window.__piece.byteLength); window.__append.call(sb, big); window.__mvLong = sb.updating; await __w.world({ convertHold: false }); window.__mvAt = performance.now(); })().catch((e) => { __w.world({ convertHold: false }); window.__errors.push('walk: ' + e); })"#,
            r#"=(window.__note = `long append ${window.__mvLong}, at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvTo?.toFixed(1)}, ready ${__mv.v().readyState}`) && window.__mvLong && performance.now() - window.__mvAt > 1500 && __mv.v().currentTime > window.__mvTo && __mv.v().currentTime < window.__mvTo + 10 && !__mv.v().paused && __mv.v().readyState >= 3"#),
        // a seek to where nothing is here, then back into what is here before its
        // stream has begun (the bar dragged on and back): the stream asked
        // for first never takes away the place the player went back to, and
        // it plays on without waiting. It cleared it, and a seek there
        // waited for good (PlayerScrub, "still seeking", 2026-12-21)
        s("PlayerSeekBackWhileStarting", r#"(async () => { const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__mvAt = 0; window.__mvBack = v.currentTime; await __w.world({ convertHold: true }); const b = v.buffered, gaps = []; let from = 0; for (let i = 0; i < b.length; i++) { gaps.push([from, b.start(i)]); from = b.end(i); } gaps.push([from, v.duration]); const g = gaps.sort((x, y) => (y[1] - y[0]) - (x[1] - x[0]))[0]; window.__mvAway = (g[0] + g[1]) / 2; v.currentTime = window.__mvAway; await pause(300); v.currentTime = window.__mvBack; await pause(700); window.__mvWaits = window.__mvStats.waiting; await __w.world({ convertHold: false }); window.__mvAt = performance.now(); })().catch((e) => { __w.world({ convertHold: false }); window.__errors.push('walk: ' + e); })"#,
            r#"=(window.__note = `away to ${window.__mvAway?.toFixed(1)} and back: at ${__mv.v().currentTime.toFixed(1)} of ${window.__mvBack?.toFixed(1)}, seeking ${__mv.v().seeking}, ready ${__mv.v().readyState}, ${window.__mvStats.waiting - window.__mvWaits} waits; ${(window.__movies.trace ?? []).slice(-12).join(' | ')}`) && window.__mvAt && window.__mvStats.waiting === window.__mvWaits && performance.now() - window.__mvAt > 3000 && !__mv.v().seeking && __mv.v().currentTime > window.__mvBack && __mv.v().currentTime < window.__mvBack + 10 && !__mv.v().paused && __mv.v().readyState >= 3"#),
        // forty seconds in, then closed: the title behind says where it
        // stopped, and Continue watching has it at once, without leaving
        s("PlayerStop", r#"(() => { document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); __mv.v().currentTime = 40; window.__mvAt = performance.now(); })()"#,
            r#"=(window.__note = `at ${__mv.v().currentTime.toFixed(1)}, ${__mv.v().paused ? 'paused' : 'playing'}, ready ${__mv.v().readyState}, length ${__mv.v().duration?.toFixed(1)} of ${window.__mvLen?.toFixed(1)}`) && performance.now() - window.__mvAt > 2000 && __mv.v().currentTime > 41 && __mv.v().currentTime < 45 && !__mv.v().paused && Math.abs(__mv.v().duration - window.__mvLen) < 1"#),
        s("PlayerClosedRibbon", "document.querySelector('.mv-player .mv-p-top button').click()",
            r#"=(window.__note = document.querySelector('.mv-t-actions .mv-btn.white')?.textContent) && !document.querySelector('.mv-player') && /^Resume at 0:4\d$/.test(document.querySelector('.mv-t-actions .mv-btn.white')?.textContent) && [...document.querySelectorAll('.mv-t-actions button')].some((b) => b.textContent === 'Start over') && document.querySelector('.mv-title .mv-progress')"#),
        s("PlayerContinueRow", "document.querySelector('.mv-t-close').click()",
            r#"=!document.querySelector('.mv-title') && [...document.querySelectorAll('.mv-shelf')].find((x) => x.querySelector('h2')?.textContent === 'Continue watching')?.querySelector('.mv-card[data-id="00000000000000000000000000000009"] .mv-progress')"#),
        // resumed from the title, with a TV now on the network; the sound as left
        s("PlayerResume", r#"__w.world({ tv: true }).then(() => { [...document.querySelectorAll('.mv-shelf')].find((x) => x.querySelector('h2')?.textContent === 'Continue watching').querySelector('.mv-card[data-id="00000000000000000000000000000009"]').click(); setTimeout(() => document.querySelector('.mv-t-actions .mv-btn.white').click(), 800); })"#,
            r#"=!__mv.v().paused && __mv.v().currentTime >= 39 && Math.abs(__mv.v().volume - 0.4) < 0.01 && !__mv.b('Play on a TV').hidden"#),
        // the choice stays chosen: English was the last, and the film opened
        // again has English on, with no one asking
        s("PlayerCaptionsRemembered", "",
            r#"=(window.__note = `opened again, shows "${document.querySelector('.mv-subs')?.textContent}", button ${__mv.b('Subtitles').ariaPressed}`) && __mv.b('Subtitles').ariaPressed === 'true' && /^eng line/.test(document.querySelector('.mv-subs')?.textContent ?? '')"#),
        // the controls are one set of icons: no text button, each named for those who hear it
        s("PlayerIconButtons", "", r#"=(() => { const bs = [...document.querySelectorAll('.mv-player .mv-c-row button, .mv-player .mv-p-top button')]; window.__note = bs.map((b) => `${b.getAttribute('aria-label')}${b.querySelector('.icon') ? '' : ' (no icon)'}${b.textContent.trim() ? ` "${b.textContent.trim()}"` : ''}`).join(', '); return bs.length >= 8 && bs.every((b) => b.querySelector('.icon') && b.textContent.trim() === '' && b.getAttribute('aria-label')) && ['Back 10 seconds', 'On 10 seconds', 'Subtitles', 'Speed', 'Whole screen', 'Close'].every((n) => bs.some((b) => b.getAttribute('aria-label') === n)); })()"#),
        // the keys of the players people know: j and l ten seconds, 0 to 9 a tenth of the film each,
        // < and > the speed, the arrows up and down the sound, c the captions, and the comma and the
        // full stop a frame at a time while it is paused
        s("PlayerKeys", r#"(async () => { try { const p = __mv.p(), v = __mv.v(), wait = (ms) => new Promise((r) => setTimeout(r, ms)), key = (k) => p.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true })), cc = () => __mv.b('Subtitles').ariaPressed; const r = {};
            if (v.paused) { __mv.b('Play').click(); await wait(400); }
            let t = v.currentTime; key('l'); await wait(1000); r.l = v.currentTime - t;
            t = v.currentTime; key('j'); await wait(1000); r.j = v.currentTime - t;
            key('5'); await wait(1500); r.five = v.currentTime / v.duration;
            key('2'); await wait(1500); r.two = v.currentTime / v.duration;
            const vol = v.volume; key('ArrowUp'); r.up = v.volume - vol; key('ArrowDown'); r.down = v.volume - vol;
            key('>'); r.fast = v.playbackRate; key('<'); r.slow = v.playbackRate;
            const on = cc(); key('c'); await wait(300); r.off = cc(); key('c'); await wait(300); r.on = cc(); r.was = on;
            key(' '); await wait(500); t = v.currentTime; key('.'); await wait(400); r.frame = v.currentTime - t; t = v.currentTime; key(','); await wait(400); r.frameBack = v.currentTime - t;
            key(' '); await wait(300); window.__keys = r; } catch (e) { window.__keys = { error: String(e) }; } })()"#,
            r#"=(() => { const r = window.__keys; if (!r) return false; window.__note = JSON.stringify(r); return !r.error && r.l > 8.5 && r.l < 12 && r.j < -7.5 && r.j > -11.5 && Math.abs(r.five - 0.5) < 0.04 && Math.abs(r.two - 0.2) < 0.04 && Math.abs(r.up - 0.05) < 0.011 && Math.abs(r.down) < 0.011 && r.fast === 1.25 && r.slow === 1 && r.was === 'true' && r.off === 'false' && r.on === 'true' && r.frame > 0.02 && r.frame < 0.15 && r.frameBack < -0.02 && r.frameBack > -0.15 && !__mv.v().paused; })()"#),
        // paused, the picture steps back behind the film's name, what is known of it and what it is
        // about; playing again with the pointer still, only the picture is left
        s("PlayerTitlePaused", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), look = () => { const n = document.querySelector('.mv-player .mv-now'), h = n?.querySelector('h2'), a = n?.querySelector('.about'), b = h?.getBoundingClientRect(); return { shown: !!n && getComputedStyle(n).display !== 'none', name: h?.textContent, size: h ? parseFloat(getComputedStyle(h).fontSize) : 0, facts: [...(n?.querySelectorAll('.facts span') ?? [])].map((x) => x.textContent), about: !!a && getComputedStyle(a).display !== 'none' && a.textContent.length > 0, seen: getComputedStyle(document.querySelector('.mv-controls')).opacity === '1', low: !!b && b.top > innerHeight / 2 && b.left < innerWidth / 4 }; }; __mv.b('Pause').click(); await wait(600); const paused = look(); __mv.b('Play').click(); await wait(300); const playing = look(); for (let i = 0; i < 60 && !__mv.p().classList.contains('idle'); i++) await wait(100); await wait(500); window.__now = { paused, playing, still: getComputedStyle(document.querySelector('.mv-controls')).opacity + getComputedStyle(document.querySelector('.mv-p-top')).opacity }; __mv.p().dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: 400, clientY: 300 })); })()"#,
            r#"=(() => { const n = window.__now; if (!n) return false; window.__note = JSON.stringify(n); return n.paused.name?.length > 2 && n.paused.size >= 26 && n.paused.facts.length >= 2 && /^\d{4}$/.test(n.paused.facts[0]) && n.paused.about && n.paused.seen && n.paused.low && !n.playing.shown && n.still === '00'; })()"#),
        // a finger: a tap shows and hides the controls and never pauses; two on a side jump ten seconds
        s("PlayerTouch", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), p = __mv.p(), v = __mv.v(), tap = (x) => { const at = { bubbles: true, clientX: innerWidth * x, clientY: innerHeight * 0.3 }; v.dispatchEvent(new PointerEvent('pointerdown', { ...at, pointerType: 'touch' })); v.dispatchEvent(new MouseEvent('click', at)); }; const r = {}; tap(0.5); await wait(400); r.hidden = p.classList.contains('idle'); tap(0.5); await wait(400); r.shown = !p.classList.contains('idle'); r.plays = !v.paused; let t = v.currentTime; tap(0.85); await wait(80); tap(0.85); await wait(1000); r.on = v.currentTime - t; t = v.currentTime; tap(0.15); await wait(80); tap(0.15); await wait(1000); r.back = v.currentTime - t; r.stillPlays = !v.paused; v.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse' })); window.__touch = r; })()"#,
            r#"=(() => { const r = window.__touch; if (!r) return false; window.__note = JSON.stringify(r); return r.hidden && r.shown && r.plays && r.stillPlays && r.on > 8.5 && r.on < 12.5 && r.back < -7 && r.back > -11.5; })()"#),
        // the pointer over the bar says the time it is over
        s("PlayerHoverTime", r#"(async () => { const bar = document.querySelector('.mv-player .mv-seek'), v = __mv.v(), r = bar.getBoundingClientRect(), x = r.left + r.width * 0.6; bar.dispatchEvent(new PointerEvent('pointermove', { bubbles: true, clientX: x, clientY: r.top + 4 })); await new Promise((d) => setTimeout(d, 150)); const h = document.querySelector('.mv-player .mv-hover'); const b = h?.getBoundingClientRect(); window.__hover = { text: h?.textContent, shown: !!h && getComputedStyle(h).opacity !== '0' && !h.hidden, left: b ? b.left + b.width / 2 : -1, x, want: v.duration * 0.6 }; bar.dispatchEvent(new PointerEvent('pointerleave', { bubbles: true })); await new Promise((d) => setTimeout(d, 200)); window.__hover.gone = !h || getComputedStyle(h).opacity === '0' || h.hidden; })()"#,
            r#"=(() => { const h = window.__hover; if (!h) return false; window.__note = JSON.stringify(h); const m = (h.text ?? '').match(/^(?:(\d+):)?(\d+):(\d+)$/); const secs = m ? (Number(m[1] ?? 0) * 3600 + Number(m[2]) * 60 + Number(m[3])) : -1; return h.shown && Math.abs(secs - h.want) < 2 && Math.abs(h.left - h.x) < 40 && h.gone; })()"#),
        // a skip is shown: a mark by the side it goes to, for a moment
        s("PlayerSkipMark", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)); __mv.b('On 10 seconds').click(); await wait(150); const m = document.querySelector('.mv-player .mv-mark'); window.__mark = { shown: !!m && getComputedStyle(m).opacity !== '0', right: !!m && m.classList.contains('fwd') && m.getBoundingClientRect().left > innerWidth / 2, text: m?.querySelector('.icon') ? 'icon' : m?.textContent.trim(), hidden: m?.getAttribute('aria-hidden') }; await wait(1300); const g = document.querySelector('.mv-player .mv-mark'); window.__mark.gone = !g; })()"#,
            r#"=(() => { const m = window.__mark; if (!m) return false; window.__note = JSON.stringify(m); return m.shown && m.right && m.text === 'icon' && m.hidden === 'true' && m.gone; })()"#),
        // the wheel over the picture is the sound, and says how loud
        s("PlayerWheelVolume", r#"(async () => { const p = __mv.p(), v = __mv.v(), wait = (ms) => new Promise((r) => setTimeout(r, ms)); const before = v.volume; p.dispatchEvent(new WheelEvent('wheel', { deltaY: -100, bubbles: true, cancelable: true })); await wait(150); const h = document.querySelector('.mv-player .mv-hud'); window.__wheel = { gain: v.volume - before, said: h?.textContent.trim(), shown: !!h && getComputedStyle(h).opacity !== '0' }; p.dispatchEvent(new WheelEvent('wheel', { deltaY: 100, bubbles: true, cancelable: true })); await wait(1800); window.__wheel.back = Math.abs(v.volume - before) < 0.011; window.__wheel.gone = !document.querySelector('.mv-player .mv-hud'); })()"#,
            r#"=(() => { const w = window.__wheel; if (!w) return false; window.__note = JSON.stringify(w); return Math.abs(w.gain - 0.05) < 0.011 && /^\d+%$/.test(w.said ?? '') && w.shown && w.back && w.gone; })()"#),
        // the speed: a menu of the usual ones
        s("PlayerSpeedMenu", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), v = __mv.v(); __mv.b('Speed').click(); await wait(250); const items = [...document.querySelectorAll('.mv-menu .item')].map((i) => i.textContent); const on = document.querySelector('.mv-menu .item[aria-checked=true]')?.textContent; [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === '1.5×')?.click(); await wait(250); window.__speed = { items, on, rate: v.playbackRate, closed: !document.querySelector('.mv-menu') }; __mv.b('Speed').click(); await wait(250); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === '1×')?.click(); await wait(250); window.__speed.after = v.playbackRate; })()"#,
            r#"=(() => { const s = window.__speed; if (!s) return false; window.__note = JSON.stringify(s); return ['0.5×', '0.75×', '1×', '1.25×', '1.5×', '2×'].every((x, i) => s.items[i] === x) && s.on === '1×' && s.rate === 1.5 && s.closed && s.after === 1; })()"#),
        // the picture waiting is shown by a spinner, but not at once: a jump that lands in a moment shows none
        s("PlayerSpinnerLate", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), v = __mv.v(), bar = document.querySelector('.mv-player .mv-seek'), spin = () => { const s = document.querySelector('.mv-player .mv-spin'); return !!s && getComputedStyle(s).opacity !== '0'; }; await __w.world({ convertHold: true }); const loaded = (t) => { for (let i = 0; i < v.buffered.length; i++) if (v.buffered.start(i) - 3 <= t && t < v.buffered.end(i) + 3) return true; return false; }; const to = [20, 60, 100, 140, 170].find((t) => !loaded(t) && Math.abs(t - v.currentTime) > 10) ?? 170; bar.value = String(Math.round(to)); bar.dispatchEvent(new Event('input', { bubbles: true })); await wait(150); const early = spin(); await wait(1100); const late = spin(); await __w.world({ convertHold: false }); for (let i = 0; i < 100 && (v.seeking || v.readyState < 3); i++) await wait(100); await wait(300); window.__spinner = { early, late, after: spin(), landed: !v.seeking }; })()"#,
            r#"=(() => { const s = window.__spinner; if (!s) return false; window.__note = JSON.stringify(s); return !s.early && s.late && !s.after && s.landed; })()"#),
        // the captions' look: the box behind the words, or an edge round them, or neither
        s("PlayerCaptionStyle", r#"(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)), p = __mv.p(), pick = async (label) => { __mv.b('Subtitles').click(); await wait(250); [...document.querySelectorAll('.mv-menu .bg button')].find((b) => b.getAttribute('aria-label') === label)?.click(); await wait(100); document.querySelector('.mv-menu') && __mv.b('Subtitles').click(); await wait(150); }; const css = async () => { while (!document.querySelector('.mv-subs span')) await wait(50); const c = getComputedStyle(document.querySelector('.mv-subs span')); return { bg: c.backgroundColor, shadow: c.textShadow }; }; const r = {}; await pick('Edge'); r.edge = [p.dataset.subsbg, await css()]; await pick('None'); r.none = [p.dataset.subsbg, await css()]; await pick('Box'); r.box = [p.dataset.subsbg, await css()]; window.__style = r; })()"#,
            r#"=(() => { const r = window.__style; if (!r) return false; window.__note = JSON.stringify(r); const clear = (c) => c === 'rgba(0, 0, 0, 0)' || c === 'transparent'; return r.edge?.[0] === 'edge' && clear(r.edge[1].bg) && r.edge[1].shadow !== 'none' && r.none?.[0] === 'none' && clear(r.none[1].bg) && r.none[1].shadow !== 'none' && r.box?.[0] === 'box' && !clear(r.box[1].bg); })()"#),
        // paused with every control showing, the TV's too, and a long film's
        // time held in place: the row fits the window here, and the layout
        // check after the step finds it fits at each size down to a phone's
        // (the Whole screen button was pushed past its edge, 2026-12-17). A
        // real window: the player's phone rules follow the window's width
        s("PlayerControlsFit", r#"(() => { __mv.b('Pause').click(); const t = document.querySelector('.mv-player .mv-time'), long = '1:14:48 / 1:58:02'; const hold = () => { if (t.textContent !== long) { t.textContent = long; t.title = long; } }; window.__mvHold = new MutationObserver(hold); window.__mvHold.observe(t, { childList: true, characterData: true, subtree: true }); hold(); setTimeout(() => document.querySelector('.mv-player .mv-volume').focus(), 300); })()"#,
            r#"=(() => { const p = __mv.p(), row = document.querySelector('.mv-c-row').getBoundingClientRect(), out = [...document.querySelectorAll('.mv-c-row > *')].filter((e) => !e.hidden && e.getBoundingClientRect().right > p.getBoundingClientRect().right + 1).map((e) => e.ariaLabel || e.className); window.__note = `${Math.round(row.width)} px row, past the edge: ${out.join(', ') || 'nothing'}`; return document.querySelector('.mv-player .mv-time').textContent === '1:14:48 / 1:58:02' && document.activeElement?.classList.contains('mv-volume') && __mv.v().paused && !__mv.b('Play on a TV').hidden && getComputedStyle(document.querySelector('.mv-controls')).opacity === '1' && !out.length; })()"#),
        s("PlayerControlsFitPlay", "window.__mvHold.disconnect(); __mv.b('Play').click()", "=!__mv.v().paused"),
        // past 95%: watched, and no longer to continue
        s("PlayerWatched", r#"(() => { const v = __mv.v(); v.currentTime = v.duration * 0.97; window.__mvAt = performance.now(); })()"#,
            r#"=performance.now() - window.__mvAt > 1500 && __mv.v().currentTime > __mv.v().duration * 0.965"#),
        s("PlayerWatchedClose", r#"(() => { document.querySelector('.mv-player .mv-p-top button').click(); setTimeout(() => document.querySelector('.mv-t-close')?.click(), 1500); })()"#,
            r#"=!document.querySelector('.mv-player') && !document.querySelector('.mv-title') && !document.querySelector('.mv-shelf .mv-card[data-id="00000000000000000000000000000009"] .mv-progress')"#),
        // a conversion that dies before its first picture: said, never a
        // black player waiting (its exit status in the note, its words in the log)
        s("PlayerConvertDies", r#"__w.world({ convertDies: true }).then(() => { __mv.card('.mv-shelf').click(); setTimeout(() => [...document.querySelectorAll('.mv-t-actions button')].find((b) => b.textContent === 'Play' || b.textContent.startsWith('Resume')).click(), 800); })"#,
            r#"=(window.__note = document.querySelector('.mv-player .mv-note')?.textContent) && /the conversion stopped: ffmpeg stopped before its first picture \(exit status: \d+\)/.test(window.__note)"#),
        // a conversion asked for ahead (the pointer resting on the bar) that fails after the click took it never fails the jump: asked again the ordinary way
        s("PlayerPreparedReopen", r#"(async () => { await __w.world({ convertDies: false, convertFails: 0, tv: true }); await __prep.reopen(); })()"#,
            r#"=!!document.querySelector('.mv-player') && !__mv.v().paused && !document.querySelector('.mv-player .mv-note')?.textContent"#),
        s("PlayerPreparedFails", r#"(async () => { const p = __prep; await __w.world({ convertFails: 1, moviesRtt: 500 }); const to = p.away(); p.rest(to); await p.wait(650); p.go(to); const ms = await p.landed(to); await __w.world({ convertFails: 0, moviesRtt: 0 }); window.__pf = { ms: Math.round(ms), said: document.querySelector('.mv-player .mv-note')?.textContent, playing: !__mv.v().paused && !__mv.v().error }; })()"#,
            r#"=(() => { const f = window.__pf; if (!f) return false; window.__note = JSON.stringify(f); return f.ms >= 0 && f.ms < 4000 && !f.said && f.playing; })()"#),
        // a box converts for others too: the pointer moving slowly along the bar starts no conversion after another
        s("PlayerPreparedPace", r#"(async () => { const p = __prep, c0 = await p.counts(); let most = 0; for (let i = 1; i <= 10; i++) { p.rest(i * 17); await p.wait(330); most = Math.max(most, (await p.counts()).running); } await p.wait(1500); const c1 = await p.counts(); window.__pace = { asked: c1.asked - c0.asked, most: most - c0.running, after: c1.running - c0.running }; })()"#,
            r#"=(() => { const x = window.__pace; if (!x) return false; window.__note = JSON.stringify(x); return x.asked <= 2 && x.most <= 1 && x.after <= 1; })()"#),
        // an error lets the one asked for ahead go at once
        s("PlayerPreparedGoesError", r#"(async () => { const p = __prep; await p.reopen(); const base = (await p.counts()).running; const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; await __w.world({ convertFails: 1 }); p.go(p.away(to)); await p.wait(1000); window.__pg = { base, resting, after: (await p.counts()).running, said: document.querySelector('.mv-player .mv-note')?.textContent }; await __w.world({ convertFails: 0 }); })()"#,
            r#"=(() => { const g = window.__pg; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === g.base + 1 && g.after <= g.base && !!g.said; })()"#),
        // casting lets it go at once
        s("PlayerPreparedGoesCast", r#"(async () => { const p = __prep; await p.reopen(); const base = (await p.counts()).running; const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; __mv.b('Play on a TV').click(); await p.wait(1000); window.__pc = { base, resting, after: (await p.counts()).running }; })()"#,
            r#"=(() => { const g = window.__pc; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === g.base + 1 && g.after <= g.base; })()"#),
        // the window is the TV's remote: a jump, a pause and a subtitle chosen go there, a pause made
        // with the TV's own remote shows here, and the film goes on here where the TV left it
        s("PlayerCasts", r#"(async () => { const p = __prep, st = () => p.ask({ do: 'castState' }), until = async (f) => { for (let i = 0; i < 100; i++) { if (await f()) return true; await p.wait(100); } return false; }; const c = window.__cast = {}; c.here = await until(() => __mv.v().paused && __mv.b('Play on a TV').ariaPressed === 'true'); p.go(100); c.jump = await until(async () => (await st()).at === 100); __mv.b('Subtitles').click(); await p.wait(300); [...document.querySelectorAll('.mv-menu .item')].find((i) => i.textContent === 'English').click(); c.sub = await until(async () => typeof (await st()).sub === 'number'); c.none = !document.querySelector('.mv-subs').textContent; __mv.b('Pause').click(); c.pause = await until(async () => !(await st()).playing); await p.wait(2300); await p.ask({ do: 'castControl', what: 'play' }); c.remote = await until(() => __mv.b('Pause')); __mv.b('Play on a TV').click(); c.back = await until(() => !__mv.v().paused && !__mv.v().seeking && __mv.v().currentTime >= 100 && __mv.v().currentTime < 115); c.off = (await st()).on === null; c.kept = __mv.b('Subtitles').ariaPressed === 'true'; c.done = true; })().catch((e) => window.__errors.push('walk: ' + e))"#,
            r#"=(() => { const c = window.__cast; window.__note = JSON.stringify(c); return c?.done && c.here && c.jump && c.sub && c.none && c.pause && c.remote && c.back && c.off && c.kept; })()"#),
        // closing the player, and next the lock (which ends the player), let it go at once
        s("PlayerPreparedGoesClose", r#"(async () => { const p = __prep; await p.reopen(); const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; document.querySelector('.mv-player .mv-p-top button').click(); await p.wait(1000); window.__pk = { resting, after: (await p.counts()).running, closed: !document.querySelector('.mv-player') }; })()"#,
            r#"=(() => { const g = window.__pk; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === 2 && g.after === 0 && g.closed; })()"#),
        s("PlayerPreparedGoesLock", r#"(async () => { const p = __prep; await p.reopen(); const to = p.away(); p.rest(to); await p.wait(1500); const resting = (await p.counts()).running; (await import('./screens/movies/movies.js')).forgetSession(); await p.wait(1000); window.__pl = { resting, after: (await p.counts()).running, closed: !document.querySelector('.mv-player') }; })()"#,
            r#"=(() => { const g = window.__pl; if (!g) return false; window.__note = JSON.stringify(g); return g.resting === 2 && g.after === 0 && g.closed; })()"#),
        s("PlayerDone", "window.__left = false; document.querySelector('.mv-player .mv-p-top button')?.click(); __w.world({ tv: false, moviesForget: true, convertDies: false }).then(() => import('./app.js')).then((a) => { a.go('home'); window.__left = !document.querySelector('.mv-card'); a.go('movies'); })", "=window.__left && document.querySelectorAll('.mv-card').length > 8 && !document.querySelector('.mv-player')"),
        // an iPhone's HEVC video plays in this window too
        s("VideoHevc", "(() => { window.__videoStarted = -1; import('./app.js').then((m) => m.go('photo', { view: 'timeline', id: '0'.repeat(60) + 'eeee', month: 202512, media: 1, tapped: performance.now() })); })()", "=(window.__note = `HEVC starts ${Math.round(window.__videoStarted)} ms, ${document.querySelector('.ph-stage video')?.videoWidth}x${document.querySelector('.ph-stage video')?.videoHeight} ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && document.querySelector('.ph-stage video').videoWidth === 1280"),
        // a file this window cannot play says so and offers the original
        s("VideoCannot", "import('./app.js').then((m) => m.go('photo', { view: 'timeline', id: '0'.repeat(60) + 'ffff', month: 202512, media: 1 }))", "=[...document.querySelectorAll('.ph-cannot button')].some((b) => b.textContent === 'Download') && document.querySelector('.ph-cannot p').textContent === \"This video can't play here yet.\""),
        s("VideoBack", "__w.click('.ph-act[aria-label=Back]'); setTimeout(() => __w.click('.ph-tile'), 600)", ".ph-stage img"),
        s("PhotoEdit", "__w.click('.ph-act[aria-label=Edit]')", "=document.querySelector('.ph-ed-src > img') && document.querySelector('.ph-dial') && document.querySelector('.ph-act[aria-label=\"Turn right\"]')"),
        // turned a quarter, reverted where it stands, and that undone too
        s("PhotoRevert", "(async () => { const frame = document.querySelector('.ph-ed-frame'), wide = () => frame.offsetWidth > frame.offsetHeight; const seen = [wide()]; for (const press of [() => __w.click('.ph-act[aria-label=\"Turn right\"]'), () => __w.click('.ph-act[aria-label=Reset]'), () => __w.click('.ph-act[aria-label=Undo]'), () => __w.click('.ph-act[aria-label=Undo]')]) { press(); await new Promise((done) => setTimeout(done, 50)); seen.push(wide()); } window.__reverted = seen.join(); })()", "=(window.__note = `wide: ${window.__reverted}`) && window.__reverted === 'true,false,true,false,true' && document.querySelector('.ph-ed-src > img') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // closed with a turn not saved: asked first, and kept as it was
        s("PhotoClose", "__w.click('.ph-act[aria-label=\"Turn right\"]'); __w.click('.ph-act[aria-label=Cancel]')", "=document.querySelector('.ph-edit') && [...document.querySelectorAll('.c-popup-foot c-button')].map((b) => b.textContent).join() === 'Save,Discard,Keep editing'"),
        s("PhotoCloseKept", "__w.click('.c-popup-foot c-button button', 'Keep editing'); __w.click('.ph-act[aria-label=Undo]')", "=document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // Escape is the same way out; the question's own Escape is Keep editing
        s("PhotoEditEscape", "(() => { __w.click('.ph-act[aria-label=\"Turn right\"]'); const press = () => document.body.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); press(); window.__asked = document.querySelector('.c-popup h2')?.textContent; press(); __w.click('.ph-act[aria-label=Undo]'); })()", "=document.querySelector('c-header').classList.contains('sub') && window.__asked === \"Save this photo's edits?\" && document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // Android's own back is that way out too; back again is Keep editing
        s("PhotoPhoneBack", "(() => { __w.click('.ph-act[aria-label=\"Turn right\"]'); const first = window.__back(); window.__asked = document.querySelector('.c-popup h2')?.textContent; window.__took = first && window.__back(); __w.click('.ph-act[aria-label=Undo]'); })()", "=window.__took === true && window.__asked === \"Save this photo's edits?\" && document.querySelector('.ph-edit') && !document.querySelector('.c-popup') && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the crop by hand: a corner drawn in cuts the photo and the frame then
        // fills the room, the rest of the photo dimmed round it; the photo is
        // dragged and zoomed under the frame; a shape holds the frame to it,
        // turning turns the crop too; and each is one step to undo
        s("PhotoCrop", "(async () => { window.__crop = null; const said = [], q = (s) => document.querySelector(s), wait = (n = 450) => new Promise((done) => setTimeout(done, n)); __w.click('.ph-ed-parts button', 'Crop'); await wait(100); const stage = q('.ph-ed-stage'), box = () => q('.ph-ed-frame').getBoundingClientRect(), all = () => q('.ph-ed-whole').getBoundingClientRect(), px = () => q('.ph-pixels').textContent.split(' × ').map(Number); const to = (type, x, y, o = {}) => stage.dispatchEvent(new PointerEvent(type, { clientX: x, clientY: y, pointerId: 1, pointerType: 'mouse', bubbles: true, ...o })); const near = (a, b, e = 3) => Math.abs(a - b) <= e, check = (name, ok, more = '') => { if (!ok) said.push(`${name} ${more}`); }; const [w, h] = px(), b0 = box(); check('handles', document.querySelectorAll('.ph-ed-cut i').length === 8 && getComputedStyle(q('.ph-ed-cut')).display === 'block'); to('pointerdown', b0.right, b0.bottom); to('pointermove', b0.left + b0.width * 0.8, b0.top + b0.height * 0.8); to('pointermove', b0.left + b0.width / 2, b0.top + b0.height * 0.75); check('under the hand', near(box().right, b0.left + b0.width / 2) && near(box().bottom, b0.top + b0.height * 0.75) && near(all().width, b0.width) && Number(getComputedStyle(q('.ph-ed-grid')).opacity) === 1, JSON.stringify(box())); to('pointerup', b0.left + b0.width / 2, b0.top + b0.height * 0.75); await wait(); const b1 = box(), s = stage.getBoundingClientRect(); check('cut', near(px()[0], w / 2, 4) && near(px()[1], h * 0.75, 4), px()); check('fills the room', near(b1.left - s.left, s.right - b1.right) && b1.height > b0.height * 0.9 && near(all().width, b1.width * 2, 6), JSON.stringify(b1)); const a1 = all(); to('pointerdown', b1.left + 100, b1.top + 100); to('pointermove', b1.left + 60, b1.top + 100); to('pointerup', b1.left + 60, b1.top + 100); await wait(); check('dragged under it', near(all().left, a1.left - 40) && near(box().left, b1.left) && near(px()[0], w / 2, 4), `${a1.left} ${all().left}`); for (let i = 0; i < 4; i++) stage.dispatchEvent(new WheelEvent('wheel', { deltaY: -60, clientX: b1.left + 50, clientY: b1.top + 50, bubbles: true, cancelable: true })); await wait(900); check('zoomed under it', px()[0] < w * 0.4 && near(box().width, b1.width) && near(px()[0] / px()[1], (w / 2) / (h * 0.75), 0.02), px()); __w.click('.ph-shapes [aria-label=Square]'); await wait(); check('square', near(px()[0], px()[1], 1) && near(box().width, box().height), px()); const b2 = box(); to('pointerdown', b2.left, b2.top + b2.height / 2); to('pointermove', b2.left + 50, b2.top + b2.height / 2); to('pointerup', b2.left + 50, b2.top + b2.height / 2); await wait(); check('stays square', near(px()[0], px()[1], 1), px()); __w.click('.ph-shapes [aria-label=\"16:9\"]'); await wait(); check('16:9', near(px()[0] / px()[1], 16 / 9, 0.02), px()); const wide = px(); __w.click('.ph-act[aria-label=\"Turn right\"]'); await wait(); check('turned with it', near(px()[0], wide[1], 1) && near(px()[1], wide[0], 1) && q('.ph-shapes [aria-label=\"16:9\"]').ariaPressed === 'true', px()); __w.click('.ph-act[aria-label=\"Turn the frame on its side\"]'); await wait(); check('on its side', near(px()[0] / px()[1], 16 / 9, 0.02), px()); __w.click('.ph-act[aria-label=Mirror]'); await wait(); let steps = 0; while (!q('.ph-act[aria-label=Undo]').disabled && steps < 20) { __w.click('.ph-act[aria-label=Undo]'); steps++; } await wait(100); check('undone', steps === 9 && px()[0] === w && px()[1] === h && near(box().width, b0.width), `${steps} steps, ${px()}`); window.__crop = said; })()", "=window.__crop && (window.__note = window.__crop.join('; ')) === ''"),
        // under another tab only the crop is seen, larger; back in Crop the rest
        // of the photo is round it again. It ends with no crop: the photo runs
        // past the window round one, and the layout is looked at after it
        s("PhotoCropKept", "(async () => { const q = (s) => document.querySelector(s), wait = () => new Promise((done) => setTimeout(done, 450)), stage = q('.ph-ed-stage'), b = q('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: b.left + b.width * x, clientY: b.top + b.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); for (const [x, y, u, v] of [[0, 0, 0.3, 0.2], [1, 1, 0.8, 0.9]]) { to('pointerdown', x, y); to('pointermove', u, v); to('pointerup', u, v); await wait(); } const px = q('.ph-pixels').textContent, over = []; for (const tab of ['Adjust', 'Crop']) { __w.click('.ph-ed-parts button', tab); await wait(); over.push(getComputedStyle(q('.ph-ed-frame')).overflow, getComputedStyle(q('.ph-ed-cut')).display, q('.ph-ed-whole').offsetWidth > q('.ph-ed-frame').offsetWidth * 1.2); } window.__kept = [...over, q('.ph-pixels').textContent === px, !q('.ph-act[aria-label=Undo]').disabled].join(' '); while (!q('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); })()", "=(window.__note = window.__kept) === 'hidden none true visible block true true true' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the dial goes by tenths of a degree, over a fine grid
        s("PhotoDial", "(() => { const d = document.querySelector('.ph-dial'); d.focus(); for (const key of ['ArrowRight', 'ArrowRight', 'ArrowRight']) d.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); window.__dial = [d.ariaValueNow, document.querySelector('.ph-ed-stage').classList.contains('turning'), /rotate\\(0.3deg\\)/.test(document.querySelector('.ph-ed-src').style.transform)].join(' '); setTimeout(() => { while (!document.querySelector('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); }, 700); })()", "=window.__dial === '0.3 true true' && document.querySelector('.ph-dial').ariaValueNow === '0' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // its four adjustments; the editor's controls are measured at each size
        // (walk_layout.js): none is pressed flat
        s("PhotoAdjust", "__w.click('.ph-ed-parts button', 'Adjust')", "=[...document.querySelectorAll('.ph-ed-strip .ph-act')].map((b) => b.ariaLabel).join() === 'Brightness,Contrast,Warmth,Saturation' && document.querySelectorAll('.ph-ed-strip c-slider input[type=range]').length === 1"),
        // each adjustment by its symbol, marked once it is not at 0; every tab
        // and tool a symbol with a tooltip; and the ways out never move,
        // whatever the tab
        s("PhotoEditorBar", "(async () => { const wrong = [], wait = () => new Promise((done) => setTimeout(done, 60)); const outs = () => ['Cancel', 'Undo', 'Redo', 'Reset'].map((n) => document.querySelector(`.ph-ed-top .ph-act[aria-label=${n}]`)).concat([...document.querySelectorAll('.ph-ed-top c-button')].filter((b) => b.textContent === 'Save')).map((b) => { const r = b.getBoundingClientRect(); return `${Math.round(r.left)},${Math.round(r.top)}`; }).join(' '); for (const name of ['Contrast', 'Saturation']) { __w.click(`.ph-ed-strip .ph-act[aria-label=${name}]`); const i = document.querySelector('.ph-ed-strip c-slider input'); if (!document.querySelector('.ph-ed-strip c-slider').textContent.includes(name)) wrong.push(`${name}: another slider`); i.value = '40'; i.dispatchEvent(new Event('input')); i.dispatchEvent(new Event('change')); await wait(); if (!document.querySelector(`.ph-act[aria-label=${name}]`).classList.contains('set')) wrong.push(`${name}: not marked`); } if (!/contrast\\(1.4\\) saturate\\(1.4\\)/.test(document.querySelector('.ph-ed-src').style.filter)) wrong.push(document.querySelector('.ph-ed-src').style.filter); const first = outs(); for (const tab of document.querySelectorAll('.ph-ed-parts button')) { tab.click(); await wait(); if (!tab.querySelector('.icon')) wrong.push(`${tab.textContent}: no symbol`); if (outs() !== first) wrong.push(`${tab.textContent}: ${outs()}, not ${first}`); for (const b of document.querySelectorAll('.ph-ed-strip .ph-act, .ph-ed-top .ph-act')) if (!b.title || !b.querySelector('.icon, .ph-shape, canvas')) wrong.push(`${b.ariaLabel}: no symbol or no tooltip`); } __w.click('.ph-ed-parts button', 'Adjust'); for (let i = 0; i < 2; i++) __w.click('.ph-act[aria-label=Undo]'); await wait(); if (document.querySelector('.ph-act.set')) wrong.push('undone, and still marked'); window.__bars = wrong; })()", "=window.__bars && (window.__note = window.__bars.join('; ')) === '' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the filters, each seen on a small picture of this photo as it is
        // adjusted; one picked is over the adjustments, by its strength, one
        // step each. (Their pixels cannot be read back, the photo comes by the
        // app's own scheme: what is drawn on each is watched instead.)
        s("PhotoFilters", "(async () => { window.__looks = null; const said = [], q = (s) => document.querySelector(s), wait = (n = 80) => new Promise((done) => setTimeout(done, n)), check = (name, ok, more = '') => { if (!ok) said.push(`${name} ${more}`); }; const look = () => q('.ph-ed-src').style.filter, slide = async (v) => { const i = q('.ph-ed-strip c-slider input'); i.value = v; i.dispatchEvent(new Event('input')); i.dispatchEvent(new Event('change')); await wait(); }; __w.click('.ph-ed-parts button', 'Adjust'); __w.click('.ph-ed-strip .ph-act[aria-label=Brightness]'); await slide('20'); const drawn = [], g = CanvasRenderingContext2D.prototype, draws = g.drawImage; g.drawImage = function (from, ...at) { drawn.push({ from: from.src ?? from, on: this.canvas }); return draws.call(this, from, ...at); }; const t = performance.now(); __w.click('.ph-ed-parts button', 'Filters'); const took = performance.now() - t; g.drawImage = draws; const tiles = [...document.querySelectorAll('.ph-look')]; check('ten of them', tiles.length === 10, tiles.length); check('this photo in each', drawn.length === 11 && drawn[0].from === q('.ph-ed-src > img').src && tiles.every((b, i) => drawn[i + 1].from === drawn[0].on && drawn[i + 1].on === b.querySelector('canvas')), drawn.length); check('adjusted too, no two alike', new Set(tiles.map((b) => b.querySelector('canvas').style.filter)).size === 10 && tiles.every((b) => b.querySelector('canvas').style.filter.startsWith('brightness(1.2)'))); check('none has no strength', q('.ph-ed-strip c-slider input').disabled); __w.click('.ph-look[aria-label=Mono]'); await wait(); check('over the adjustments', /^brightness\\(1.2\\).*grayscale\\(1\\)$/.test(look()), look()); await slide('50'); check('by its strength', /grayscale\\(0.5\\)$/.test(look()), look()); check('picked', q('.ph-look[aria-pressed=true]').ariaLabel === 'Mono' && !q('.ph-ed-strip c-slider input').disabled); __w.click('.ph-look[aria-label=\"No filter\"]'); await wait(); check('and off', !look().includes('grayscale'), look()); let steps = 0; while (!q('.ph-act[aria-label=Undo]').disabled && steps < 9) { __w.click('.ph-act[aria-label=Undo]'); steps++; } check('undone', steps === 4 && look().startsWith('brightness(1)'), steps); window.__took = Math.round(took); window.__looks = said; })()", "=window.__looks && (window.__note = `filters up in ${window.__took} ms ${window.__looks.join('; ')}`) && !window.__looks.length"),
        // the eyedropper's glass, and the colour it took and copied (the walk's
        // press is no person's, which the clipboard asks for: what is written is read here)
        s("PhotoDropper", "(async () => { window.__copied = ''; Object.defineProperty(navigator, 'clipboard', { configurable: true, value: { write: async ([item]) => { window.__copied = await (await item.getType('text/plain')).text(); } } }); __w.click('.ph-ed-parts button', 'Markup'); __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type) => document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * 0.3, clientY: r.top + r.height * 0.4, pointerId: 1, pointerType: 'mouse', bubbles: true })); to('pointermove'); while (!/^#/.test(document.querySelector('.ph-lens span').textContent)) await new Promise((done) => setTimeout(done, 10)); window.__glass = document.querySelector('.ph-lens span').textContent; to('pointerdown'); to('pointerup'); })()", "=/^#[0-9A-F]{6}$/.test(window.__glass ?? '') && window.__copied === window.__glass && (window.__told ||= document.querySelector('.ph-ed-waits').textContent === `${window.__glass} copied`) && !document.querySelector('.ph-lens') && (() => { __w.click('.ph-chip'); const took = document.querySelector('.c-col-numbers input[aria-label=HEX]')?.value; __w.click('.ph-chip'); return took === window.__glass; })()"),
        // drawn, moved, its colour typed, saved for the account, deleted, undone;
        // Revert takes the words being typed too
        s("PhotoMarkup", "(async () => { window.__marked = null; const wait = (n) => new Promise((done) => setTimeout(done, n)); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); const key = (key, o = {}) => stage.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, ...o })); const px = (x, y) => { const c = document.querySelector('.ph-mark'), b = c.getBoundingClientRect(); return [...c.getContext('2d').getImageData(Math.round((r.left + r.width * x - b.left) * devicePixelRatio), Math.round((r.top + r.height * y - b.top) * devicePixelRatio), 1, 1).data].join(); }; __w.click('.ph-mk [aria-label=Rectangle]'); to('pointerdown', 0.2, 0.2); to('pointermove', 0.4, 0.4); to('pointerup', 0.4, 0.4); __w.click('.ph-mk [aria-label=Select]'); to('pointerdown', 0.2, 0.3); to('pointermove', 0.3, 0.3); to('pointerup', 0.3, 0.3); __w.click('.ph-chip'); const hex = document.querySelector('.c-col-numbers input[aria-label=HEX]'); hex.value = '#1D5C42'; hex.dispatchEvent(new Event('change')); __w.click('.c-col-add'); const kept = document.querySelectorAll('.c-col-saved input').length; __w.click('.ph-chip'); key('Escape'); await wait(50); const moved = px(0.3, 0.3), left = px(0.2, 0.3); to('pointerdown', 0.3, 0.3); to('pointerup', 0.3, 0.3); key('Delete'); await wait(50); const gone = px(0.3, 0.3); key('z', { ctrlKey: true }); await wait(50); const back = px(0.3, 0.3); __w.click('.ph-mk [aria-label=Text]'); to('pointerdown', 0.5, 0.5); document.querySelector('.ph-words').value = 'typing'; __w.click('.ph-act[aria-label=Reset]'); await wait(50); const c = document.querySelector('.ph-mark'), clear = !c.getContext('2d').getImageData(0, 0, c.width, c.height).data.some((v) => v); window.__marked = [moved, left, gone, back, kept, clear].join(' '); while (!document.querySelector('.ph-act[aria-label=Undo]').disabled) __w.click('.ph-act[aria-label=Undo]'); })()", "=(window.__note = `marks: ${window.__marked}`) && window.__marked === '29,92,66,255 0,0,0,0 0,0,0,0 29,92,66,255 1 true'"),
        // the colour menu with six colours saved, all of it inside the stage:
        // taller than a low window, it scrolls and nothing in it is pressed
        // flat (walk_layout.js); then removed again
        // a line, a blur and the eraser, by the pointer as a hand does it: the
        // blur is a pane of the photo over just that part, the eraser cuts the
        // line in two and takes the blur whole, and each is one step to undo
        s("PhotoMarkupMore", "(async () => { window.__more = null; const wait = () => new Promise((done) => setTimeout(done, 60)); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); const drag = async (tool, ...at) => { __w.click(`.ph-mk [aria-label=${tool}]`); to('pointerdown', ...at[0]); for (const p of at.slice(1)) to('pointermove', ...p); to('pointerup', ...at.at(-1)); await wait(); }; const inked = (x, y) => { const c = document.querySelector('.ph-mark'), b = c.getBoundingClientRect(); return c.getContext('2d').getImageData(Math.round((r.left + r.width * x - b.left) * devicePixelRatio), Math.round((r.top + r.height * y - b.top) * devicePixelRatio), 1, 1).data[3] > 0; }; const panes = () => document.querySelectorAll('.ph-blur').length, said = []; await drag('Line', [0.1, 0.3], [0.9, 0.3]); said.push(inked(0.2, 0.3), inked(0.5, 0.3)); await drag('Blur', [0.4, 0.5], [0.6, 0.8]); const p = document.querySelector('.ph-blur').getBoundingClientRect(); said.push(Math.abs(p.left - r.left - r.width * 0.4) < 2 && Math.abs(p.width - r.width * 0.2) < 2 && Math.abs(p.height - r.height * 0.3) < 2, /blur\\([\\d.]+px\\)/.test(document.querySelector('.ph-blur > div').style.filter), document.querySelector('.ph-chip').disabled); await drag('Eraser', [0.5, 0.2], [0.5, 0.6]); said.push(inked(0.2, 0.3), inked(0.5, 0.3), inked(0.8, 0.3), panes()); __w.click('.ph-act[aria-label=Undo]'); await wait(); said.push(inked(0.5, 0.3), panes()); for (let i = 0; i < 2; i++) __w.click('.ph-act[aria-label=Undo]'); await wait(); said.push(inked(0.2, 0.3), panes()); __w.click('.ph-mk [aria-label=Pen]'); window.__more = said.join(' '); })()", "=(window.__note = window.__more) === 'true true true true true true false true 0 true 1 false 0' && document.querySelector('.ph-act[aria-label=Undo]').disabled"),
        // the eyedropper stands beside the colour, to be seen without opening it
        s("PhotoMarkupTools", "", "=[...document.querySelectorAll('.ph-mk .ph-act')].map((b) => b.ariaLabel).join() === 'Select,Pen,Highlighter,Arrow,Line,Rectangle,Ellipse,Text,Blur,Eraser,Pick a colour from the photo,Delete' && document.querySelector('.ph-chip').nextElementSibling.ariaLabel === 'Pick a colour from the photo' && !document.querySelector('.c-col-numbers')"),
        // the editor at every size of window, tab by tab: nothing stands in
        // Monty's corner or on another control, nothing is squashed or cut,
        // and the photo keeps a place to be seen. Looked at as the window
        // takes each size (SIZES), so the last step has them all
        s("PhotoRoomCrop", "(() => { window.__room = {}; const look = () => { const said = [], w = innerWidth, h = innerHeight, box = (e) => e.getBoundingClientRect(), row = document.querySelector('.ph-looks')?.getBoundingClientRect(); const all = [...document.querySelectorAll('.ph-edit button, .ph-edit input:not([type=range]), .ph-edit c-slider')].filter((e) => e.offsetParent && !(row && e.closest('.ph-looks') && (box(e).right > row.right || box(e).left < row.left))); const name = (e) => e.ariaLabel || e.textContent.trim() || e.localName; const meet = (a, b) => Math.min(a.right, b.right) - Math.max(a.left, b.left) > 1 && Math.min(a.bottom, b.bottom) - Math.max(a.top, b.top) > 1; const his = { left: w - 86, right: w, top: h - 72, bottom: h - 20 }; all.forEach((e, i) => { const r = box(e); if (meet(r, his)) said.push(`${name(e)} is under Monty`); if (r.left < -1 || r.right > w + 1 || r.bottom > h + 1) said.push(`${name(e)} is cut by the window`); if (e.localName === 'button' && (r.width < 30 || r.height < 30 || e.scrollWidth > e.clientWidth + 1)) said.push(`${name(e)} is squashed: ${Math.round(r.width)}x${Math.round(r.height)}`); for (const o of all.slice(i + 1)) if (!e.contains(o) && !o.contains(e) && meet(r, box(o))) said.push(`${name(e)} on ${name(o)}`); }); const f = box(document.querySelector('.ph-ed-frame')); if (f.height < 90) said.push(`the photo is ${Math.round(f.height)} high`); window.__room[`${window.__roomTab} ${w}x${h}`] = said.join(', '); }; window.__roomLook = () => requestAnimationFrame(() => requestAnimationFrame(look)); addEventListener('resize', window.__roomLook); window.__roomAt = (tab) => { window.__roomTab = tab; __w.click('.ph-ed-parts button', tab); window.__roomLook(); }; window.__roomAt('Crop'); })()", "=Object.keys(window.__room).length === 1"),
        s("PhotoRoomAdjust", "window.__roomAt('Adjust')", "=window.__roomTab === 'Adjust' && document.querySelector('.ph-ed-strip c-slider')"),
        s("PhotoRoomFilters", "window.__roomAt('Filters')", "=window.__roomTab === 'Filters' && document.querySelector('.ph-looks')"),
        s("PhotoRoomMarkup", "window.__roomAt('Markup'); __w.click('.ph-mk [aria-label=Text]')", "=document.querySelector('.ph-mk [aria-label=Text]')?.ariaPressed === 'true'"),
        s("PhotoRoom", "removeEventListener('resize', window.__roomLook); __w.click('.ph-mk [aria-label=Select]')", "=(() => { const seen = Object.entries(window.__room), wrong = seen.filter(([, said]) => said), sizes = (tab) => seen.filter(([at]) => at.startsWith(tab)).length; window.__note = `${seen.length} looked at; ${wrong.map((x) => x.join(': ')).join('; ')}`; return !wrong.length && document.querySelector('.ph-mk [aria-label=Select]')?.ariaPressed === 'true' && ['Crop', 'Adjust', 'Filters', 'Markup'].every((tab) => sizes(tab) >= 6); })()"),
        s("PhotoColour", "(async () => { __w.click('.ph-chip'); const hue = document.querySelector('.c-col-rail.hue'); for (let i = 0; i < 6; i++) { hue.value = String(20 + i * 50); hue.dispatchEvent(new Event('input')); hue.dispatchEvent(new Event('change')); __w.click('.c-col-add'); document.activeElement.blur(); } __w.click('.c-colour c-tabs button', 'HSL'); await new Promise((done) => setTimeout(done, 100)); const m = document.querySelector('.c-colour').getBoundingClientRect(), st = document.querySelector('.ph-ed-stage').getBoundingClientRect(); window.__menu = [m.top - st.top, st.bottom - m.bottom].map(Math.round); })()", "=(window.__note = `menu ${window.__menu} px inside the stage`) && window.__menu?.every((n) => n >= 0) && document.querySelectorAll('.c-col-saved > div').length >= 6 && document.querySelectorAll('.c-col-numbers input').length === 4"),
        s("PhotoColourGone", "(async () => { while (document.querySelector('.c-col-x')) { __w.click('.c-col-x'); } __w.click('.ph-chip'); })()", "=!document.querySelector('.c-colour') && delete navigator.clipboard"),
        // the other tools as they are in hand, for the check of every control's
        // height at each size: words being typed, then a mark picked with the
        // eyedropper on
        s("PhotoTyping", "(() => { __w.click('.ph-mk [aria-label=Text]'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent('pointerdown', { clientX: r.left + r.width * 0.2, clientY: r.top + r.height * 0.3, pointerId: 1, pointerType: 'mouse', bubbles: true })); const words = document.querySelector('.ph-words'); words.value = 'Lake'; words.dispatchEvent(new Event('input')); })()", "=document.querySelector('.ph-words')?.value === 'Lake' && document.querySelector('.ph-mk c-slider').textContent.includes('Size')"),
        s("PhotoPicked", "(() => { const words = document.querySelector('.ph-words'); words.value = ''; words.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); const stage = document.querySelector('.ph-ed-stage'), r = document.querySelector('.ph-ed-frame').getBoundingClientRect(); const to = (type, x, y) => stage.dispatchEvent(new PointerEvent(type, { clientX: r.left + r.width * x, clientY: r.top + r.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); __w.click('.ph-mk [aria-label=Ellipse]'); to('pointerdown', 0.2, 0.2); to('pointermove', 0.4, 0.4); to('pointerup', 0.4, 0.4); __w.click('.ph-mk [aria-label=Select]'); to('pointerdown', 0.2, 0.3); to('pointerup', 0.2, 0.3); __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); })()", "=!document.querySelector('.ph-words') && !document.querySelector('.ph-mk [aria-label=Delete]').disabled && document.querySelector('.ph-ed-stage').classList.contains('picking')"),
        s("PhotoPickedGone", "(() => { __w.click('.ph-mk .ph-act[aria-label=\"Pick a colour from the photo\"]'); __w.click('.ph-mk [aria-label=Delete]'); })()", "=document.querySelector('.ph-mk [aria-label=Delete]').disabled && !document.querySelector('.ph-lens')"),
        // words placed in the editor export as the editor drew them: its own
        // canvas (over white) against the device's export of the saved recipe
        // (photos-render's `edited`, on a white picture of the same size).
        // Both are the device's renderer, so only the export's JPEG differs
        // The device draws the words within 2 ms (its own time on a CPU,
        // reported with them), and they are on the page within 100 ms of
        // asking, as every interaction here: the trip there and back waits
        // on the page's painting, which a runner with no GPU does in
        // software. The steps between wait on what they need (the words
        // drawn, the save made), never on a set time
        s("PhotoEditText", "(async () => { window.__textDiff = null;\
            __w.click('.ph-mk [aria-label=Text]');\
            const mark = document.querySelector('.ph-mark'); const r = document.querySelector('.ph-ed-frame').getBoundingClientRect();\
            const [bx, by] = [r.left - mark.getBoundingClientRect().left, r.top - mark.getBoundingClientRect().top].map((n) => Math.round(n * devicePixelRatio));\
            document.querySelector('.ph-ed-stage').dispatchEvent(new PointerEvent('pointerdown', { clientX: r.left + r.width * 0.08, clientY: r.top + r.height * 0.55, pointerId: 1, pointerType: 'mouse', bubbles: true }));\
            const words = document.querySelector('.ph-words'); words.value = 'Lake house, AVA 2025';\
            words.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));\
            document.querySelector('.ph-ed-stage').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));\
            await new Promise((done) => setTimeout(done, 50));\
            while ((window.__wordsDrawn ?? 0) < (window.__wordsAsked ?? 0)) await new Promise((done) => setTimeout(done, 10));\
            const [W, H] = [r.width, r.height].map((n) => Math.round(n * devicePixelRatio));\
            const over = (draw) => { const c = document.createElement('canvas'); c.width = W; c.height = H; const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, W, H); draw(g); return c; };\
            const png = (c) => c.toDataURL('image/png').split(',')[1];\
            const reference = over((g) => g.drawImage(mark, -bx, -by));\
            __w.click('.ph-ed-top c-button button', 'Save');\
            while (document.querySelector('.ph-edit')) await new Promise((done) => setTimeout(done, 10));\
            const got = await window.__TAURI__.core.invoke('photos', { action: { do: 'walkTextExport', original: png(over(() => {})), reference: png(reference) } });\
            const bytes = Uint8Array.from(atob(got.export), (c) => c.charCodeAt(0));\
            const made = await createImageBitmap(new Blob([bytes], { type: 'image/jpeg' }));\
            const exported = over((g) => g.drawImage(made, 0, 0));\
            const a = reference.getContext('2d').getImageData(0, 0, W, H).data, b = exported.getContext('2d').getImageData(0, 0, W, H).data;\
            let ink = 0, inkA = 0, inkB = 0, sum = 0, far = 0;\
            for (let i = 0; i < a.length; i += 4) {\
              const da = Math.max(255 - a[i], 255 - a[i + 1], 255 - a[i + 2]) > 16, db = Math.max(255 - b[i], 255 - b[i + 1], 255 - b[i + 2]) > 16;\
              if (!da && !db) continue;\
              const d = Math.max(Math.abs(a[i] - b[i]), Math.abs(a[i + 1] - b[i + 1]), Math.abs(a[i + 2] - b[i + 2]));\
              ink++; inkA += da; inkB += db; sum += d; far += d > 96;\
            }\
            window.__textDiff = { ink, inkA, inkB, mean: sum / Math.max(1, ink), far: far / Math.max(1, ink), size: `${W}x${H}` };\
          })().catch((e) => window.__errors.push('walk: ' + e))",
          "=(window.__note = `text export ${JSON.stringify(window.__textDiff)}, words drawn by the device in ${window.__wordsRenderMs?.toFixed(2)} ms, on the page ${Math.round(window.__wordsMs)} ms after asking`) && window.__textDiff && window.__textDiff.inkA > 2000 && Math.abs(window.__textDiff.inkB / window.__textDiff.inkA - 1) < 0.1 && window.__textDiff.mean < 12 && window.__textDiff.far < 0.01 && window.__wordsRenderMs > 0 && window.__wordsRenderMs < 2 && window.__wordsMs < 100"),
        // a rectangle, a line and a blur, then the photo cropped, straightened or
        // turned, and saved: the export is what the editor showed; opened again
        // and that undone, all three are where they were drawn
        s("PhotoMarksCropped", CROP_MARKS, "=(window.__note = window.__cropped)?.startsWith('all as drawn')"),
        // A large import running (the real library adding 12-megapixel
        // photos): Photos still paints its first screen under 100 ms, says
        // how far the import is, and shows the photos it brings with no
        // empty places between months
        // nothing kept on this device: the first screen's packs read from
        // the boxes as they are drawn, the visible screen first
        s("PhotosFirstPaintCold", "__w.world({ photosCold: true }); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 1500)", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms with nothing kept, each month's tiles read from the boxes (opened at ${Math.round(window.__photos.opened)}, ${window.__photos.asked} tiles asked)`) && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0 && window.__photos.first < 100"),
        s("PhotosImportPaint", "__w.world({ photosCold: false, photosImport: true }); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 1500)", "=(window.__note = `first paint ${Math.round(window.__photos.first)} ms during an import (opened at ${Math.round(window.__photos.opened)}, longest frame gap ${Math.round(window.__photos.gap)}), ${document.querySelector('.ph-note')?.textContent}`) && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos.first >= 0 && window.__photos.first < 100 && /^Importing/.test(document.querySelector('.ph-note')?.textContent ?? '')"),
        s("PhotosImportGaps", "(() => { window.__gapsAt = -1; const start = document.querySelector('.ph-count').textContent; const look = () => { const now = document.querySelector('.ph-count').textContent; if (now === start || !now.startsWith((12 * 300 + 21).toLocaleString())) return setTimeout(look, 200); window.__gapsAt = 0; }; look(); __w.world({ photosArrive: true }); })()", "=(() => { const sc = document.querySelector('.ph-scroll'); const heads = [...sc.querySelectorAll('.ph-month')]; const h = heads.find((e) => e.offsetTop === window.__photos.months?.[1]); if (window.__gapsAt < 0 || !h) { const at = window.__photos.months?.[1]; if (window.__gapsAt >= 0 && at > 0) sc.scrollTop = Math.max(0, at - sc.clientHeight / 2); window.__note = `looking: ${document.querySelector('.ph-count')?.textContent}, ${heads.length} months and ${sc.querySelectorAll('.ph-row').length} rows near, at ${Math.round(sc.scrollTop)} of ${sc.scrollHeight}`; return false; } const rows = [...sc.querySelectorAll('.ph-row')].sort((a, b) => a.offsetTop - b.offsetTop); const full = Math.max(...rows.map((r) => r.children.length)); const empty = rows.filter((r) => r.children.length === 0).length; const short = rows.filter((r, i) => r.children.length < full && rows[i + 1] && rows[i + 1].offsetTop === r.offsetTop + r.offsetHeight).length; const above = rows.filter((r) => r.offsetTop < h.offsetTop).pop(); const space = above ? h.offsetTop - (above.offsetTop + above.offsetHeight) : -1; window.__note = `${document.querySelector('.ph-count').textContent}, ${rows.length} rows near, ${empty} empty, ${short} short inside a month, ${space} px between a month's last row and the next month`; return rows.length > 0 && empty === 0 && short === 0 && space === 0; })()"),
        // the device cannot answer: the grid as last read stays, with a quiet word
        s("PhotosOpenFails", "__w.world({ photosOpenFails: true, photosImport: false }); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600)", "=(window.__note = `${document.querySelectorAll('.ph-tile :is(canvas, img)').length} photos shown, ${document.querySelector('.ph-note')?.textContent}`) && document.querySelector('.ph-head h1')?.textContent === 'Photos' && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && document.querySelector('.ph-note')?.textContent === 'Not up to date'"),
        s("PhotosImportDone", "__w.world({ photosOpenFails: false })", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && document.querySelector('.ph-note')?.textContent === ''"),
        // a month whose newest photos and videos have no picture the grid
        // can draw (videos, HEIC: David's library, 2026-12-14, a screen of
        // empty space under its first month): each drawn as what it is,
        // nothing on screen left empty
        s("PhotosNoTiles", "__w.world({ photosNoTiles: true }).then(() => import('./screens/photos/photos.js')).then((m) => { m.forgetSession(); m.forgetMonths(); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600); })", "=(() => { const sc = document.querySelector('.ph-scroll'); if (!sc || sc.scrollTop > 0) return false; const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom; }); const none = on.filter((t) => t.classList.contains('none')); window.__note = `${on.length} tiles on screen, ${none.length} without a picture`; return on.length > 10 && none.length > 10 && on.every((t) => t.querySelector('canvas, img') || (t.classList.contains('none') && getComputedStyle(t).backgroundColor !== 'rgba(0, 0, 0, 0)' && t.querySelector('.icon'))) && none.some((t) => t.querySelector('.ph-dur')); })()"),
        s("PhotosNoTilesDone", "__w.world({ photosNoTiles: false }).then(() => import('./screens/photos/photos.js')).then((m) => { m.forgetSession(); m.forgetMonths(); __w.click('.ph-nav button', 'Favourites'); setTimeout(() => __w.click('.ph-nav button', 'Photos'), 600); })", "=document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && !document.querySelector('.ph-tile.none')"),
        // search, as one types on the same page: the words found, a suggestion taken, a photo and back
        s("PhotosSearch", "(() => { const f = document.querySelector('c-header .search input'); f.focus(); __w.type('c-header .search input', 'dec'); })()", "=document.querySelector('.ph-head h1').textContent === '“dec”' && document.querySelector('.ph-count').textContent === '40 photos' && document.querySelectorAll('.ph-tile :is(canvas, img)').length >= 20 && [...document.querySelectorAll('.ph-suggest button')].map((b) => b.dataset.search).join() === 'December 2025,Decorating' && document.activeElement === document.querySelector('c-header .search input') && document.activeElement.placeholder === 'Search photos'"),
        s("PhotosSearchSuggested", "document.querySelector('.ph-suggest button').click()", "=document.querySelector('.ph-head h1').textContent === '“December 2025”' && document.querySelector('c-header .search input').value === 'December 2025' && document.activeElement === document.querySelector('c-header .search input') && !document.querySelector('.ph-suggest button')"),
        s("PhotosSearchPhoto", "document.querySelector('.ph-tile').click()", "=document.querySelector('.ph-viewer .ph-pic img')?.naturalWidth > 0"),
        s("PhotosSearchBack", "document.querySelector('.ph-bar button').click()", "=document.querySelector('.ph-head h1')?.textContent === '“December 2025”' && document.querySelector('c-header .search input').value === 'December 2025' && document.querySelectorAll('.ph-tile').length >= 20"),
        s("PhotosSearchNone", "__w.type('c-header .search input', 'zebra')", "=document.querySelector('.ph-sizer .empty')?.textContent === 'Nothing found' && !document.querySelector('.ph-tile')"),
        s("PhotosSearchCleared", "__w.type('c-header .search input', '')", "=document.querySelector('.ph-head h1').textContent === 'Photos' && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && !document.querySelector('.ph-suggest button')"),
        s("PhotoAlbums", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Photos'), 300); setTimeout(() => __w.click('.ph-nav button', 'Albums'), 900)", "=document.querySelectorAll('.ph-album:not([data-album])').length === 2 && document.querySelector('.ph-cover img')"),
        // shared albums (photos.md, Sharing): the list, an album, a photo,
        // adding and taking out photos, and who sees it, each timed
        s("SharedAlbums", "", "=(window.__note = `shared covers ${Math.round(window.__albums.first)} ms`) && document.querySelector('.ph-album[data-album] .ph-cover img') && window.__albums.first >= 0 && window.__albums.first < 100"),
        s("SharedOpen", "__w.click('.ph-album[data-album]')", "=(window.__note = `album paint ${Math.round(window.__shared.first)} ms`) && document.querySelectorAll('.ph-sq img').length >= 12 && window.__shared.first >= 0 && window.__shared.first < 100"),
        s("SharedPhoto", "(() => { window.__sp = -1; const t = performance.now(); __w.click('.ph-sq'); const tick = () => { if (document.querySelector('.ph-shared-stage img')) window.__sp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()", "=(window.__note = `shared photo ${Math.round(window.__sp)} ms`) && window.__sp >= 0 && window.__sp < 100"),
        // a shared video plays as the library's do, from the adder's copy by
        // ranges, under 300 ms (photos.md, Browsing)
        s("SharedVideo", "(() => { window.__videoStarted = -1; __w.click('.ph-shared-view .ph-next'); })()", "=(window.__note = `shared video starts ${Math.round(window.__videoStarted)} ms ${document.querySelector('.ph-cannot')?.dataset.why ?? ''}`) && window.__videoStarted >= 0 && window.__videoStarted < 300 && document.querySelector('.ph-shared-stage video')"),
        // its arrows are the photo view's: they point apart, white on a dark
        // disc at the photo's sides, and the first photo has none before it
        s("SharedArrows", "(async () => { window.__arrows = null; const wait = () => new Promise((done) => setTimeout(done, 300)); const said = [], one = (n) => document.querySelector(`.ph-shared-view .ph-act[aria-label=${n}]`); __w.click('.ph-shared-view .ph-next'); await wait(); const view = document.querySelector('.ph-shared-view').getBoundingClientRect(); const way = (b) => { let x = 1; for (let e = b.querySelector('.icon'); e !== b.parentElement; e = e.parentElement) { const t = getComputedStyle(e).transform; if (t !== 'none') x *= new DOMMatrix(t).a; } return x; }; const [back, on] = ['Previous', 'Next'].map(one), [b, n] = [back, on].map((e) => e.getBoundingClientRect()); if (way(back) !== 1 || way(on) !== -1) said.push(`they point ${way(back)} and ${way(on)}`); for (const e of [back, on]) { const s = getComputedStyle(e); if (s.backgroundColor !== 'rgba(15, 31, 51, 0.7)' || s.color !== 'rgb(255, 255, 255)' || s.opacity !== '1') said.push(`${e.ariaLabel}: ${s.color} on ${s.backgroundColor}`); } if (Math.abs((b.left - view.left) - (view.right - n.right)) > 1 || Math.abs(b.top - n.top) > 1 || n.right > view.right) said.push('not side by side'); const albums = document.querySelector('.ph-head .ph-act[aria-label=Albums]'); if (getComputedStyle(albums).color !== getComputedStyle(document.querySelector('.ph-head h1')).color) said.push(`back to Albums is ${getComputedStyle(albums).color}`); for (let i = 0; i < 2; i++) { one('Previous').click(); await wait(); } if (!one('Previous').hidden || one('Next').hidden) said.push('one before the first'); for (let i = 0; i < 2; i++) { one('Next').click(); await wait(); } window.__arrows = said; })()", "=window.__arrows && (window.__note = window.__arrows.join('; ')) === '' && document.querySelector('.ph-shared-stage img')"),
        s("SharedAdd", "(async () => { window.__whole = ''; const tool = (text) => __w.press('.ph-tools-row .ph-btn', text); await tool('Back to album'); await tool('Add photos'); await __w.press('.ph-sq'); window.__squares = [document.querySelectorAll('.ph-sq').length, document.querySelectorAll('.ph-sq img').length, (await import('./screens/photos/photos.js')).tileStats.thumbsMost]; document.querySelectorAll('.ph-sq')[1].click(); await tool('Add 2 photos'); await __w.press('.ph-whole'); window.__whole = document.querySelector('.ph-whole').textContent; await tool('Add without the blur'); })()", "=(window.__note = `to pick from ${window.__squares[0]}, drawn ${window.__squares[1]}, ${window.__squares[2]} at once`) && window.__squares[0] > 300 && window.__squares[1] < window.__squares[0] / 2 && window.__squares[2] <= 6 && window.__whole.startsWith('One of these photos has a blur.') && document.querySelector('.ph-count')?.textContent.startsWith('62 photos') && document.querySelectorAll('.ph-sq').length === 62"),
        s("SharedRemove", "__w.click('.ph-tools-row .ph-btn', 'Select'); setTimeout(() => { document.querySelector('.ph-sq').click(); __w.click('.ph-tools-row .ph-btn', 'Remove 1 from album'); }, 300)", "=document.querySelector('.ph-count')?.textContent.startsWith('61 photos') && !document.querySelector('.ph-sq.picked')"),
        s("SharedPeople", "__w.click('.ph-tools-row .ph-btn', 'People')", "=(window.__note = `people ${Math.round(window.__shared.people)} ms`) && document.querySelectorAll('.ph-person').length === 2 && window.__shared.people >= 0 && window.__shared.people < 100"),
        s("SharedInvite", "__w.click('.ph-invite .ph-btn', 'Add')", "=document.querySelectorAll('.ph-person').length === 3 && document.querySelector('.ph-person[data-key^=\"0404\"] .ph-btn')"),
        s("SharedUninvite", "__w.click('.ph-person[data-key^=\"0404\"] .ph-btn', 'Remove'); setTimeout(() => { if (document.querySelector('c-pin#album-pin-remove')) { __w.type('#album-pin-remove input', '123456'); __w.click('.ph-person .ph-btn', 'Confirm'); } }, 300)", "=document.querySelectorAll('.ph-person').length === 2"),
        // Hidden asks for the device's PIN on its own page, opens with it,
        // and locks again once left
        s("HiddenAsk", "window.__hiddenClosed = false; __w.world({ needsPin: true }).then(() => __w.click('.ph-nav button', 'Hidden'))", "=document.querySelector('.ph-ask c-pin#hidden-pin') && !document.querySelector('.ph-tile') && document.querySelectorAll('.ph-veil span').length >= 40 && !document.querySelector('.ph-veil img') && (() => { const a = document.querySelector('.ph-ask').getBoundingClientRect(), m = document.querySelector('.ph-locked').getBoundingClientRect(); return Math.abs((a.left + a.right) / 2 - (m.left + m.right) / 2) < 4 && Math.abs((a.top + a.bottom) / 2 - (m.top + m.bottom) / 2) < 4; })()"),
        s("HiddenOpen", "__w.type('#hidden-pin input', '123456'); __w.click('.ph-ask .ph-btn', 'Unlock')", "=document.querySelector('.ph-head h1')?.textContent === 'Hidden' && document.querySelector('.ph-tile :is(canvas, img)') && !document.querySelector('c-pin#hidden-pin')"),
        s("HiddenLockAgain", "__w.click('.ph-nav button', 'Photos'); setTimeout(() => __w.click('.ph-nav button', 'Hidden'), 600)", "=window.__hiddenClosed === true && document.querySelector('c-pin#hidden-pin')"),
        s("PhotoImport", "__w.click('.ph-nav button', 'Import')", "=(() => { const t = [...document.querySelectorAll('.ph-card:not([hidden]) h2')].map((h) => h.textContent); return t.join('|') === 'Ente|Google Photos' && !document.querySelector('.ph-main').textContent.includes('old system'); })()"),
        // Trash is emptied only once the question is answered
        s("PhotoTrashAsk", "(async () => { const inv = window.__TAURI__.core.invoke, pause = (ms) => new Promise((r) => setTimeout(r, ms)); window.__emptied = async () => (await inv('photos', { action: { do: 'walkEmptied' } })).times; window.__trash = null; __w.click('.ph-nav button', 'Trash'); await pause(600); __w.click('.ph-head .ph-btn', 'Empty Trash'); await pause(500); window.__trash = { times: await window.__emptied() }; })()", "=(window.__note = `emptied ${window.__trash?.times} times unasked`) && window.__trash?.times === 0 && /for good: [0-9,.]+ photos/.test(document.querySelector('.c-popup-text')?.textContent) && document.activeElement?.textContent === 'Cancel'"),
        s("PhotoTrashCancel", "(async () => { window.__trash = null; __w.click('.c-popup .c-btn', 'Cancel'); await new Promise((r) => setTimeout(r, 300)); window.__trash = { times: await window.__emptied() }; })()", "=window.__trash?.times === 0 && !document.querySelector('.c-popup') && document.querySelector('.ph-head h1')?.textContent === 'Trash'"),
        s("PhotoTrashEmpty", "(async () => { window.__trash = null; __w.click('.ph-head .ph-btn', 'Empty Trash'); await new Promise((r) => setTimeout(r, 300)); __w.click('.c-popup .c-btn', 'Empty Trash'); await new Promise((r) => setTimeout(r, 500)); window.__trash = { times: await window.__emptied() }; })()", "=window.__trash?.times === 1 && !document.querySelector('.c-popup')"),
        // the map (photos.md, Map): MapLibre from the app's own files, its
        // worker from the app's origin under the content policy, the
        // clusters drawn, and the page's own OpenStreetMap credit
        // the pointer comes to its button, then clicks
        s("PhotoMap", "(() => { window.__mapErrors = window.__errors.length; [...document.querySelectorAll('.ph-nav button')].find((b) => b.textContent.trim() === 'Map').dispatchEvent(new PointerEvent('pointerover', { bubbles: true })); setTimeout(() => __w.click('.ph-nav button', 'Map'), 400); })()", "=(window.__note = `map on screen ${Math.round(window.__map?.first)} ms after the click (${JSON.stringify(window.__mapPhases)}), drew ${document.querySelector('.ph-map')?.dataset.drawn}, errors ${window.__errors.slice(window.__mapErrors).join(' | ')}`) && window.__map.first >= 0 && window.__map.first < 300 && window.__mapPhases.photos >= window.__mapPhases.drawn && +document.querySelector('.ph-map')?.dataset.drawn >= 2 && window.__errors.length === window.__mapErrors && document.querySelector('.ph-map-credit')?.textContent === '© OpenStreetMap' && !document.querySelector('.maplibregl-ctrl-attrib')"),
        // a photo opened from the map is the library's like any other: its
        // month around it, and what is done to it is done
        s("PhotoMapOpen", "(() => { const c = document.querySelector('.ph-map canvas'), r = c.getBoundingClientRect(), rad = Math.PI / 180, m = (lat) => Math.log(Math.tan(Math.PI / 4 + lat * rad / 2)); const dx = (71.06 - 0.12) * rad, dy = m(51.5) - m(42.36), k = Math.min((r.width - 120) / dx, (r.height - 120) / dy); const at = { bubbles: true, cancelable: true, button: 0, clientX: r.left + r.width / 2 + dx * k / 2, clientY: r.top + r.height / 2 - dy * k / 2 }; for (const t of ['mousemove', 'mousedown', 'mouseup', 'click']) c.dispatchEvent(new MouseEvent(t, at)); })()", "=document.querySelector('.ph-viewer img, .ph-viewer canvas') && document.querySelector('.ph-facts')"),
        s("PhotoMapChange", "window.__was = window.__errors.length; document.querySelector('.ph-act[aria-label=Favourite]').click()", "=(window.__note = window.__errors.slice(window.__was).join(' | ')) === '' && /avourite/.test(document.querySelector('.c-toasts')?.textContent ?? '')"),
        // Back is to the library; the map is opened again for the steps after
        s("PhotoMapBack", "(() => { window.__back = false; document.querySelector('.ph-act[aria-label=Back]').click(); setTimeout(() => { window.__back = Boolean(document.querySelector('.ph-nav button')) && !document.querySelector('.ph-viewer'); __w.click('.ph-nav button', 'Map'); }, 400); })()", "=window.__back && document.querySelector('.ph-map canvas') && document.querySelector('.ph-map-zoom button')"),
        // the way back to it: the same map, where it was left
        s("PhotoMapAgain", "(() => { const box = document.querySelector('.ph-map'); window.__again = null; __w.click('.ph-map-zoom button[aria-label=\"Zoom in\"]'); setTimeout(() => { window.__left = box.dataset.zoom; __w.click('.ph-nav button', 'Photos'); setTimeout(() => { const off = [...document.querySelectorAll('link[href*=maplibre]')].every((l) => l.media === 'not all'); __w.click('.ph-nav button', 'Map'); setTimeout(() => { window.__again = off && document.querySelector('.ph-map') === box; }, 50); }, 500); }, 800); })()", "=(window.__note = `map again ${Math.round(window.__map?.first)} ms after the click, zoom ${window.__left}`) && window.__again === true && window.__map.first >= 0 && window.__map.first < 100 && document.querySelector('.ph-map').dataset.zoom === window.__left && document.querySelector('.ph-map canvas')"),
        // no planet on the fleet and no photo with a place (David
        // 2026-12-14: a blank map in 0.13): the world built into the app,
        // land drawn, and it zooms
        s("PhotoMapWorld", "__w.world({ photosNoPlaces: true }).then(() => { __w.click('.ph-nav button', 'Photos'); setTimeout(() => __w.click('.ph-nav button', 'Map'), 400); })", "=(window.__note = `land ${document.querySelector('.ph-map')?.dataset.land} from ${document.querySelector('.ph-map')?.dataset.from}`) && document.querySelector('.ph-map')?.dataset.from === 'world' && +document.querySelector('.ph-map').dataset.land > 0 && document.querySelector('.ph-map').dataset.drawn === '0' && document.querySelector('.ph-map canvas')"),
        s("PhotoMapZoom", "window.__z0 = +(document.querySelector('.ph-map').dataset.zoom ?? 1.5); __w.click('.ph-map-zoom button[aria-label=\"Zoom in\"]')", "=+document.querySelector('.ph-map').dataset.zoom > window.__z0 + 0.5"),
        s("PhotoTrashSettings", "__w.world({ photosNoPlaces: false }).then(() => __w.click('.ph-nav button', 'Backup and Trash'))", "=(window.__note = `shows ${document.querySelector('#trash-days')?.value} days of 90`) && document.querySelector('#trash-days')?.value === '90'"),
        s("PhotoTrashDays", "{ const d = document.querySelector('#trash-days'); d.value = '365'; d.dispatchEvent(new Event('change')); setTimeout(() => __w.click('.ph-nav button', 'Import'), 400); setTimeout(() => __w.click('.ph-nav button', 'Backup and Trash'), 800); }", "=document.querySelector('#trash-days')?.value === '365'"),
        s("PhotosKeepAll", "document.querySelector('.ph-cards c-keep button').click()", "=[...document.querySelectorAll('.ph-cards c-keep')].map((k) => k.className).join() === 'kept,none'"),
        s("PhotosLetGoAll", "document.querySelector('.ph-cards c-keep button').click()", "=[...document.querySelectorAll('.ph-cards c-keep')].map((k) => k.className).join() === 'none,none'"),
        s("Files", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".fs-list .fs-row"),
        s("FilesInManager", "document.querySelector('.fs-act button[aria-label=\"Files settings\"]').click(); setTimeout(() => __w.click('.fs-pane c-button button', 'Show in the file manager'), 200)", "=document.querySelector('.files-page c-toggle') && document.querySelector('.files-page c-row').textContent.includes('fuse3')"),
        s("FilesInManagerBack", "__w.click('.files-page c-button button', 'Files')", ".fs-list .fs-row"),
        s("FilesPicked", "import('./screens/files/files.js').then((m) => m.files.look({ details: true })); setTimeout(() => __w.click('.fs-row', 'Lake house plan.md'), 200)", "=document.querySelector('.fs-pane h2')?.textContent === 'Lake house plan.md' && document.querySelectorAll('.fs-row.on').length === 1 && document.querySelector('.fs-act button[aria-label=Delete]')"),
        s("FilesNewFolder", "__w.world({ syncHolds: true }).then(() => { import('./screens/files/files.js').then((m) => m.files.look({ details: false })); __w.click('.fs c-sidebar c-button button'); setTimeout(() => __w.click('.c-menu button', 'Folder'), 200); setTimeout(() => { const f = document.querySelector('.fs-name'); f.value = 'Summer'; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }, 500); })", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Summer') && !document.querySelector('.fs-name') && document.querySelector('[data-id=Summer]').classList.contains('on')"),
        s("FilesRename", "(() => { const r = document.querySelector('[data-id=\"lake.jpg\"]'); r.click(); r.focus(); r.dispatchEvent(new KeyboardEvent('keydown', { key: 'F2', bubbles: true })); setTimeout(() => { const f = document.querySelector('.fs-name'); window.__sel = f.value.slice(f.selectionStart, f.selectionEnd); f.value = 'the lake.jpg'; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }, 200) })()", "=window.__sel === 'lake' && [...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('the lake.jpg') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('lake.jpg')"),
        s("FilesDrag", "(() => { const ev = (t, el, r) => el.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerType: 'mouse', button: 0, clientX: r.left + 90, clientY: r.top + 20 })); const at = (n) => document.querySelector(`[data-id=\"${n}\"]`); at('Budget 2027.csv').click(); at('the lake.jpg').dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true })); const a = at('the lake.jpg'), to = at('Summer').getBoundingClientRect(); ev('pointerdown', a, a.getBoundingClientRect()); ev('pointermove', document.body, to); window.__ghost = document.querySelector('.fs-ghost')?.textContent + at('Summer').classList.contains('into'); ev('pointerup', document.body, to) })()", "=window.__ghost === '2true' && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('the lake.jpg') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Budget 2027.csv') && !document.querySelector('.fs-ghost')"),
        s("FilesInFolder", "document.querySelector('[data-id=Summer]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv,Summer/the lake.jpg' && document.querySelector('.fs-top h1').textContent === 'Summer'"),
        still("FilesSynced", "__w.world({ syncHolds: false })", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv,Summer/the lake.jpg'", "the folder looks the same once its changes are synced: nothing in it jumps"),
        s("FilesMovePane", "__w.click('.fs-row', 'the lake.jpg'); setTimeout(() => { document.querySelector('.fs-act button[aria-label=Move]').click(); setTimeout(() => __w.click('.fs-dir', 'My files'), 200); }, 200)", "=[...document.querySelectorAll('.fs-dir')].some((d) => d.textContent === 'Recipes')"),
        s("FilesMoved", "__w.click('.fs-pane c-button button')", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Summer/Budget 2027.csv' && !document.querySelector('.fs-pane .fs-dirs')"),
        s("FilesDelete", "__w.click('.fs-top .up', 'My files'); setTimeout(() => { __w.click('.fs-row', 'Lake house'); document.querySelector('[data-id=\"backup.py\"]').dispatchEvent(new MouseEvent('click', { bubbles: true, ctrlKey: true })); document.querySelector('[data-id=\"backup.py\"]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })); }, 400)", "=document.querySelector('.fs-foot .t')?.textContent === '2 deleted' && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Lake house') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('backup.py')"),
        s("FilesUndo", "__w.click('.fs-foot button', 'Undo')", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Lake house') && [...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('backup.py') && document.querySelector('.fs-foot').hidden"),
        s("FilesUploads", "window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' }))", "=document.querySelector('[data-id=\"birthday.mp4\"] .fs-bar')?.ariaValueNow === '50' && [...document.querySelectorAll('[data-id=\"bread.jpg\"] .fs-small')].map((b) => b.textContent).join() === 'Keep both,New version,Skip' && document.querySelector('.fs-sending b')?.textContent === '0 of 3'"),
        s("FilesUploadsStop", "document.querySelector('.fs-sending .fs-act button[aria-label=Stop]').click()", "=document.querySelector('.fs-sending').hidden && !document.querySelector('[data-id=\"birthday.mp4\"]')"),
        s("FilesLeftOut", "import('./screens/files/store.js').then((m) => m.upload({ do: 'answer', id: null, how: 'both' }))", "=document.querySelector('.fs-line b')?.textContent === '2 not uploaded' && document.querySelector('.fs-line .grow').textContent === 'latest (link), empty (empty folder)'"),
        s("FilesLeftOutSeen", "document.querySelector('.fs-line .fs-act button[aria-label=Close]').click()", "=document.querySelector('.fs-sending').hidden"),
        s("FilesMenu", "import('./screens/files/files.js').then((m) => m.files.pick(['Lake house plan.md', 'bread.jpg', 'dock at dawn.jpg'])); setTimeout(() => document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })), 200)", "=[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join() === 'Keep on this device,Move,Download,Star,Share with ourfamily,Share with acme,Make a copy,Delete'"),
        s("FilesKeep", "document.querySelector('.c-menu')?.remove(); document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Keep on this device'), 200)", "=(window.__note = [...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id + (r.querySelector('.c-here') ? ' ' + r.querySelector('.c-here').className : '')).join()) && ['Lake house plan.md', 'bread.jpg', 'dock at dawn.jpg'].every((n) => document.querySelector(`[data-id=\"${n}\"] .c-here.whole`)) && !document.querySelector('[data-id=\"backup.py\"] .c-here')"),
        s("FilesShareAsks", "document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Share with ourfamily'), 200)", "=[...document.querySelectorAll('.c-popup .fs-who')].map((w) => w.textContent).join('|').includes('Can open and change: sam, ann|Can only open: ravi') && document.querySelector('.c-popup .fs-who')?.textContent === 'Lake house plan.md' && !document.querySelector('.c-popup .c-btn.primary').disabled"),
        s("FilesShareLetBe", "document.querySelector('.c-popup .c-btn.quiet').click()", "=!document.querySelector('.c-popup')"),
        s("FilesDownload", "document.querySelector('.fs-top .fs-act button[aria-label=Download]').click()", "=document.querySelector('.fs-line b')?.textContent === '1 of 2' && document.querySelector('.fs-line .fs-bar').ariaValueNow === '60'"),
        s("FilesDownloadStop", "document.querySelector('.fs-line .fs-act button[aria-label=\"Stop download\"]').click()", "=document.querySelector('.fs-sending').hidden"),
        s("FilesSaveWaits", "import('./screens/files/store.js').then((m) => m.upload({ do: 'retry', id: 0 }))", "=[...document.querySelectorAll('.fs-line b')].map((b) => b.textContent).join('|') === 'plan.txt was deleted in ourfamily. Your change waits.|list.txt in ourfamily is now called packing.txt. Your change waits.'"),
        s("FilesSaveChoose", "document.querySelectorAll('.fs-line .fs-small button')[1].click()", "=[...document.querySelectorAll('.fs-ways button')].map((b) => b.textContent).join() === 'Save to packing.txt,Save in ourfamily as list.txt,Save in My files,Throw away'"),
        s("FilesSavePlaced", "__w.click('.fs-ways button', 'Save to packing.txt')", "=!document.querySelector('.c-popup') && document.querySelectorAll('.fs-line').length === 1"),
        s("FilesSaveThrow", "document.querySelector('.fs-line .fs-small button').click(); setTimeout(() => __w.click('.fs-ways button', 'Throw away'), 200)", "=document.querySelector('.c-popup .c-btn.danger')?.textContent === 'Throw away' && document.activeElement.textContent === 'Cancel'"),
        s("FilesSaveThrown", "document.querySelector('.c-popup .c-btn.danger').click()", "=!document.querySelector('.c-popup') && document.querySelector('.fs-sending').hidden"),
        s("FilesCopy", "document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Make a copy'), 200)", "=!!document.querySelector('[data-id$=\" (2).jpg\"].on')"),
        s("FilesVersions", "import('./screens/files/files.js').then((m) => { m.files.pick(['Lake house plan.md']); m.files.look({ details: true }); })", "=[...document.querySelectorAll('.fs-past button')].map((b) => b.textContent).join() === 'Put back,Put back'"),
        s("FilesStar", "import('./screens/files/files.js').then((m) => { m.files.pick(['bread.jpg']); setTimeout(() => { document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Star'), 200); }, 200); })", "=!!document.querySelector('[data-id=\"bread.jpg\"] .icon.star')"),
        s("FilesStarred", "__w.click('.fs c-sidebar button', 'Starred')", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'Recipes,bread.jpg'"),
        s("FilesGrid", "__w.click('.fs c-sidebar button', 'My files'); document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); import('./screens/files/files.js').then((m) => { m.files.pick([]); m.files.look({ grid: true, details: false }); })", "=document.querySelector('.fs-grid .pic img')?.naturalWidth > 100 && !document.querySelector('.fs-grid .pic img').parentNode.querySelector('.icon')"),
        s("FilesTrash", "import('./screens/files/files.js').then((m) => m.files.look({ grid: false })); __w.click('.fs c-sidebar button', 'Trash')", "=document.querySelector('.fs-row .t')?.textContent === 'old list.txt' && document.querySelector('.fs-row .fs-small')?.textContent === 'Put back'"),
        s("FilesPutBack", "__w.click('.fs-row .fs-small', 'Put back')", "=document.querySelector('.fs-none b')?.textContent === 'Trash is empty'"),
        s("FilesSettings", "__w.click('.fs c-sidebar button', 'My files'); setTimeout(() => { document.querySelector('.fs-act button[aria-label=\"Files settings\"]').click(); setTimeout(() => document.querySelector('.fs-set c-toggle button').click(), 200); }, 400)", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('old list.txt') && ![...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('photos') && [...document.querySelectorAll('.fs c-sidebar button')].some((b) => b.textContent === \"Apps' folders\")"),
        s("FilesApps", "__w.click('.fs c-sidebar button', \"Apps' folders\")", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).join() === 'git,Movies,Music,Photos' && [...document.querySelectorAll('.fs-body .t')].map((t) => t.textContent).join() === 'Git,Movies,Music,Photos'"),
        // films and songs by names a person reads, each folder with its size; sorted by it, the largest first
        s("FilesFilms", "import('./app.js').then((a) => a.go('files', { view: 'apps', folder: 'Movies' })); setTimeout(() => __w.click('.fs-head button', 'Size'), 400)", "=[...document.querySelectorAll('.fs-row')].map((r) => r.querySelector('.t').textContent + ' ' + r.querySelector('.sz').textContent).join() === 'Arrival (2016) 4.2 GB,Otters 900.0 MB'"),
        s("FilesSongs", "__w.click('.fs-head button', 'Name'); import('./app.js').then((a) => a.go('files', { view: 'apps', folder: 'Music/Theo Brandt Trio/Small Hours' }))", "=[...document.querySelectorAll('.fs-row')].map((r) => r.querySelector('.t').textContent + ' ' + r.querySelector('.sz').textContent).join() === '01 First light.flac 31.0 MB,02 Small hours.flac 1.0 MB'"),
        s("FilesSongOpen", "document.querySelector('.fs-row').dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=document.querySelector('.mu-main')?.innerText.includes('Small Hours') && document.querySelectorAll('.mu-table tbody tr').length === 2"),
        s("FilesFilmOpen", "import('./app.js').then((a) => { a.go('files', { view: 'apps', folder: 'Movies/Arrival (2016)' }); setTimeout(() => document.querySelector('.fs-row').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), 600); })", "=document.querySelector('.mv-page') && document.querySelector('.mv-t-actions')"),
        s("FilesPhotos", "import('./app.js').then((a) => a.go('files', { view: 'apps', folder: 'Photos/2025/12 December' }))", "=[...document.querySelectorAll('.fs-row .t')].map((t) => t.textContent).join() === '2025-12-24 18.02.05.jpg,lake (2).jpg,lake.jpg' && document.querySelectorAll('.fs-row .thumb img').length > 0"),
        s("FilesPhotoOpen", "[...document.querySelectorAll('.fs-row')].at(-1).dispatchEvent(new MouseEvent('dblclick', { bubbles: true }))", "=document.querySelector('.ph-viewer .ph-pic img')?.naturalWidth > 0 && [...document.querySelectorAll('.ph-bar button')].map((b) => b.ariaLabel).join() === 'Back,Details' && !document.querySelector('.ph-viewer textarea')"),
        s("FilesPhotoBack", "document.querySelector('.ph-bar button').click()", "=document.querySelector('.fs-row.on .t')?.textContent === 'lake.jpg' && Boolean(document.querySelector('.fs-set c-toggle button'))"),
        s("FileMarkdown", "document.querySelector('.fs-set c-toggle button').click(); setTimeout(() => { import('./screens/files/files.js').then((m) => m.files.look({ set: false })); setTimeout(() => document.querySelector('[data-id=\"Lake house plan.md\"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), 300); }, 500)", "=document.querySelector('.fv-page.md h1')?.textContent === 'Lake house plan'"),
        s("FileCode", "import('./app.js').then((a) => a.go('file', { name: 'backup.py' }))", "=document.querySelectorAll('c-code.fv-page .line').length > 10"),
        s("FilePicture", "import('./app.js').then((a) => a.go('file', { name: 'lake.jpg' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelector('.pv-pic canvas').offsetHeight > 400 && [...document.querySelectorAll('.fv-bar button')].filter((b) => b.offsetWidth).map((b) => b.ariaLabel).join() === 'Back,Save,Delete' && Boolean((window.__note = document.querySelector('.pv-head .size').textContent))"),
        s("FilePictureOwn", "import('./app.js').then((a) => a.go('file', { name: 'panorama.jpg' }))", "=document.querySelector('.fv-own .fv-pic')?.naturalWidth > 1000 && document.querySelector('.fv-own').offsetHeight > 400"),
        // every kind another app shows opens here too, under the same bar
        s("FileModel", "import('./app.js').then((a) => a.go('file', { name: 'Lake house/boat shed.stl' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelector('.pv-head .size').textContent === '60 × 40 × 18 mm' && document.querySelector('.pv-canvas').offsetHeight > 400 && document.querySelector('.pv').getBoundingClientRect().bottom <= innerHeight + 1 && [...document.querySelectorAll('.fv-bar button')].filter((b) => b.offsetWidth).map((b) => b.ariaLabel).join() === 'Back,Save,Delete'"),
        // the keys turn the model, and take no file away
        s("FileModelKeys", "window.__model = document.querySelector('.pv-cube').toDataURL(); for (const key of ['ArrowRight', 'Delete']) document.querySelector('.pv-canvas').dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true }))", "=document.querySelector('.fv-bar .name').textContent === 'boat shed.stl' && document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelector('.pv-cube').toDataURL() !== window.__model"),
        s("FileModelMade", "import('./app.js').then((a) => a.go('file', { name: 'Lake house/bracket.step' }))", "=document.querySelector('.fv-bar .name')?.textContent === 'bracket.step' && ((p) => (window.__note = `${p?.dataset.state}: ${p?.querySelector('.size, .pv-said')?.textContent}`) && (p?.dataset.state === 'done' || (p?.dataset.state === 'plain' && p.textContent.includes(\"can't be drawn on this computer yet\"))) && ![...p.querySelectorAll('button')].some((b) => b.textContent === 'Download'))(document.querySelector('.fv-box c-preview'))"),
        s("FileBroken", "import('./app.js').then((a) => a.go('file', { name: 'broken.stl' }))", "=document.querySelector('.fv-bar .name')?.textContent === 'broken.stl' && document.querySelector('.fv-box c-preview')?.dataset.state === 'plain' && document.querySelector('.pv-said').textContent.length > 10 && Boolean((window.__note = document.querySelector('.pv-said').textContent))"),
        s("FileTable", "import('./app.js').then((a) => a.go('file', { name: 'Budget 2027.csv' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelector('.pv-table').textContent.includes('February')"),
        s("FileTableText", "__w.click('.pv-ways :is(button, a)', 'Text')", "=document.querySelector('.pv-plain .fv-page')?.textContent.startsWith('Month,Food,House') && document.querySelector('.pv-plain').offsetHeight > 400"),
        s("FileSheet", "import('./app.js').then((a) => a.go('file', { name: 'Budget.xlsx' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelector('.pv-sheet').offsetHeight > 400 && [...document.querySelectorAll('.pv-sheets [role=tab]')].map((t) => t.textContent).join() === 'Budget,Merged' && document.querySelector('.pv-sheet .over').textContent.includes('$1,250.00')"),
        s("FileSheetOther", "__w.click('.pv-sheets [role=tab]', 'Merged')", "=document.querySelector('.pv-sheet .over').textContent.includes('Tall and wide')"),
        // a cell chosen and changed: undo, and a save
        s("FileSheetCell", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); __w.click('.pv-sheets [role=tab]', 'Budget'); await wait(500); const o = document.querySelector('.pv-sheet .over'), c = [...o.querySelectorAll('.c')].find((x) => x.textContent === '$1,250.00').getBoundingClientRect(); o.focus(); o.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'pen', button: 0, clientX: c.left + 9, clientY: c.top + 9 })); await wait(600); o.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true })); const t = document.querySelector('.pv-sheet .room > textarea'); t.value = '1300'; t.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pv-line .name').textContent === 'C2' && document.querySelector('.pv-line textarea').value === '1300' && document.querySelector('.pv-sheet .room > textarea').offsetHeight > 15 && document.activeElement === document.querySelector('.pv-sheet .room > textarea')"),
        s("FileSheetChanged", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelector('.pv-line .name').textContent === 'C3' && document.querySelector('.pv-sheet .over').textContent.includes('$1,300.00') && !document.querySelector('.pv-tools c-button button').disabled && !document.querySelector('.pv-line-said').textContent"),
        s("FileSheetAsked", "document.querySelector('.fv-bar button[aria-label=Back]').click()", "=Boolean(document.querySelector('.c-veil .c-popup')) && Boolean(document.querySelector('.pv-sheet'))"),
        s("FileSheetStays", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))", "=!document.querySelector('.c-veil .c-popup') && document.querySelector('.pv-sheet .over').textContent.includes('$1,300.00')"),
        s("FileSheetSaved", "document.querySelector('.pv-tools c-button button').click()", "=document.querySelector('.pv-tools c-button button').disabled && document.querySelector('.pv-sheet .over').textContent.includes('$1,300.00') && !document.querySelector('.pv-line-said').textContent"),
        s("FileSheetUndone", "document.querySelector('.pv-tools button[aria-label=Undo]').click(); setTimeout(() => document.querySelector('.pv-tools c-button button').click(), 700)", "=document.querySelector('.pv-line .name').textContent === 'C2' && !document.querySelector('.pv-sheet .over').textContent.includes('$1,300.00') && document.querySelector('.pv-tools c-button button').disabled && document.querySelector('.pv-tools button[aria-label=Undo]').disabled"),
        // a formula typed into an empty cell: its result, in the look of what it adds up; and taken back
        s("FileSheetSum", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const o = document.querySelector('.pv-sheet .over'), key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); o.focus(); for (let i = 0; i < 5; i++) key('ArrowRight'); await wait(600); key('='); const t = document.querySelector('.pv-sheet .room > textarea'); t.value = '=sum(c2:c3)'; t.dispatchEvent(new Event('input', { bubbles: true })); key('Enter'); await wait(500); o.focus(); key('ArrowUp'); })()", "=document.querySelector('.pv-line .name').textContent === 'H2' && document.querySelector('.pv-line textarea').value === '=SUM(C2:C3)' && document.querySelector('.pv-sheet .over').textContent.includes('$1,730.50') && !document.querySelector('.pv-line-said').textContent"),
        s("FileSheetSumUndone", "document.querySelector('.pv-tools button[aria-label=Undo]').click()", "=!document.querySelector('.pv-sheet .over').textContent.includes('$1,730.50') && document.querySelector('.pv-tools c-button button').disabled"),
        s("FileDocument", "import('./app.js').then((a) => a.go('file', { name: 'Report.docx' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && document.querySelectorAll('.pv-paper .sheet').length === 3 && document.querySelector('.pv-paper h1').textContent === 'Annual report' && document.querySelector('.pv-paper').offsetHeight > 400 && [...document.querySelectorAll('.fv-bar button')].filter((b) => b.offsetWidth).map((b) => b.ariaLabel).join() === 'Back,Save,Delete'"),
        s("FileSaving", "document.querySelector('.fv-bar button[aria-label=Save]').click()", "=document.querySelector('.fv-save [role=status]')?.textContent.startsWith('Saving, ')"),
        s("FileSavingStop", "__w.click('.fv-save c-button button', 'Stop')", "=document.querySelector('.fv-save')?.offsetHeight === 0"),
        // a page's file: the same viewer and bar, without what is the page's to do
        s("FileOfPage", "import('./app.js').then((a) => a.go('file', { name: '.commonty/pages/0000000000000000000000000000000000000000000000000000000000000000/f/0123456789abcdef/shed.stl', page: 'x' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && [...document.querySelectorAll('.fv-bar button')].filter((b) => b.offsetWidth).map((b) => b.ariaLabel).join() === 'Back,Save'"),
        s("FileVideo", "import('./app.js').then((a) => a.go('file', { name: 'swim race.mp4' }))", "=document.querySelector('.fv-video')?.videoWidth > 0 && document.querySelector('.fv-video').currentTime > 0"),
        s("FileSound", FILE_SOUND, FILE_HEARD),
        s("FileSoundTime", FILE_SOUND_TIME, FILE_TIMED),
        // two pictures made into a PDF, which opens
        s("FilesAsPdf", "import('./app.js').then((a) => { a.go('files', {}); setTimeout(() => import('./screens/files/files.js').then((m) => { m.files.pick(['bread.jpg', 'dock at dawn.jpg']); setTimeout(() => { document.querySelector('[data-id=\"bread.jpg\"]').dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, clientX: 700, clientY: 380 })); setTimeout(() => __w.click('.c-menu button', 'Make a PDF'), 300); }, 200); }), 500); })", "=document.querySelector('.c-popup h2')?.textContent === 'Make a PDF' && document.querySelector('.c-popup-text').textContent.includes('each of the 2 pictures')"),
        s("FilesAsPdfMade", "__w.click('.c-popup-foot c-button button', 'Make')", "=!document.querySelector('.c-popup') && document.querySelectorAll('.pdfv-page').length === 4"),
        s("FileOther", "import('./app.js').then((a) => a.go('file', { name: 'model.blend' }))", "=document.querySelector('.fv-other b')?.textContent === 'model.blend'"),
        // a PDF: its pages moved, turned, deleted, undone; not left without a word, and Save stays here
        s("FilePdf", "import('./app.js').then((a) => { a.go('files', { folder: 'Taxes 2026' }); setTimeout(() => document.querySelector('[data-id=\"Taxes 2026/lease.pdf\"]').dispatchEvent(new MouseEvent('dblclick', { bubbles: true })), 400); })", "=document.querySelectorAll('.pdfv-page').length === 4 && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.pdfv').offsetWidth > innerWidth / 2"),
        // read: to a page, larger with the place kept, and a word found in view
        s("FilePdfZoom", "(() => { const i = document.querySelector('.pdfv-where input'); i.value = '3'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); const z = document.querySelector('.pdfv-group select'); const to = (v) => { z.value = v; z.dispatchEvent(new Event('change', { bubbles: true })); }; to('2'); window.__big = [document.querySelector('.pdfv-page').offsetWidth, document.querySelector('.pdfv-where input').value]; setTimeout(() => to('wide'), 300); })()", "=document.querySelector('.pdfv-where input').value === '3' && Math.abs(window.__big[0] - 595 * 2 * 96 / 72) < 2 && window.__big[1] === '3' && document.querySelector('.pdfv-pages').scrollWidth <= document.querySelector('.pdfv-pages').clientWidth && document.querySelector('.pdfv-count').textContent === 'of 4'"),
        // its links and its contents list lead on, and Back returns; the web is asked about first
        s("FilePdfList", "document.querySelector('.pdfv-tools button[aria-label=Contents]').click(); setTimeout(() => __w.click('.pdfv-side button', 'Signing'), 300)", "=document.querySelector('.pdfv-where input').value === '4' && document.querySelector('.pdfv-side [aria-current]')?.textContent === 'Signing' && document.querySelector('.pdfv-tools button[aria-label^=Back]').offsetWidth > 0"),
        s("FilePdfLink", "document.querySelector('.pdfv-tools button[aria-label^=Back]').click(); (() => { const i = document.querySelector('.pdfv-where input'); i.value = '1'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })(); setTimeout(() => document.querySelector('.pdfv-links button[title^=https]').click(), 500)", "=document.querySelector('.c-popup h2')?.textContent === 'Open example.org?' && document.querySelector('.c-popup-text').textContent === 'https://example.org/lease'"),
        s("FilePdfLinked", "__w.click('.c-popup-foot button', 'Open'); setTimeout(() => document.querySelector('.pdfv-links button[title=\"Page 4\"]').click(), 300); setTimeout(() => document.querySelector('.pdfv-tools button[aria-label=Contents]').click(), 500)", "=document.querySelector('.pdfv-where input').value === '4' && !document.querySelector('.c-popup') && !document.querySelector('.pdfv c-notice') && document.querySelector('.pdfv-side').hidden"),
        s("FilePdfFind", "(() => { const i = document.querySelector('.pdfv-search input'); i.value = 'page 4'; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()", "=((m, v) => m && m.top >= v.top && m.bottom <= v.bottom)(document.querySelector('.pdfv-here mark')?.getBoundingClientRect(), document.querySelector('.pdfv-pages').getBoundingClientRect()) && document.querySelector('.pdfv-found').textContent === '1 of 1'"),
        s("FilePdfFirst", "document.querySelector('.pdfv-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); (() => { const i = document.querySelector('.pdfv-where input'); i.value = '1'; i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); })()", "=!document.querySelector('.pdfv-text mark') && document.querySelector('.pdfv-found').textContent === '' && document.querySelector('.pdfv-where input').value === '1' && document.querySelector('.pdfv-page .pdfv-text')?.textContent === 'Page 1'"),
        // one row of symbols, each with its name on hover, in groups; in a narrow window a menu for each group
        s("FilePdfBar", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)), v = document.querySelector('.pdfv'), b = document.querySelector('.pdfv-tools'); window.__bar = null; const seen = () => [...b.querySelectorAll('button')].filter((x) => x.offsetWidth && x.ariaLabel && !x.ariaLabel.startsWith('Back')).map((x) => x.ariaLabel).join('|'); const at = async (w) => { v.style.width = w; await wait(250); return { names: seen(), over: b.scrollWidth - b.clientWidth, high: b.offsetHeight }; }; const wide = await at('1280px'), few = await at('800px'), phone = await at('360px'); const menus = []; for (const g of ['Mark up', 'Fill and sign', 'Arrange', 'More']) { const o = [...b.querySelectorAll('button')].find((x) => x.offsetWidth && x.ariaLabel === g); o.click(); await wait(100); menus.push([...document.querySelectorAll('.c-menu .words')].map((x) => x.textContent).join('|')); o.click(); await wait(100); } v.style.width = ''; await wait(250); window.__bar = { wide, few, phone, menus }; })()", "=((r) => r && (window.__note = JSON.stringify(r)) && r.wide.names === 'Contents|Comments|Zoom out|Zoom in|Highlight|Underline|Strike out|Note|Draw|Shapes|Stamp|Picture|Fill in|Text|Signature|Add fields|Pages|Edit text|Edit pictures|Crop|Redact|Print|More' && r.few.names === 'Contents|Comments|Zoom out|Zoom in|Mark up|Fill and sign|Arrange|More' && r.phone.names === 'Mark up|Fill and sign|Arrange|Search|More' && [r.wide, r.few, r.phone].every((x) => x.over <= 0 && x.high < 60) && r.menus.join() === 'Highlight|Underline|Strike out|Note|Draw|Shapes|Stamp|Picture,Fill in|Text|Signature|Add fields,Pages|Edit text|Edit pictures|Crop|Redact,Contents|Comments|Print|Two pages side by side|Small pages at the side|Full screen|Compare|Split into several PDFs|Save pages as pictures|Several pages on a sheet|Change the contents list|Page numbers|Words on every page|Watermark|Attached files|Details|Save with the form fixed|Save a smaller copy|Save with a password')(window.__bar)"),
        // another tool while one is under way, and the pressed one again: back to reading
        s("FilePdfTools", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__went = []; const now = () => window.__went.push([...document.querySelectorAll('.pdfv-marking .pdfv-name')].map((n) => n.textContent).join('+')); for (const n of ['Note', 'Draw', 'Redact', 'Edit text', 'Edit text']) { await __w.tool(n); await wait(800); now(); } window.__went.push('end'); })()", "=window.__went.join() === 'Note,Draw,Redact,Edit text,,end' && document.querySelector('.pdfv-search').offsetWidth > 0"),
        // two pages side by side, then the first by itself; back to one below the other, at the page that was read
        s("FilePdfTwo", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const more = async (n) => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', n); await wait(500); }; window.__two = null; const p = document.querySelector('.pdfv-pages'), at = () => [...p.children].map((b) => `${Math.round((b.offsetLeft - p.scrollLeft) / p.clientWidth * 2)}`).join('') + ' ' + [...p.children].map((b) => [...p.children].filter((o) => o.offsetTop < b.offsetTop).length).join(''); const seen = [at()]; await more('Two pages side by side'); seen.push(at()); await more('First page by itself'); seen.push(at()); window.__two = seen; window.__over = p.scrollWidth - p.clientWidth; })()", "=(window.__note = window.__two?.join(' | ')) && /^(\\d)\\1\\1\\1 0123 . 0101 0022 . 1010 0113$/.test(window.__note) && window.__over <= 0 && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        s("FilePdfOne", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const more = async (n) => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', n); await wait(500); }; window.__two = null; const n = document.querySelector('.pdfv-where input'); n.focus(); n.value = '3'; n.dispatchEvent(new InputEvent('input', { bubbles: true })); n.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); await wait(400); const was = document.querySelector('.pdfv-where input').value; await more('Two pages side by side'); window.__two = [was, document.querySelector('.pdfv-where input').value].join(); })()", "=(window.__note = window.__two) === '2,2' && document.querySelector('.pdfv-pages').dataset.two === ''"),
        // the whole screen, a page at a time by the keys; and back, at the page that was shown
        // every page small at the side: the one being read is marked, a click goes to another, and it is closed where it was opened
        s("FilePdfSmall", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const more = async (n) => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', n); await wait(500); }; window.__small = null; const all = () => [...document.querySelectorAll('.pdfv-mini')], at = () => document.querySelector('.pdfv-mini[aria-current]')?.dataset.page + document.querySelector('.pdfv-where input').value; await more('Small pages at the side'); await wait(500); const seen = [all().length, all()[1].querySelector('img')?.naturalWidth > 100, at()]; all()[3].click(); await wait(500); seen.push(at()); all()[1].click(); await wait(500); seen.push(at()); window.__small = seen; window.__note = JSON.stringify(seen); })()", "=JSON.stringify(window.__small) === JSON.stringify([4, true, '12', '34', '12'])"),
        s("FilePdfSmallGone", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); setTimeout(() => __w.click('.c-menu button', 'Small pages at the side'), 200)", "=!document.querySelector('.pdfv-mini') && document.querySelector('.pdfv-side').hidden && !document.querySelector('.c-menu')"),
        s("FilePdfFull", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const more = async (n) => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.offsetWidth && x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', n); await wait(500); }; window.__full = null; await more('Full screen'); await wait(700); const p = document.querySelector('.pdfv-pages'), at = () => [...p.children].findIndex((b) => { const r = b.getBoundingClientRect(); return r.top >= -1 && r.bottom <= innerHeight + 1; }) + 1, key = async (k) => { window.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true })); await wait(150); }; const seen = [at()]; for (const k of ['End', 'ArrowLeft', 'Home', ' ']) { await key(k); seen.push(at()); } window.__full = seen.join(''); })()", "=(window.__note = `${window.__full} ${Boolean(document.fullscreenElement)} ${document.querySelector('.pdfv c-notice')?.textContent}`) && window.__full === '24312' && document.querySelector('.pdfv-full')?.offsetHeight === innerHeight && document.querySelector('.pdfv-tools').offsetHeight === 0"),
        s("FilePdfFullBack", "__w.click('.pdfv-over c-button button', 'Leave full screen')", "=!document.fullscreenElement && !document.querySelector('.pdfv-full, .pdfv-over') && document.querySelector('.pdfv-where input').value === '2' && document.querySelector('.pdfv-tools').offsetHeight > 0"),
        s("FilePdfPrint", "window.print = () => { window.__paper = [...document.querySelectorAll('.pdfv-print img')].filter((i) => i.naturalWidth > 1000 && i.src.endsWith('/whole')).length; }; __w.tool('Print')", "=window.__paper === 4 && !document.querySelector('.c-popup') && document.querySelector('.pdfv-print').offsetHeight === 0"),
        // the stand-in answers for the system's dialog: a place was picked
        s("FilePdfCopied", "document.querySelector('.fv-bar button[aria-label=Save]').click()", "=document.querySelector('.pdfv-wrong c-notice')?.textContent.includes('The copy is saved.')"),
        // the same in a narrow window, where these are under More: the contents list opens
        s("FilePdfContentsMore", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)), v = document.querySelector('.pdfv'); document.querySelector('.pdfv-wrong').replaceChildren(); v.style.width = '500px'; await wait(200); for (const what of ['Contents']) { document.querySelector('.pdfv-tools button[aria-label=\"More\"]').click(); await wait(150); __w.click('.c-menu button', what); await wait(300); window.__listed = window.__listed || !document.querySelector('.pdfv-side').hidden; } v.style.width = ''; await wait(200); document.querySelector('.pdfv-tools button[aria-label=\"Contents\"]').click(); })()", "=window.__listed === true && document.querySelector('.pdfv-side').hidden && document.querySelector('.pdfv').clientWidth > 1080"),
        s("FilePdfPages", "__w.tool('Pages')", "=[...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '1r0 2r0 3r0 4r0' && [...document.querySelectorAll('.pdfv-small img')].filter((i) => i.naturalWidth > 0).length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Undo-,Done,Save-,Pick all,Pick blank pages,Turn left-,Turn right-,Duplicate-,Delete-,Add blank page,Add PDF or picture,Save as new PDF-'"),
        s("FilePdfPickedAll", "__w.click('.pdfv-arrange c-button button', 'Pick all'); setTimeout(() => __w.click('.pdfv-arrange c-button button', 'Turn left'), 200)", "=document.querySelectorAll('.pdfv-small[aria-pressed=true]').length === 4 && [...document.querySelectorAll('.pdfv-small')].every((t) => t.dataset.turn === '3' && new DOMMatrix(getComputedStyle(t.querySelector('.pdfv-paper')).transform).b < -0.99) && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Pick none')"),
        s("FilePdfPickedNone", "__w.click('.pdfv-arrange c-button button', 'Undo'); __w.click('.pdfv-arrange c-button button', 'Pick none')", "=!document.querySelector('.pdfv-small[aria-pressed=true]') && [...document.querySelectorAll('.pdfv-small')].every((t) => t.dataset.turn === '0') && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done')"),
        s("FilePdfPicked", "(() => { const key = (o) => document.querySelector('.pdfv-small:focus').dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...o })); const t = document.querySelectorAll('.pdfv-small'); t[1].click(); t[2].dispatchEvent(new MouseEvent('click', { shiftKey: true, bubbles: true })); t[1].focus(); key({ key: 'ArrowLeft', altKey: true }); window.__order = [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1).join(''); window.__kept = document.activeElement === t[1]; key({ key: 'z', ctrlKey: true }); key({ key: 'a', ctrlKey: true }); window.__all = document.querySelectorAll('.pdfv-small[aria-pressed=\"true\"]').length; key({ key: 'Escape' }); })()", "=window.__order === '2314' && window.__kept && window.__all === 4 && !document.querySelector('.pdfv-small[aria-pressed=\"true\"]') && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1).join('') === '1234'"),
        s("FilePdfExtracted", "(() => { const t = document.querySelectorAll('.pdfv-small'); t[1].click(); t[2].click(); __w.click('.pdfv-arrange c-button button', 'Save as new PDF'); })()", "=document.querySelector('.pdfv-arrange c-notice')?.textContent.includes('lease (pages 2 to 3).pdf') && !document.querySelector('.pdfv-small[aria-pressed=\"true\"]') && document.querySelectorAll('.pdfv-small').length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        s("FilePdfAdd", "__w.click('.pdfv-arrange c-button button', 'Add PDF or picture')", "=[...document.querySelectorAll('.c-popup .pdfv-pdfs c-row .title')].map((t) => t.textContent).join() === 'lease.pdf,receipt.pdf,torn.pdf,beach.png'"),
        s("FilePdfAddTorn", "document.querySelectorAll('.pdfv-pdfs c-row .act')[2].click()", "=document.querySelector('.c-popup c-notice.warn')?.textContent.includes('torn.pdf') && document.querySelectorAll('.pdfv-small').length === 4"),
        s("FilePdfAdded", "document.querySelectorAll('.pdfv-pdfs c-row .act')[1].click()", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.pdfv-small')].map((t) => t.ariaLabel).slice(4).join() === 'Page 5, page 1 of receipt.pdf,Page 6, page 2 of receipt.pdf' && document.querySelectorAll('.pdfv-small[aria-pressed=\"true\"]').length === 2 && [...document.querySelectorAll('.pdfv-small img')].filter((i) => i.naturalWidth > 0).length === 6"),
        s("FilePdfAddUndone", "__w.click('.pdfv-arrange c-button button', 'Undo')", "=document.querySelectorAll('.pdfv-small').length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        // a picture as a page
        s("FilePdfAddPicture", "__w.click('.pdfv-arrange c-button button', 'Add PDF or picture'); setTimeout(() => document.querySelectorAll('.pdfv-pdfs c-row .act')[3].click(), 400)", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.pdfv-small')].at(4)?.ariaLabel === 'Page 5, page 1 of beach.png' && document.querySelectorAll('.pdfv-small img')[4]?.naturalWidth > document.querySelectorAll('.pdfv-small img')[4].naturalHeight"),
        s("FilePdfPictureUndone", "__w.click('.pdfv-arrange c-button button', 'Undo')", "=document.querySelectorAll('.pdfv-small').length === 4 && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        // a page twice and an empty one after it; the empty ones are found, and all of it is taken back
        s("FilePdfTwice", "document.querySelectorAll('.pdfv-small')[1].click(); __w.click('.pdfv-arrange c-button button', 'Duplicate'); __w.click('.pdfv-arrange c-button button', 'Add blank page')", "=(window.__note = [...document.querySelectorAll('.pdfv-small')].map((t) => t.ariaLabel).join()) === 'Page 1,Page 2,Page 3, copy of page 2,Page 4, blank,Page 5, was 3,Page 6, was 4' && document.querySelectorAll('.pdfv-small')[2].querySelector('img')?.naturalWidth > 0 && document.querySelector('.pdfv-blank').offsetHeight > 40"),
        s("FilePdfBlanks", "document.querySelectorAll('.pdfv-small')[0].click(); __w.click('.pdfv-arrange c-button button', 'Pick blank pages')", "=[...document.querySelectorAll('.pdfv-small[aria-pressed=true]')].map((t) => t.ariaLabel).join() === 'Page 4, blank' && document.querySelector('.pdfv-said').textContent === '1 page picked'"),
        s("FilePdfTwiceUndone", "document.querySelector('.pdfv-small[aria-pressed=true]').click(); __w.click('.pdfv-arrange c-button button', 'Undo'); __w.click('.pdfv-arrange c-button button', 'Undo')", "=document.querySelectorAll('.pdfv-small').length === 4 && !document.querySelector('.pdfv-small[aria-pressed=true]') && [...document.querySelectorAll('.pdfv-arrange c-button button')].some((b) => b.textContent === 'Done' && !b.disabled)"),
        s("FilePdfMoved", "(() => { const t = document.querySelector('.pdfv-small'); t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', altKey: true, bubbles: true })); document.querySelectorAll('.pdfv-small')[0].click(); __w.click('.pdfv-arrange c-button button', 'Turn right'); })()", "=[...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0' && document.querySelector('.pdfv-arrange').textContent.includes('Cancel')"),
        s("FilePdfDelete", "__w.click('.pdfv-small:nth-of-type(3)'); __w.click('.pdfv-small'); __w.click('.pdfv-arrange c-button button', 'Delete')", "=document.querySelector('.c-popup h2')?.textContent === 'Delete page 3?'"),
        s("FilePdfUndo", "__w.click('.c-popup-foot .danger'); setTimeout(() => { window.__gone = document.querySelectorAll('.pdfv-small').length; __w.click('.pdfv-arrange c-button button', 'Undo'); }, 200)", "=window.__gone === 3 && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0'"),
        // to the next file, with the pages changed: asked too
        s("FilePdfNext", "document.querySelector('.fv-bar .next button').click()", "=document.querySelector('.c-popup h2')?.textContent === 'Discard your changes?' && document.querySelector('.fv-bar .name').textContent === 'lease.pdf'"),
        s("FilePdfAsks", "__w.click('.c-popup-foot .quiet'); setTimeout(() => __w.click('c-header .home'), 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Discard your changes?' && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '2r1 1r0 3r0 4r0'"),
        s("FilePdfSaved", "__w.click('.c-popup-foot .quiet'); setTimeout(() => __w.click('.pdfv-arrange c-button button', 'Save'), 200)", "=document.querySelector('.pdfv-said')?.textContent === 'Saved' && [...document.querySelectorAll('.pdfv-small')].map((t) => Number(t.dataset.key) + 1 + 'r' + t.dataset.turn).join(' ') === '1r0 2r0 3r0 4r0' && !document.querySelector('.c-popup')"),
        s("FilePdfRead", "__w.click('.pdfv-arrange c-button button', 'Done')", "=document.querySelector('.pdfv-page .pdfv-text')?.textContent === 'Page 2' && document.querySelector('.pdfv-page').style.aspectRatio.replaceAll(' ', '') === '842/595' && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        // a word highlighted by a click, saved, still there for reading
        s("FilePdfMark", "__w.tool('Highlight'); setTimeout(() => { const t = document.querySelector('.pdfv-marks'); t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); }, 600)", "=document.querySelectorAll('.pdfv-mark').length === 1 && document.querySelector('.pdfv-mark i').offsetWidth > 20 && [...document.querySelectorAll('.pdfv-marking c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Comment,Delete,Undo,Cancel,Save' && document.querySelector('.pdfv-marking c-tabs').offsetWidth > 0"),
        // a line under a word and one through it, by the keys, the second taken off again
        s("FilePdfLined", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); for (const [name, page] of [['Underline', 1], ['Strike out', 1]]) { await __w.tool(name); await wait(150); const t = document.querySelectorAll('.pdfv-marks')[page]; t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); await wait(150); } })()", "=(() => { const l = [...document.querySelectorAll('.pdfv-lined')].map((i) => { const b = i.firstChild.getBoundingClientRect(), r = i.getBoundingClientRect(); return b.width > 20 && b.height > 0 ? (b.top + b.height / 2 - r.top) / r.height : 0; }); return l.length === 2 && l[0] > 0.9 && l[1] > 0.5 && l[1] < 0.7; })()"),
        s("FilePdfLinedUndone", "__w.click('.pdfv-marking c-button button', 'Undo')", "=document.querySelectorAll('.pdfv-lined').length === 1"),
        // a note put where the keyboard is, its words typed
        s("FilePdfNote", "__w.tool('Note'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); setTimeout(() => { document.querySelector('.c-popup textarea').value = 'Ask Anna\\nabout this'; }, 200); }, 200)", "=document.querySelector('.c-popup textarea')?.value.includes('Anna') && document.querySelector('.c-popup h2').textContent === 'Note'"),
        s("FilePdfNoted", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelectorAll('.pdfv-sign').length === 1 && document.querySelector('.pdfv-sign').offsetWidth > 8 && !document.querySelector('.c-popup')"),
        s("FilePdfDrawn", "__w.tool('Draw'); setTimeout(() => { const l = document.querySelectorAll('.pdfv-marks')[1], r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', 40, 60); for (let i = 1; i < 20; i++) at('pointermove', 40 + i * 5, 60 + (i % 5) * 4); at('pointerup', 140, 60); }, 200)", "=document.querySelectorAll('.pdfv-marks svg polyline').length === 1 && document.querySelector('.pdfv-marks svg').getBoundingClientRect().width > 100"),
        s("FilePdfText", "__w.tool('Text'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => { document.querySelector('.c-popup textarea').value = 'Paid by Zoë'; __w.click('.c-popup-foot c-button button', 'Add'); }, 200); }, 200)", "=document.querySelector('.pdfv-marks text')?.textContent === 'Paid by Zoë' && !document.querySelector('.c-popup')"),
        s("FilePdfStamp", "__w.tool('Stamp'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => __w.click('.pdfv-ready c-button button', 'Paid'), 200); }, 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Stamp' && document.querySelector('.c-popup c-field input').value === 'PAID' && document.querySelector('.c-popup c-check input').checked && document.querySelectorAll('.pdfv-ready c-button').length === 5"),
        s("FilePdfStamped", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelector('.pdfv-marks rect')?.getBoundingClientRect().width > 40 && document.querySelector('.pdfv-marks rect').parentElement.querySelectorAll('text').length === 2 && !document.querySelector('.c-popup')"),
        s("FilePdfSign", "__w.tool('Signature'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-marks')[1]; t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => { const l = document.querySelector('.pdfv-pad'), r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', 40, 90); for (let i = 1; i < 30; i++) at('pointermove', 40 + i * 8, 90 - (i % 6) * 9); at('pointerup', 280, 90); }, 200); }, 200)", "=document.querySelector('.pdfv-pad polyline')?.getBoundingClientRect().width > 150 && [...document.querySelectorAll('.c-popup-foot c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Clear,Cancel,Add'"),
        s("FilePdfSigned", "__w.click('.c-popup-foot c-button button', 'Add')", "=document.querySelectorAll('.pdfv-marks svg polyline').length === 2 && !document.querySelector('.c-popup')"),
        // an arrow drawn, held by its end and moved; an ellipse put there by the keys and made wider
        s("FilePdfShapes", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)), all = () => document.querySelectorAll('.pdfv-marks'); await __w.tool('Shapes'); await wait(200); const drag = (from, to) => { const l = all()[1], r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, [x, y]) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', from); at('pointermove', [(from[0] + to[0]) / 2, to[1]]); at('pointermove', to); at('pointerup', to); }; const box = () => all()[1].querySelector('[aria-pressed=true] i').getBoundingClientRect(); drag([300, 60], [420, 140]); await wait(150); const was = box().width; drag([420, 140], [500, 140]); await wait(150); const arrow = [Math.round(box().width - was), document.querySelectorAll('.pdfv-end').length, document.querySelector('.pdfv-marking .pdfv-said').textContent]; const choose = (label, value) => { const c = [...document.querySelectorAll('.pdfv-marking c-select')].find((x) => x.label === label && x.offsetWidth), i = c.querySelector('select'); i.value = value; i.dispatchEvent(new Event('change', { bubbles: true })); }; choose('Shape', 'ellipse'); choose('Line', '4'); const l = all()[1]; l.focus(); const key = (o) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, cancelable: true, ...o })); key({ key: 'Enter' }); await wait(150); const before = box().width; key({ key: 'ArrowRight', shiftKey: true }); key({ key: 'ArrowRight' }); await wait(150); window.__shapes = { arrow, wider: box().width > before + 1, ends: document.querySelectorAll('.pdfv-end').length, high: document.querySelector('.pdfv-marking .pdfv-bar').offsetHeight }; })()", "=((r) => r && (window.__note = JSON.stringify(r)) && Math.abs(r.arrow[0] - 80) < 3 && r.arrow[1] === 2 && r.arrow[2] === 'Arrow picked' && r.wider && r.ends === 4 && r.high < 60)(window.__shapes) && document.querySelector('.pdfv-marks ellipse').getBoundingClientRect().width > 50 && document.querySelectorAll('.pdfv-marks svg polyline').length === 4"),
        // a picture of the person's own: one that is none says so and the list stays; then it is on the page, and larger by its corner
        s("FilePdfPicture", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); await __w.tool('Picture'); await wait(200); const l = document.querySelectorAll('.pdfv-marks')[1]; l.focus(); l.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); await wait(400); document.querySelectorAll('.pdfv-pdfs c-row .act')[2].click(); })()", "=document.querySelector('.c-popup h2')?.textContent === 'Add a picture' && document.querySelectorAll('.c-popup c-row').length === 3 && document.querySelector('.c-popup c-notice')?.textContent.includes('Only JPEG and PNG') && document.querySelector('.c-popup-foot button').textContent === 'From this device'"),
        s("FilePdfPictured", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); document.querySelector('.pdfv-pdfs c-row .act').click(); await wait(600); const l = document.querySelectorAll('.pdfv-marks')[1], r = l.getBoundingClientRect(), box = () => document.querySelector('.pdfv-framed').getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: x, clientY: y })); const was = box(), same = document.querySelector('.pdfv-photo'); at('pointerdown', was.right, was.bottom); at('pointermove', was.right + 40, was.bottom + 10); at('pointermove', was.right + 90, was.bottom + 20); at('pointerup', was.right + 90, was.bottom + 20); await wait(150); const now = box(); window.__grew = [Math.round(now.width - was.width), Math.round(now.width / now.height * 100), now.left === was.left, same === document.querySelector('.pdfv-photo'), document.querySelectorAll('.pdfv-end').length]; window.__note = JSON.stringify(window.__grew); })()", "=window.__grew?.join() === '90,150,true,true,4' && document.querySelector('.pdfv-photo').naturalWidth === 300 && !document.querySelector('.c-popup')"),
        s("FilePdfMarked", "__w.click('.pdfv-marking c-button button', 'Save'); setTimeout(() => __w.click('.pdfv-marking c-button button', 'Done'), 500)", "=document.querySelectorAll('.pdfv-mark').length === 10 && document.querySelector('.pdfv-photo').naturalWidth === 300 && document.querySelector('.pdfv-photo').src.includes('/mark') && document.querySelector('.pdfv-marks ellipse') && !document.querySelector('.pdfv-end') && document.querySelectorAll('.pdfv-lined b').length === 1 && document.querySelector('.pdfv-says')?.ariaLabel.includes('Ask Anna') && !document.querySelector('.pdfv-marking') && document.querySelector('.pdfv-search').offsetWidth > 0"),
        // the comments in a list: one leads to its place, is answered there, and the list has the answer once it is saved
        s("FilePdfComments", "__w.tool('Comments'); setTimeout(() => document.querySelector('.pdfv-remark')?.click(), 500)", "=document.querySelectorAll('.pdfv-remark').length === 1 && document.querySelector('.pdfv-remark').offsetHeight > 30 && document.querySelector('.pdfv-remark').textContent.includes('Ask Anna') && document.querySelector('.pdfv-remark small').textContent === 'Page 2' && document.activeElement === document.querySelector('.pdfv-told') && document.activeElement.ariaLabel.includes('Ask Anna')"),
        s("FilePdfAnswer", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); document.querySelector('.pdfv-told').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); await wait(200); __w.click('.c-popup-foot c-button button', 'Answer'); await wait(600); window.__field = document.activeElement.closest('c-field')?.label; document.activeElement.value = 'Anna says yes'; __w.click('.c-popup-foot c-button button', 'Change'); await wait(200); __w.click('.pdfv-marking c-button button', 'Save'); await wait(600); __w.click('.pdfv-marking c-button button', 'Done'); })()", "=window.__field === 'Answer' && document.querySelector('.pdfv-remark .pdfv-answer')?.textContent === 'Anna says yes' && document.querySelector('.pdfv-remark .pdfv-answer').offsetHeight > 10 && !document.querySelector('.pdfv-marking')"),
        s("FilePdfAnswered", "document.querySelector('.pdfv-says').click(); setTimeout(() => { window.__talk = document.querySelector('.c-popup .pdfv-answer')?.textContent; document.querySelector('.c-popup').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); __w.tool('Comments'); }, 300)", "=window.__talk === 'Anna says yes' && document.querySelector('.pdfv-side').hidden && !document.querySelector('.c-popup')"),
        s("FilePdfFill", "__w.tool('Fill in'); setTimeout(() => { __w.click('.pdfv-marking c-button button', 'Next'); setTimeout(() => { const i = document.activeElement; i.value = 'Zoë Vale'; i.dispatchEvent(new Event('input', { bubbles: true })); }, 700); }, 400)", "=document.querySelector('.pdfv-place input')?.ariaLabel === 'Full name' && document.querySelector('.pdfv-place input').offsetWidth > 60 && document.querySelector('.pdfv-said').textContent === '1 of 1 filled in' && [...document.querySelectorAll('.pdfv-marking c-button button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join() === 'Undo,Next-,Cancel,Save'"),
        s("FilePdfFilled", "__w.click('.pdfv-marking c-button button', 'Save')", "=document.querySelector('.pdfv-said')?.textContent === 'Saved' && document.querySelector('.pdfv-place input').value === 'Zoë Vale' && !document.querySelector('.pdfv-kept') && ((p, i) => Math.abs(p.top - i.top) < 1 && Math.abs(p.bottom - i.bottom) < 1)(document.querySelector('.pdfv-place').getBoundingClientRect(), document.querySelector('.pdfv-place input').getBoundingClientRect())"),
        // a frame drawn on a page, its corner moved by a key, then as far from the edges on every page but the one on its side, which is too low for that; undone, so that one is saved
        s("FilePdfCrop", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); __w.click('.pdfv-marking c-button button', 'Done'); await wait(300); await __w.tool('Crop'); await wait(500); const l = document.querySelectorAll('.pdfv-crop')[1], r = l.getBoundingClientRect(), f = () => { const b = l.querySelector('.pdfv-frame').getBoundingClientRect(); return [b.left - r.left, b.top - r.top, b.width, b.height].map(Math.round).join(); }; l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); at('pointerdown', 60, 80); at('pointermove', 200, 200); at('pointermove', 460, 380); at('pointerup', 460, 380); await wait(150); const one = f(), c = l.querySelectorAll('.pdfv-end')[3]; c.focus(); c.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })); await wait(150); const wider = l.querySelector('.pdfv-frame').getBoundingClientRect().width > 405; const s = document.querySelector('.pdfv-marking c-select select'); s.value = 'all'; s.dispatchEvent(new Event('change', { bubbles: true })); await wait(150); const all = document.querySelector('.pdfv-marking .pdfv-said').textContent; __w.click('.pdfv-marking c-button button', 'Undo'); await wait(150); window.__crop = [one, wider, all, document.querySelector('.pdfv-marking .pdfv-said').textContent]; window.__note = JSON.stringify(window.__crop); })()", "=JSON.stringify(window.__crop) === JSON.stringify(['60,80,400,300', true, '3 pages changed', '1 page changed'])"),
        s("FilePdfCropped", "window.__tall = [...document.querySelectorAll('.pdfv-page')].map((p) => p.offsetHeight / p.offsetWidth); __w.click('.pdfv-marking c-button button', 'Save')", "=!document.querySelector('.pdfv-crop') && document.querySelector('.pdfv c-notice')?.textContent.includes('still in the file') && (window.__note = [...document.querySelectorAll('.pdfv-page')].map((p, i) => (p.offsetHeight / p.offsetWidth / window.__tall[i]).toFixed(2)).sort().join()) === '0.51,1.00,1.00,1.00'"),
        s("FilePdfWhole", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); await __w.tool('Crop'); await wait(300); __w.click('.pdfv-marking c-button button', 'Show whole pages'); await wait(150); window.__whole = [...document.querySelectorAll('.pdfv-crop')].map((c) => c.textContent).join(''); __w.click('.pdfv-marking c-button button', 'Save'); })()", "=window.__whole === 'All of this page shows once you save' && document.querySelector('.pdfv-where input').value !== '1' && !document.querySelector('.pdfv-crop') && document.querySelector('.pdfv c-notice')?.textContent === 'Saved.' && [...document.querySelectorAll('.pdfv-page')].every((p, i) => Math.abs(p.offsetHeight / p.offsetWidth / window.__tall[i] - 1) < 0.01)"),
        // the white edges of the page being read, then of every page: those of one size stay of one size; the whole pages again
        s("FilePdfEdges", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)), frames = () => [...document.querySelectorAll('.pdfv-crop')].map((c) => { const f = c.querySelector('.pdfv-frame').getBoundingClientRect(), r = c.getBoundingClientRect(); return [Math.round(r.width) + ' ' + Math.round(r.height), f.width < r.width - 5 || f.height < r.height - 5, Math.round(f.left - r.left) + ' ' + Math.round(f.top - r.top) + ' ' + Math.round(f.width) + ' ' + Math.round(f.height)]; }), done = async () => { for (let i = 0; i < 80 && document.querySelector('.pdfv-marking .pdfv-said').textContent.startsWith('Looking'); i++) await wait(100); await wait(150); }, says = () => document.querySelector('.pdfv-marking .pdfv-said').textContent; window.__edges = null; await __w.tool('Crop'); await wait(500); __w.click('.pdfv-marking c-button button', 'White edges'); await wait(50); await done(); const one = says(); __w.click('.pdfv-marking c-button button', 'Undo'); await wait(150); const s = document.querySelector('.pdfv-marking c-select select'); s.value = 'all'; s.dispatchEvent(new Event('change', { bubbles: true })); await wait(100); __w.click('.pdfv-marking c-button button', 'White edges'); await wait(50); await done(); const all = frames(), same = all.every((a) => all.every((b) => a[0] !== b[0] || a[2] === b[2])); window.__edges = [one, says(), all.every((f) => f[1]), same]; window.__note = JSON.stringify([window.__edges, all]); })()", "=JSON.stringify(window.__edges) === JSON.stringify(['1 page changed', '4 pages changed', true, true])"),
        s("FilePdfEdgesSaved", "__w.click('.pdfv-marking c-button button', 'Save')", "=!document.querySelector('.pdfv-crop') && document.querySelector('.pdfv c-notice')?.textContent.includes('still in the file')"),
        s("FilePdfEdgesBack", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); await __w.tool('Crop'); await wait(300); __w.click('.pdfv-marking c-button button', 'Show whole pages'); await wait(150); __w.click('.pdfv-marking c-button button', 'Save'); })()", "=!document.querySelector('.pdfv-crop') && document.querySelector('.pdfv c-notice')?.textContent === 'Saved.' && [...document.querySelectorAll('.pdfv-page')].every((p, i) => Math.abs(p.offsetHeight / p.offsetWidth / window.__tall[i] - 1) < 0.01)"),
        // two boxes put on a page, one drawn and one clicked, a total of them moved by a key, saved, then filled in and added up
        s("FilePdfMake", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__make = null; await __w.tool('Add fields'); await wait(700); const l = [...document.querySelectorAll('.pdfv-make')].filter((m) => !m.querySelector('.pdfv-field')).at(-1), r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (type, x, y) => l.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y })); const kind = async (k) => { const s = document.querySelector('.pdfv-marking c-select select'); s.value = k; s.dispatchEvent(new Event('change', { bubbles: true })); await wait(100); }; const name = async (n) => { await wait(300); const i = document.querySelector('.c-popup input'); i.value = n; i.dispatchEvent(new Event('input', { bubbles: true })); i.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); await wait(300); }; const had = l.querySelectorAll('.pdfv-field').length; at('pointerdown', 500, 60); at('pointermove', 600, 80); at('pointermove', 740, 90); at('pointerup', 740, 90); await name('Rent'); await kind('text'); l.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); at('pointerdown', 500, 130); at('pointerup', 500, 130); await wait(200); at('pointerdown', 500, 130); at('pointerup', 500, 130); await name('Heat'); await kind('total'); at('pointerdown', 500, 190); at('pointerup', 500, 190); await wait(200); at('pointerdown', 500, 190); at('pointerup', 500, 190); await wait(300); const sums = [...document.querySelectorAll('.pdfv-sums c-check')].map((c) => c.label + c.checked).join('|'); [...document.querySelectorAll('.pdfv-sums input')].filter((i) => i.checked && i.closest('c-check').label === 'Full name').forEach((i) => i.click()); await name('Total'); const t = l.querySelector('[aria-pressed=true]'), was = t?.offsetLeft; t?.focus(); t?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true, cancelable: true })); await wait(150); const to = l.querySelector('[aria-pressed=true]'); window.__make = [had, l.querySelectorAll('.pdfv-fresh').length, sums, to?.title, to?.offsetLeft > was, document.querySelector('.pdfv-marking .pdfv-said').textContent]; window.__note = JSON.stringify(window.__make); })()", "=JSON.stringify(window.__make) === JSON.stringify([0, 3, 'Full nametrue|Renttrue|Heattrue', 'Total', true, '3 added'])"),
        // two round buttons that answer one question: one alone is not saved, the second is asked for the answer only
        s("FilePdfOneOf", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__one = null; const l = document.querySelector('.pdfv-make .pdfv-fresh').closest('.pdfv-make'), r = l.getBoundingClientRect(); l.setPointerCapture = () => {}; const at = (x, y) => ['pointerdown', 'pointerup'].forEach((t) => l.dispatchEvent(new PointerEvent(t, { bubbles: true, isPrimary: true, button: 0, clientX: r.left + x, clientY: r.top + y }))); const s = document.querySelector('.pdfv-marking c-select select'); s.value = 'one'; s.dispatchEvent(new Event('change', { bubbles: true })); const type = (i, v) => { i.value = v; i.dispatchEvent(new Event('input', { bubbles: true })); }; at(500, 240); await wait(200); at(500, 240); await wait(300); let f = document.querySelectorAll('.c-popup input'); type(f[0], 'Pets'); type(f[1], 'Cat'); __w.click('.c-popup-foot c-button button', 'Add'); await wait(300); __w.click('.pdfv-marking c-button button', 'Save'); await wait(200); const alone = document.querySelector('.pdfv-marking .pdfv-wrong')?.textContent ?? ''; at(560, 240); await wait(200); at(560, 240); await wait(300); f = document.querySelectorAll('.c-popup input'); const had = [f[0]?.value, document.activeElement === f[1]]; type(f[1], 'Dog'); __w.click('.c-popup-foot c-button button', 'Add'); await wait(300); window.__one = [alone.includes('only one answer'), ...had, [...l.querySelectorAll('.pdfv-fresh')].slice(-2).map((x) => x.title).join()]; window.__note = JSON.stringify(window.__one); })()", "=JSON.stringify(window.__one) === JSON.stringify([true, 'Pets', true, 'Pets: Cat,Pets: Dog'])"),
        s("FilePdfMade", "__w.click('.pdfv-marking c-button button', 'Save')", "=!document.querySelector('.pdfv-make') && document.querySelector('.pdfv c-notice')?.textContent.includes('Choose Fill in') && !document.querySelector('.pdfv-marking')"),
        s("FilePdfTotal", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__total = null; await __w.tool('Fill in'); await wait(700); const f = (n) => [...document.querySelectorAll('.pdfv-place input')].find((i) => i.ariaLabel.startsWith(n)); const type = async (n, v) => { const i = f(n); i.value = v; i.dispatchEvent(new Event('input', { bubbles: true })); await wait(300); }; await type('Rent', '850.00'); const one = f('Total').value; await type('Heat', '75.5'); window.__total = [one, f('Total').value, f('Total').readOnly]; __w.click('.pdfv-marking c-button button', 'Save'); await wait(900); window.__total.push(f('Total').value, document.querySelector('.pdfv-said').textContent); window.__note = JSON.stringify(window.__total); })()", "=JSON.stringify(window.__total) === JSON.stringify(['850.00', '925.50', true, '925.50', 'Saved']) && !document.querySelector('.pdfv-kept')"),
        s("FilePdfOnePicked", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__one = null; const b = (n) => [...document.querySelectorAll('.pdfv-place c-check')].find((c) => c.label === 'Pets: ' + n), on = () => ['Cat', 'Dog'].map((n) => b(n).checked).join(); const seen = [on()]; b('Cat').querySelector('input').click(); await wait(200); seen.push(on()); b('Dog').querySelector('input').click(); await wait(200); seen.push(on()); __w.click('.pdfv-marking c-button button', 'Save'); await wait(900); seen.push(on(), document.querySelector('.pdfv-said').textContent); window.__one = seen; window.__note = JSON.stringify(seen); })()", "=JSON.stringify(window.__one) === JSON.stringify(['false,false', 'true,false', 'false,true', 'false,true', 'Saved'])"),
        // the filled-in form is made part of the pages, in a copy
        s("FilePdfFixed", "__w.click('.pdfv-marking c-button button', 'Done'); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => __w.click('.c-menu button', 'Save with the form fixed'), 200); }, 400)", "=document.querySelector('.pdfv c-notice')?.textContent === 'Saved as “lease (form fixed).pdf”, beside the original.'"),
        s("FilePdfRedact", "__w.tool('Redact'); setTimeout(() => { const t = document.querySelectorAll('.pdfv-cover')[1]; t.focus(); for (const key of ['ArrowRight', 'Enter']) t.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); }, 1100)", "=document.querySelectorAll('.pdfv-covered').length === 1 && document.querySelector('.pdfv-covered').offsetWidth > 20 && document.querySelector('.pdfv-said').textContent === '1 covered, on 1 page' && [...document.querySelectorAll('.pdfv-marking c-button')].filter((b) => !b.hidden).map((b) => b.textContent).join() === 'Cover every…,Undo,Cancel,Save'"),
        // every place of a word at once, and that is one step to take back
        s("FilePdfRedactEvery", "__w.click('.pdfv-marking c-button button', 'Cover every…'); setTimeout(() => { __w.type('.c-popup c-field input', 'page'); __w.click('.c-popup-foot c-button button', 'Cover'); }, 300)", "=!document.querySelector('.c-popup') && (window.__note = document.querySelector('.pdfv-said')?.textContent) === '4 covered, on 4 pages'"),
        s("FilePdfRedactBack", "__w.click('.pdfv-marking c-button button', 'Undo')", "=document.querySelector('.pdfv-said').textContent === '1 covered, on 1 page' && document.querySelectorAll('.pdfv-covered').length === 1"),
        s("FilePdfRedacted", "__w.click('.pdfv-marking c-button button', 'Save')", "=document.querySelector('.c-popup h2')?.textContent === 'Save the redacted PDF' && document.querySelector('.pdfv-left')?.textContent.includes('“Page” on page') && document.querySelector('.c-popup').textContent.includes('lease (redacted).pdf') && [...document.querySelectorAll('.c-popup-foot button')].map((b) => b.textContent).join() === 'Back,Replace original,Save'"),
        s("FilePdfRedactedKept", "__w.click('.c-popup-foot button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pdfv-cover') && document.querySelector('.pdfv-wrong c-notice')?.textContent.includes('lease (redacted).pdf') && document.querySelector('.pdfv-search').offsetWidth > 0"),
        // split by size: nothing to do for one that is small enough, and said so
        s("FilePdfSplitSize", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__size = null; [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(200); __w.click('.c-menu button', 'Split into several PDFs'); await wait(500); document.querySelectorAll('.c-popup c-choice input')[1].click(); await wait(100); const f = [...document.querySelectorAll('.c-popup c-field')].filter((x) => x.offsetHeight), seen = [f.map((x) => x.label).join()]; __w.click('.c-popup-foot c-button button', 'Split'); await wait(900); seen.push(document.querySelector('.c-popup c-notice')?.textContent); const session = Number(new URL(document.querySelector('.pdfv-tile').src).pathname.split('/')[1]); const all = await window.__TAURI__.core.invoke('pdf', { action: { do: 'parts', session, most: 1, parts: 9 } }); seen.push(all.length === document.querySelectorAll('.pdfv-page').length); __w.click('.c-popup-foot c-button button', 'Cancel'); window.__size = seen; window.__note = JSON.stringify(seen); })()", "=JSON.stringify(window.__size) === JSON.stringify(['Megabytes in each at most', 'This PDF is no larger than that already.', true]) && !document.querySelector('.c-popup')"),
        // split at the main lines of the contents list, each a file of its own
        s("FilePdfSplit", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Split into several PDFs'); setTimeout(() => { __w.type('.c-popup c-field input', '2'); window.__split = document.querySelector('.c-popup [role=status]').textContent; document.querySelectorAll('.c-popup c-choice input')[2]?.click(); }, 500); }, 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Split into several PDFs' && (window.__note = window.__split + document.querySelector('.c-popup [role=status]').textContent) && document.querySelector('.c-popup c-field').hidden && /^[0-9]+ PDFs are saved/.test(document.querySelector('.c-popup [role=status]').textContent)"),
        s("FilePdfSplitDone", "__w.click('.c-popup-foot c-button button', 'Split')", "=!document.querySelector('.c-popup') && (window.__note = document.querySelector('.pdfv c-notice')?.textContent) && /^[0-9]+ PDFs are saved beside the original.$/.test(window.__note)"),
        // pages saved as pictures
        s("FilePdfPictures", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Save pages as pictures'); setTimeout(() => { const f = document.querySelectorAll('.c-popup c-field input'); f[0].value = '2'; f[1].value = '3'; document.querySelectorAll('.c-popup c-choice input')[1].click(); }, 400); }, 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Save pages as pictures' && document.querySelectorAll('.c-popup c-field input')[1].value === '3' && document.querySelector('.c-popup c-choice').value === 'jpeg'"),
        s("FilePdfPicturesDone", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === '2 pictures are saved beside the PDF.'"),
        // a booklet of the four pages, for the printer
        s("FilePdfSheets", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Several pages on a sheet'); setTimeout(() => document.querySelectorAll('.c-popup c-choice input')[4]?.click(), 400); }, 200)", "=document.querySelector('.c-popup h2')?.textContent === 'Several pages on a sheet' && document.querySelector('.c-popup c-choice').value === '0'"),
        s("FilePdfSheetsDone", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'Saved as “lease (booklet, 2 sides).pdf”, beside the original.'"),
        // a line of the page's own text changed, seen on the page and then saved
        s("FilePdfRetype", "__w.tool('Edit text'); setTimeout(() => document.querySelector('.pdfv-lines button').click(), 1200)", "=document.querySelector('.c-popup textarea')?.value.length > 2 && document.querySelector('.c-popup h2').textContent === 'Change this line' && document.querySelector('.pdfv-lines button').offsetWidth > 20"),
        s("FilePdfRetyped", "document.querySelector('.c-popup textarea').value = 'New words'; __w.click('.c-popup-foot c-button button', 'Change')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv-retyped')?.ariaLabel === 'New words' && document.querySelector('.pdfv-said').textContent === '1 change'"),
        s("FilePdfRetypedKept", "__w.click('.pdfv-marking c-button button', 'Save'); setTimeout(() => __w.click('.pdfv-marking c-button button', 'Done'), 1200)", "=!document.querySelector('.pdfv-marking') && !document.querySelector('.pdfv-lines') && document.querySelector('.pdfv-text')?.textContent.includes('New words')"),
        // and Delete in a PDF is its viewer's: the file is still there
        s("FilePdfLeft", "for (const key of ['Delete', 'ArrowRight', 'Escape']) document.querySelector('.pdfv').dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true })); document.querySelector('.fv-act button[aria-label=Back]').click()", "=!document.querySelector('.pdfv') && [...document.querySelectorAll('.fs-row.on')].map((r) => r.dataset.id).join() === 'Taxes 2026/lease.pdf'"),
        // scanned pages, fax, JBIG2 and JPEG 2000: each picture has something on it
        s("FilePdfScans", "import('./app.js').then((a) => a.go('file', { name: 'Taxes 2026/scans.pdf' })); setTimeout(() => { const session = Number(new URL(document.querySelector('.pdfv-tile').src).pathname.split('/')[1]); Promise.all([0, 1, 2].map((page) => window.__TAURI__.core.invoke('pdf', { action: { do: 'walk_ink', session, page } }))).then((ink) => { window.__ink = ink; }); }, 1500)", "=(window.__note = `dark dots ${window.__ink}`) && window.__ink?.every((n) => n > 1000) && document.querySelector('.pdfv-tile').naturalWidth > 0"),
        // 300 pages: the first is there at once, and where a fast scroll stops
        // the page is drawn next, not after all that were scrolled past
        s("FilePdfLong", "import('./app.js').then((a) => { const t = performance.now(); window.__first = 0; a.go('file', { name: 'Taxes 2026/long.pdf' }); const look = () => { const i = document.querySelector('.pdfv-page .pdfv-tile'); if (document.querySelectorAll('.pdfv-page').length === 300 && i?.naturalWidth > 0) window.__first = performance.now() - t; else requestAnimationFrame(look); }; look(); })", "=(window.__note = `first page ${Math.round(window.__first)} ms`) && window.__first > 0 && window.__first < 500"),
        s("FilePdfFlung", "(async () => { window.__stopped = 0; const drawn = () => window.__TAURI__.core.invoke('pdf', { action: { do: 'walk_drawn' } }); const p = document.querySelector('.pdfv-pages'), was = await drawn(), t = performance.now(); await new Promise((done) => { const on = () => { const k = Math.min(1, (performance.now() - t) / 1500); p.scrollTop = p.scrollHeight * 0.8 * k; if (k < 1) requestAnimationFrame(on); else done(); }; on(); }); const end = performance.now(); const seen = () => { const v = p.getBoundingClientRect(); return [...p.children].filter((b) => { const r = b.getBoundingClientRect(); return r.bottom > v.top + 1 && r.top < v.bottom - 1; }).every((b) => b.querySelector('.pdfv-tile')?.naturalWidth > 0); }; while (!seen()) await new Promise(requestAnimationFrame); const stopped = performance.now() - end; window.__asked = await drawn() - was; window.__stopped = Math.max(1, stopped); })()", "=(window.__note = `240 pages past in 1.5 s, ${window.__asked} drawn, the page stopped at after ${Math.round(window.__stopped)} ms`) && window.__stopped > 0 && window.__stopped < 1000 && window.__asked < 100"),
        // the page stopped at is still there after the window was another size (the walk's pictures); a word on each of the
        // 300 pages: the nearest match is there while the rest is looked for, and the count ends whole
        s("FilePdfFoundAll", "(async () => { window.__first = 0; const at = document.querySelector('.pdfv-where input').value, says = () => document.querySelector('.pdfv-found').textContent; const f = document.querySelector('.pdfv-search input'); f.focus(); window.__w.type('.pdfv-search input', 'page'); const t = performance.now(); f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); while (!/[0-9]/.test(says())) await new Promise(requestAnimationFrame); window.__first = performance.now() - t; window.__at = Number(at); })()", "=(window.__note = `from page ${window.__at}, first match ${Math.round(window.__first)} ms, ${document.querySelector('.pdfv-found')?.textContent}, ${document.querySelectorAll('.pdfv-near').length} pages held`) && window.__first > 0 && window.__first < 1000 && window.__at > 235 && window.__at < 245 && /^2[34][0-9] of 300$/.test(document.querySelector('.pdfv-found').textContent) && Math.abs(document.querySelector('.pdfv-here')?.closest('.pdfv-page').dataset.page - window.__at) < 2 && document.querySelectorAll('.pdfv-near').length < 9 && document.querySelectorAll('.pdfv-page[style*=\"--pt\"]').length < 9"),
        // a PDF with a password: asked for in its place, a wrong one said and gone from the field, the right one opens it
        // all 300 pages can be printed: in two parts, and the second waits for the person
        s("FilePdfPrintLong", "(() => { window.__sent = []; window.print = () => { const all = [...document.querySelectorAll('.pdfv-print img')]; window.__sent.push([all[0].alt, all.at(-1).alt, all.length, all.every((i) => i.naturalWidth > 600)]); }; __w.tool('Print'); setTimeout(() => { const p = document.querySelector('.c-popup'); window.__asked = [...p.querySelectorAll('input')].map((i) => i.value).join() + p.querySelector('.c-popup-text').textContent; __w.click('.c-popup-foot c-button button', 'Print'); }, 200); })()", "=window.__asked === '1,300So many pages go to the printer in 2 parts, one after another.' && JSON.stringify(window.__sent) === JSON.stringify([['Page 1', 'Page 200', 200, true]]) && [...document.querySelectorAll('.c-popup-foot button')].at(-1).textContent === 'Print pages 201 to 300'"),
        s("FilePdfPrintRest", "__w.click('.c-popup-foot c-button button', 'Print pages 201 to 300')", "=JSON.stringify(window.__sent[1]) === JSON.stringify(['Page 201', 'Page 300', 100, true]) && !document.querySelector('.c-popup')"),
        s("FilePdfLocked", "import('./app.js').then((a) => a.go('file', { name: 'Taxes 2026/locked.pdf' }))", "=document.querySelector('.pdfv-locked c-field input')?.type === 'password' && document.activeElement === document.querySelector('.pdfv-locked input') && document.querySelector('.pdfv-tools').offsetHeight === 0 && !document.querySelector('.pdfv-page')"),
        s("FilePdfLockedWrong", "__w.type('.pdfv-locked input', 'open Sesame'); document.querySelector('.pdfv-locked input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelector('.pdfv-locked .wrong')?.textContent.includes('That is not the password of this PDF.') && document.querySelector('.pdfv-locked input').value === '' && !document.body.textContent.includes('open Sesame')"),
        s("FilePdfUnlocked", "__w.type('.pdfv-locked input', 'open sesame'); __w.click('.pdfv-locked c-button button', 'Open')", "=document.querySelector('.pdfv-text')?.textContent === 'Secret' && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.pdfv-tools').offsetHeight > 30 && !document.querySelector('.pdfv-locked')"),
        // it is changed as any other, without the password again, and is still one with a password: its menu says so
        s("FilePdfLockedChanged", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__held = null; __w.tool('Pages'); await wait(700); document.querySelector('.pdfv-small').click(); const press = (n) => __w.click('.pdfv-arrange c-button button', n); press('Turn right'); await wait(100); press('Save'); await wait(700); const said = document.querySelector('.pdfv-said')?.textContent; press('Done'); await wait(600); [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(200); const free = document.querySelector('.c-menu').textContent.includes('Save without the password'); document.querySelector('.c-menu').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); window.__held = [said, free, document.querySelector('.pdfv-page').style.aspectRatio.replaceAll(' ', '')]; window.__note = JSON.stringify(window.__held); })()", "=JSON.stringify(window.__held) === JSON.stringify(['Saved', true, '200/300']) && document.querySelector('.pdfv-text')?.textContent === 'Secret' && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && !document.querySelector('.pdfv-locked') && !document.querySelector('.c-menu')"),
        // one without its password, and one with a new one: the two typed must be the same, and neither stays in the window
        s("FilePdfFreed", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__freed = null; const pick = async (n) => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', n); await wait(500); }; await pick('Save without the password'); const one = document.querySelector('.pdfv c-notice')?.textContent; await pick('Save with a password'); const f = [...document.querySelectorAll('.c-popup input')]; __w.type('.c-popup input', 'open sesame'); f[1].value = 'open Sesame'; f[1].dispatchEvent(new Event('input', { bubbles: true })); __w.click('.c-popup-foot c-button button', 'Save'); await wait(200); window.__freed = [one, f.length, document.querySelector('.c-popup').textContent.includes('The two are not the same.'), Boolean(document.querySelector('.c-popup c-meter b')?.textContent)]; window.__note = JSON.stringify(window.__freed); })()", "=JSON.stringify(window.__freed) === JSON.stringify(['Saved as “lease (unlocked).pdf”, beside the original.', 2, true, true])"),
        s("FilePdfLockedCopy", "(() => { const f = [...document.querySelectorAll('.c-popup input')]; f[1].value = 'open sesame'; f[1].dispatchEvent(new Event('input', { bubbles: true })); window.__fields = f; __w.click('.c-popup-foot c-button button', 'Save'); })()", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'Saved as “lease (locked).pdf”, beside the original.' && window.__fields.every((f) => !f.value)"),
        // a smaller copy: a small one says that it is one already, one with a photo becomes much smaller
        s("FilePdfLighter", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); window.__light = null; [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(150); __w.click('.c-menu button', 'Save a smaller copy'); await wait(300); __w.click('.c-popup-foot c-button button', 'Save'); await wait(500); window.__light = document.querySelector('.c-popup c-notice')?.textContent; __w.click('.c-popup-foot c-button button', 'Cancel'); const a = await import('./app.js'); a.go('file', { name: 'Taxes 2026/photo.pdf' }); })()", "=window.__light?.includes('hardly get smaller') && !document.querySelector('.c-popup') && document.querySelectorAll('.pdfv-page').length === 1 && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        s("FilePdfLighterAsk", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Save a smaller copy'); setTimeout(() => document.querySelectorAll('.c-popup c-choice input')[1].click(), 200); }, 150)", "=document.querySelectorAll('.c-popup c-choice input')[1]?.checked"),
        s("FilePdfLighterCopy", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && (window.__note = document.querySelector('.pdfv c-notice')?.textContent) && /^Saved as “photo .smaller..pdf”, beside the original. [0-9]+ KB in place of 1.6 MB.$/.test(window.__note)"),
        // the page's own picture: dragged, made smaller by its corner and saved; taken out, and back
        s("FilePdfShift", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const b = () => document.querySelector('.pdfv-shift button'); const drag = async (on, dx, dy) => { const r = on.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; b().setPointerCapture = () => {}; const at = (type, x, y) => on.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, pointerType: 'mouse', clientX: x, clientY: y })); at('pointerdown', x, y); at('pointermove', x + dx / 2, y + dy / 2); at('pointermove', x + dx, y + dy); at('pointerup', x + dx, y + dy); await wait(50); }; window.__at = null; await __w.tool('Edit pictures'); await wait(900); const r = b().getBoundingClientRect(); await drag(b(), -20, 70); const n = b().getBoundingClientRect(); window.__at = [n.left - r.left, n.top - r.top, n.width - r.width].map(Math.round).join(); })()", "=window.__at === '-20,70,0' && document.querySelector('.pdfv-said').textContent === '1 picture changed' && [...document.querySelectorAll('.pdfv-marking c-button button')].some((x) => x.textContent === 'Save' && !x.disabled) && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        s("FilePdfShifted", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const b = () => document.querySelector('.pdfv-shift button'); const drag = async (on, dx, dy) => { const r = on.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; b().setPointerCapture = () => {}; const at = (type, x, y) => on.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, button: 0, pointerType: 'mouse', clientX: x, clientY: y })); at('pointerdown', x, y); at('pointermove', x + dx / 2, y + dy / 2); at('pointermove', x + dx, y + dy); at('pointerup', x + dx, y + dy); await wait(50); }; window.__at = null; const r = b().getBoundingClientRect(); await drag(b().querySelector('.pdfv-end'), -r.width / 2, -r.height / 2); await wait(900); const n = b().getBoundingClientRect(); __w.click('.pdfv-marking c-button button', 'Save'); await wait(1500); const k = b().getBoundingClientRect(); window.__at = [n.width / r.width, k.width / n.width, 1 + (k.left - n.left) / 100, 1 + (k.top - n.top) / 100].map((v) => v.toFixed(1)).join(); })()", "=window.__at === '0.5,1.0,1.0,1.0' && document.querySelector('.pdfv-said').textContent === 'Saved' && document.querySelector('.pdfv-marking c-button button:not([disabled])').textContent === 'Done'"),
        s("FilePdfShiftOut", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); const b = document.querySelector('.pdfv-shift button'); window.__at = null; b.focus(); b.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true })); await wait(700); const gone = b.hidden; __w.click('.pdfv-marking c-button button', 'Undo'); await wait(700); window.__at = [gone, b.hidden, document.querySelector('.pdfv-said').textContent.startsWith('Drag')].join(); await wait(100); __w.click('.pdfv-marking c-button button', 'Done'); })()", "=window.__at === 'true,false,true' && !document.querySelector('.pdfv-marking') && !document.querySelector('.pdfv-shift')"),
        // a paragraph is changed as one, and its lines are broken anew; what is under it stays
        s("FilePdfParagraph", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { __w.tool('Edit text'); setTimeout(() => document.querySelector('.pdfv-lines button').click(), 1200); }, 1200); })", "=document.querySelector('.c-popup textarea')?.value === 'The rent is 850 euros a month and is paid on the first day of each month, by bank or in cash.' && document.querySelector('.c-popup h2').textContent === 'Change this paragraph' && document.querySelectorAll('.pdfv-lines button').length === 2"),
        s("FilePdfParagraphChanged", "document.querySelector('.c-popup textarea').value = 'The rent is 850 euros a month and is to be paid in full on the first day of each month, by bank or in cash. The tenant pays for water.'; __w.click('.c-popup-foot c-button button', 'Change')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv-retyped')?.ariaLabel.endsWith('pays for water.') && document.querySelector('.pdfv-said').textContent === '1 change'"),
        s("FilePdfParagraphKept", "__w.click('.pdfv-marking c-button button', 'Save'); setTimeout(() => __w.click('.pdfv-marking c-button button', 'Done'), 1200)", "=!document.querySelector('.pdfv-marking') && (window.__note = document.querySelector('.pdfv-text')?.textContent) && ['to be paid in full on the first day of', 'Signed'].every((t) => window.__note.includes(t))"),
        // two versions side by side: the words that changed and what else looks different, one after the other
        s("FilePdfCompareWith", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => __w.click('.c-menu button', 'Compare'), 200); }, 1200); })", "=document.querySelector('.c-popup h2')?.textContent === 'Compare with' && document.querySelectorAll('.c-popup c-row').length === 4 && document.querySelector('.c-popup c-row').textContent.includes('This PDF on')"),
        s("FilePdfCompare", "document.querySelector('.c-popup c-row button').click()", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv-both .pdfv-said')?.textContent === '1 of 3 differences.' && [...document.querySelectorAll('.pdfv-found-all button')].map((b) => b.textContent).join('|') === 'Page 1800850|Page 1Signed|Page 1Looks different' && [...document.querySelectorAll('.pdfv-both-page img')].every((i) => i.naturalWidth > 0) && document.querySelectorAll('.pdfv-both-page i').length === 2"),
        s("FilePdfCompareNext", "document.querySelector('.pdfv-both [aria-label=\"Next difference\"]').click(); setTimeout(() => document.querySelector('.pdfv-both [aria-label=\"Next difference\"]').click(), 200)", "=document.querySelector('.pdfv-both .pdfv-said')?.textContent === '3 of 3 differences.' && ((b) => b && Math.abs(parseFloat(b.style.left) - 66) < 4 && Math.abs(parseFloat(b.style.top) - 75) < 4)(document.querySelector('.pdfv-both-was .pdfv-both-page i'))"),
        s("FilePdfCompared", "__w.click('.pdfv-both c-button button', 'Done')", "=!document.querySelector('.pdfv-both') && document.querySelector('.pdfv-tools').offsetHeight > 0 && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        // what a PDF says of itself is changed, and a copy says none of it
        // a file attached to the PDF, saved out of it and taken out again
        s("FilePdfAttached", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => __w.click('.c-menu button', 'Attached files'), 200); setTimeout(() => { window.__none = document.querySelector('.c-popup .pdfv-said')?.textContent; __w.click('.c-popup-foot c-button button', 'Attach a file'); }, 700); }, 1200); })", "=window.__none === 'No file is attached to this PDF.' && document.querySelectorAll('.c-popup').length === 2 && document.querySelectorAll('.c-popup .pdfv-pdfs c-row').length === 3"),
        s("FilePdfAttach", "document.querySelectorAll('.c-popup .pdfv-pdfs c-row .act')[1].click()", "=document.querySelectorAll('.c-popup').length === 1 && document.querySelectorAll('.c-popup c-row').length === 1 && document.querySelector('.c-popup c-row .text').textContent === 'receipt.pdf' && /^[0-9]+ (bytes|KB)$/.test(document.querySelector('.c-popup c-row .meta').textContent) && document.querySelector('.pdfv c-notice')?.textContent === '“receipt.pdf” is attached.'"),
        s("FilePdfAttachedSaved", "__w.click('.c-popup c-row .act', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'Saved in Files as “receipt.pdf”, beside the PDF.'"),
        s("FilePdfDetach", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => __w.click('.c-menu button', 'Attached files'), 200); setTimeout(() => { __w.click('.c-popup c-row .act', 'Remove'); setTimeout(() => document.querySelector('.c-popup c-row .act.danger').click(), 200); }, 800)", "=document.querySelector('.c-popup .pdfv-said')?.textContent === 'No file is attached to this PDF.' && document.querySelector('.pdfv c-notice')?.textContent === '“receipt.pdf” is removed.'"),
        s("FilePdfDetails", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Details'); setTimeout(() => __w.type('.c-popup c-field input', 'The lease'), 500); }, 200); }, 1200); })", "=document.querySelector('.c-popup h2')?.textContent === 'Details' && document.querySelector('.c-popup c-field input').value === 'The lease' && document.querySelectorAll('.c-popup c-field').length === 4"),
        s("FilePdfDetailsSaved", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'The details are saved.'"),
        s("FilePdfBare", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Details'); setTimeout(() => { window.__title = document.querySelector('.c-popup c-field input').value; __w.click('.c-popup c-button button', 'Save a copy without them'); }, 500); }, 200)", "=!document.querySelector('.c-popup') && window.__title === 'The lease' && document.querySelector('.pdfv c-notice')?.textContent === 'Saved as “text (no hidden information).pdf”, beside the original.'"),
        // the contents list: a PDF without one gets it, and its lines are put under one another; a page that is not there is not saved
        s("FilePdfContentsNew", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Change the contents list'); setTimeout(() => { __w.type('.c-popup .pdfv-heading input', 'Rent'); __w.click('.c-popup-foot c-button button', 'Add this page'); setTimeout(() => { __w.type('.pdfv-heading:last-child input', 'How to pay'); __w.type('.pdfv-heading:last-child c-field:nth-child(2) input', '7'); __w.click('.c-popup-foot c-button button', 'Save'); }, 200); }, 600); }, 200); }, 1200); })", "=document.querySelectorAll('.c-popup .pdfv-heading').length === 2 && document.querySelector('.pdfv-heading:last-child [role=alert]:not(:empty)')?.textContent === '1 to 1'"),
        s("FilePdfContentsUnder", "__w.type('.pdfv-heading:last-child c-field:nth-child(2) input', '1'); document.querySelector('.pdfv-heading:last-child c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Put under the line above'), 200)", "=!document.querySelector('.c-menu') && document.querySelector('.pdfv-heading:last-child')?.style.getPropertyValue('--deep') === '1' && document.querySelector('.pdfv-heading:last-child input').value === 'How to pay'"),
        s("FilePdfContentsSaved", "__w.click('.c-popup-foot c-button button', 'Save'); setTimeout(() => document.querySelector('.pdfv-tools button[aria-label=Contents]')?.click(), 1200)", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'The contents list is saved.' && [...document.querySelectorAll('.pdfv-side button')].map((b) => b.textContent + b.style.getPropertyValue('--deep')).join() === 'Rent0,How to pay1'"),
        // the numbers and the watermark over a PDF's pages: put on, changed and taken off
        s("FilePdfNumbers", "import('./app.js').then((a) => { a.go('file', { name: 'Taxes 2026/text.pdf' }); setTimeout(() => { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Page numbers'); setTimeout(() => { const pick = document.querySelectorAll('.c-popup select')[0]; pick.value = 'Page {n} of {of}'; pick.dispatchEvent(new Event('change', { bubbles: true })); }, 500); }, 200); }, 1200); })", "=document.querySelector('.c-popup h2')?.textContent === 'Page numbers' && document.querySelector('.c-popup [role=status]')?.textContent.includes('“Page 1 of 1”') && ![...document.querySelectorAll('.c-popup-foot c-button')].some((b) => !b.hidden && b.textContent === 'Take off')"),
        s("FilePdfNumbered", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'The pages are numbered.' && document.querySelector('.pdfv-text')?.textContent.includes('Page 1 of 1')"),
        s("FilePdfWords", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(200); __w.click('.c-menu button', 'Words on every page'); await wait(500); document.querySelector('.c-popup c-field input').value = 'Rental contract'; __w.click('.c-popup-foot c-button button', 'Save'); })()", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'The words are on the pages.' && ((t) => t.includes('Rental contract') && t.includes('Page 1 of 1'))(document.querySelector('.pdfv-text')?.textContent ?? '')"),
        s("FilePdfWatermark", "[...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); setTimeout(() => { __w.click('.c-menu button', 'Watermark'); setTimeout(() => { document.querySelector('.c-popup c-field input').value = 'Draft'; __w.click('.c-popup-foot c-button button', 'Save'); }, 500); }, 200)", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'Every page has the watermark.' && document.querySelector('.pdfv-text')?.textContent.includes('Draft')"),
        // a picture in the place of the words: chosen, seen in the popup, and on every page once saved
        s("FilePdfWaterPicture", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(200); __w.click('.c-menu button', 'Watermark'); await wait(500); document.querySelectorAll('.c-popup c-choice input')[1].click(); await wait(100); __w.click('.c-popup c-button button', 'Choose a picture'); await wait(500); document.querySelector('.pdfv-pdfs button').click(); })()", "=document.querySelector('.c-popup .pdfv-mild')?.clientHeight > 40 && [...document.querySelectorAll('.c-popup-foot c-button button')].map((b) => b.textContent).join() === 'Take off,Cancel,Save'"),
        s("FilePdfWaterPictured", "__w.click('.c-popup-foot c-button button', 'Save')", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'Every page has the watermark.' && document.querySelector('.pdfv-text') && !document.querySelector('.pdfv-text').textContent.includes('Draft') && document.querySelector('.pdfv-tile')?.naturalWidth > 0"),
        s("FilePdfUnmarked", "(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)); for (const what of ['Watermark', 'Words on every page', 'Page numbers']) { [...document.querySelectorAll('.pdfv-tools button')].find((x) => x.ariaLabel === 'More').click(); await wait(200); __w.click('.c-menu button', what); await wait(500); __w.click('.c-popup-foot c-button button', 'Take off'); await wait(900); } })()", "=!document.querySelector('.c-popup') && document.querySelector('.pdfv c-notice')?.textContent === 'The page numbers are taken off.' && ((t) => t.includes('Signed') && !t.includes('Draft') && !t.includes('Rental') && !t.includes('Page 1'))(document.querySelector('.pdfv-text')?.textContent ?? '')"),
        s("FilePdfLongLeft", "import('./app.js').then((a) => a.go('files', { folder: 'Taxes 2026', sel: 'Taxes 2026/lease.pdf' }))", "=!document.querySelector('.pdfv') && document.querySelector('.fs-row.on')?.dataset.id === 'Taxes 2026/lease.pdf'"),
        // Files looks through its own names from the header, as Git does
        s("FilesSearch", "document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'lake')", "=document.activeElement === document.querySelector('c-header .search input') && !!document.querySelector('.fs-body [data-id]') && [...document.querySelectorAll('.fs-body [data-id]')].every((r) => r.dataset.id.toLowerCase().includes('lake')) && !document.querySelector('.results')"),
        s("FilesSearchOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", ".fv-stage"),
        // what the files say inside: the line in the list, and the file opened there
        s("FilesInside", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => { document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'ladder'); }, 400); })", "=document.querySelector('.fs-row.said')?.dataset.id === 'Lake house plan.md' && document.querySelector('.fs-row .found-line').textContent.includes('Ask Ravi for the long ladder') && document.querySelector('.fs-row .found-line b').textContent === 'ladder' && document.querySelector('.fs-foot').textContent === '3 files not read yet' && document.querySelectorAll('.fs-row').length === 1"),
        s("FilesInsideOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelector('.fv-page.md') && (!CSS.highlights || [...CSS.highlights.get('found') ?? []].map(String).join() === 'ladder')"),
        s("FilesInsideSheet", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => { document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'tall wide'); }, 400); })", "=document.querySelector('.fs-row.said')?.dataset.id === 'School/Budget.xlsx' && document.querySelector('.found-line .at').textContent === 'Merged, row 2'"),
        s("FilesInsideSheetOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelector('.pv-sheets [role=tab][aria-selected=true]')?.textContent === 'Merged' && document.querySelector('.pv-sheet .found')?.offsetHeight > 0"),
        s("FilesInsideTable", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => { document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'february'); }, 400); })", "=document.querySelector('.fs-row.said')?.dataset.id === 'Summer/Budget 2027.csv'"),
        s("FilesInsideTableOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelectorAll('.pv-table .found').length === 1 && document.querySelector('.pv-table .found').textContent.includes('February')"),
        s("FilesInsideWord", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => { document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'what the note'); }, 400); })", "=document.querySelector('.fs-row.said')?.dataset.id === 'School/Report.docx'"),
        s("FilesInsideWordOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelector('.fv-box c-preview')?.dataset.state === 'done' && (!CSS.highlights || CSS.highlights.get('found')?.size === 3)"),
        s("FilesInsidePdf", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => { document.querySelector('c-header .search input').focus(); __w.type('c-header .search input', 'page 3'); }, 400); })", "=[...document.querySelectorAll('.fs-row.said .at')].some((e) => e.textContent === 'Page 3')"),
        s("FilesInsidePdfOpen", "document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelector('.pdfv-where input')?.value === '3' && document.querySelector('.pdfv-found').textContent === '1 of 1'"),
        s("SearchInside", "import('./app.js').then((a) => a.go('search', { query: 'ladder' }))", "=document.querySelector('.results .hit.said .found-line')?.textContent.includes('long ladder')"),
        s("SearchInsideOpen", "document.querySelector('.results .hit.said').click()", ".fv-page.md"),
        s("FilesBuckets", "import('./app.js').then((a) => { a.go('files'); setTimeout(() => __w.click('.fs c-sidebar button', 'Buckets'), 400); })", "=document.querySelectorAll('.buckets c-row').length >= 1 && document.querySelector('.buckets form')"),
        // and a screen with no search of its own looks through every app
        s("Search", "import('./app.js').then((a) => { a.go('settings'); setTimeout(() => { __w.type('c-header .search input', 'lake'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 400); })", ".results .hit"),
        s("GitHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", "=document.querySelector('.git-home .main-col .empty') && document.querySelectorAll('.git-home .member-row').length === 3 && document.querySelector('c-header .search input').placeholder === 'Search code and repositories'"),
        s("GitNew", "__w.click('.git-home .head a.gbtn', 'New')", "#repo-name"),
        s("GitNewBadName", "__w.type('#repo-name', 'Gar den'); __w.click('.new-form button[type=submit]')", "=document.querySelector('.new-form .said').textContent === \"Letters, digits, '.', '_' and '-', starting with a letter or digit\""),
        // made on a slow network: the repository shows within 300 ms, saving, and is saved behind it
        still("GitSlowNetwork", "__w.world({ gitSlow: 800 })", "#repo-name", "only the walk's network changes: the page stays as it is"),
        s("GitCreated", "(() => { window.__made = -1; const t = performance.now(); __w.type('#repo-name', 'garden'); __w.type('#repo-about', 'Where and when to plant.'); __w.click('.new-form button[type=submit]'); setTimeout(() => { window.__made = document.querySelector('.empty-repo .push') && document.querySelector('.saving') ? performance.now() - t : -1; }, 0) })()", "=window.__made >= 0 && window.__made < 300 && !document.querySelector('.saving') && document.querySelector('.empty-repo .push')?.textContent.includes('commonty://david/garden') && document.querySelector('c-repohead c-badge').textContent === 'Private'"),
        s("GitPushed", "__w.world({ gitSlow: 0, gitPush: 'garden' }).then(() => __w.click('c-repohead .tabs a', 'Code'))", "=[...document.querySelectorAll('.frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md' && document.querySelector('.readme .md h1')?.textContent === 'Garden planner' && !document.querySelector('.readme script') && document.title !== 'pwned' && document.querySelector('.last-bar .cmsg').textContent === 'Beans, and watering'"),
        s("GitLastCommits", "", "=[...document.querySelectorAll('.frow a.cmsg')].map((m) => m.textContent).join() === 'First planting,Beans, and watering,First planting'"),
        s("GitClone", "__w.click('.tools .gbtn.primary', 'Clone')", "=!document.querySelector('.clone-pop').hidden && document.querySelector('.clone-pop').textContent.includes('commonty://david/garden') && !document.querySelector('.clone-pop').textContent.includes('https://')"),
        s("GitKeep", "document.querySelector('.clone-pop c-keep button').click()", "=document.querySelector('.clone-pop c-keep.kept')?.textContent.startsWith('Downloaded')"),
        s("GitLetGo", "document.querySelector('.clone-pop c-keep button').click()", "=document.querySelector('.clone-pop c-keep')?.textContent.startsWith('Keep on this device') && !document.querySelector('.clone-pop c-keep.kept')"),
        s("GitDownload", "__w.click('.clone-pop c-button button', 'Download zip')", "=[...document.querySelectorAll('.c-toast')].some((t) => /Saved to .*garden-main.*[.]zip/.test(t.textContent))"),
        s("GitBranchPicker", "__w.click('.tools .pop-wrap > .gbtn')", "=!document.querySelector('.branches-pop').hidden && document.querySelector('.branches-pop .item[aria-checked=true]')?.textContent === 'main'"),
        s("GitFolder", "__w.click('.frow .fname', 'src')", "=document.querySelector('.crumbs .here')?.textContent === 'src' && [...document.querySelectorAll('.frow .fname')].some((f) => f.textContent === 'main.rs')"),
        s("GitFile", "__w.click('.frow .fname', 'main.rs')", "=document.querySelectorAll('c-code .line').length === 5 && document.querySelector('c-code .lines').textContent.includes('println!(\"water\");') && document.querySelector('c-tree .leaf.on')?.textContent === 'main.rs'"),
        s("GitGoToFile", "__w.type('c-tree .find input', 'notes')", "=[...document.querySelectorAll('c-tree .leaf')].some((t) => t.textContent === 'docs/notes.md')"),
        s("GitCommits", "__w.click('c-repohead .tabs a', 'Commits')", "=document.querySelectorAll('.crow').length === 2 && document.querySelector('.crow .cmsg').textContent === 'Beans, and watering'"),
        s("GitCommit", "__w.click('.crow .cmsg', 'Beans, and watering')", "=[...document.querySelectorAll('c-diff .row.add .t')].some((t) => t.textContent === '    println!(\"water\");') && [...document.querySelectorAll('c-diff .row.del .t')].some((t) => t.textContent === '    println!(\"plant\");') && document.querySelector('.commit-card .body')?.textContent === 'The second season.'"),
        s("GitTags", "__w.click('c-repohead .tabs a', 'Tags')", "=document.querySelector('.git main h1')?.textContent === 'Tags' && !document.querySelector('.git main').textContent.includes('Loading…') && document.querySelector('c-repohead .tabs a[aria-selected=true]')?.textContent === 'Tags'"),
        s("GitBranches", "__w.click('c-repohead .tabs a', 'Branches')", "=document.querySelectorAll('.brow').length === 1 && document.querySelector('.brow c-badge')?.textContent === 'Default'"),
        s("GitNewBranch", "__w.click('.tools .gbtn', 'New branch'); __w.type('.new-branch input', 'winter'); __w.click('.new-branch button[type=submit]')", "=document.querySelectorAll('.brow').length === 2"),
        s("GitDeleteBranch", "__w.click('.brow .del')", ".brow .ask"),
        s("GitBranchDeleted", "__w.click('.brow .gbtn.danger', 'Delete')", "=document.querySelectorAll('.brow').length === 1"),
        // tabs on a slow network: each drawn within 50 ms from what was read before or read behind
        still("GitTabSlow", "__w.world({ gitSlow: 800 })", ".brow", "only the walk's network changes: the page stays as it is"),
        s("GitTabSettings", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Settings'); setTimeout(() => { window.__tab = document.querySelector('.setting input')?.value === 'garden' ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabCode", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Code'); setTimeout(() => { window.__tab = document.querySelectorAll('.frow .fname').length === 3 ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabCommits", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Commits'); setTimeout(() => { window.__tab = document.querySelectorAll('.crow').length === 2 ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabReleases", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Releases'); setTimeout(() => { window.__tab = (document.querySelector('.rels .rel') || document.querySelector('.rels .empty')?.textContent === 'No releases yet') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabActions", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Actions'); setTimeout(() => { window.__tab = (document.querySelector('.rrows .rrow') || document.querySelector('.rrows .empty')?.textContent === 'No runs yet') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabPackages", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Packages'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Packages' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabActivity", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Activity'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Activity' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabImages", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Images'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Images' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        still("GitTabFast", "__w.world({ gitSlow: 0 })", ".git", "only the walk's network changes: the page stays as it is"),
        s("GitIssues", "__w.click('c-repohead .tabs a', 'Issues')", "=document.querySelector('.trows .empty')?.textContent === 'No open issues' && document.querySelector('.states .state[aria-current=page]')?.textContent === '0 Open'"),
        s("GitNewIssue", "__w.click('.tools a.gbtn', 'New issue')", "#issue-title"),
        s("GitIssueOpened", "__w.type('#issue-title', 'Frost dates are wrong'); __w.type('#issue-body', '**Tomatoes** go out too early.'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead .num')?.textContent === ' #1' && document.querySelector('.tcomment.first .cbody strong')?.textContent === 'Tomatoes' && document.querySelector('.tstatus c-badge')?.textContent === 'Open'"),
        s("GitIssueComment", "__w.type('#comment-text', 'Moved to *May*.'); __w.click('.talk-box button[type=submit]')", "=document.querySelectorAll('.tcomment').length === 2 && document.querySelector('.tcomment:not(.first) .cbody em')?.textContent === 'May'"),
        s("GitIssueLabel", "__w.type('.add-label', 'bug'); document.querySelector('.label-form').requestSubmit()", "=[...document.querySelectorAll('.tlabels .glabel')].map((l) => l.textContent).join() === 'bug'"),
        s("GitIssueClosed", "__w.click('.talk-box .gbtn', 'Close as done')", "=document.querySelector('.tstatus c-badge')?.textContent === 'Closed' && [...document.querySelectorAll('.talk-box .gbtn')].some((b) => b.textContent === 'Reopen')"),
        s("GitIssuesOpenNone", "__w.click('c-repohead .tabs a', 'Issues')", "=document.querySelector('.trows .empty')?.textContent === 'No open issues' && [...document.querySelectorAll('.states .state')].map((s) => s.textContent).join() === '0 Open,1 Closed'"),
        s("GitIssuesClosed", "__w.click('.states .state', 'Closed')", "=[...document.querySelectorAll('.trow .ttitle')].map((t) => t.textContent).join() === 'Frost dates are wrong' && document.querySelector('.trow .glabel')?.textContent === 'bug'"),
        s("GitPulls", "__w.world({ gitBranch: 'garden' }).then(() => __w.click('c-repohead .tabs a', 'Pull requests'))", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests'"),
        s("GitNewPull", "__w.click('.tools a.gbtn', 'New pull request')", "=document.querySelector('#pull-head')?.value === 'beans' && document.querySelector('#pull-base')?.value === 'main' && document.querySelector('#pull-title')?.value === 'Beans'"),
        s("GitPullOpened", "__w.type('#pull-title', 'Where the beans go'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead .num')?.textContent === ' #2' && document.querySelector('.tstatus .branches')?.textContent === '· beans into main' && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge' && document.querySelector('.tside.checks .note')?.textContent === 'No checks on this revision' && [...document.querySelectorAll('.tevent')].some((e) => e.textContent.includes('opened revision 1'))"),
        s("GitPullFiles", "__w.click('.thread-main c-tabs a', 'Files')", "=document.querySelectorAll('.pull-file').length > 0 && document.querySelectorAll('.pull-file').length === document.querySelectorAll('.pull-file-row').length - 1 && document.querySelector('c-diff button.n')"),
        s("GitPullLine", "document.querySelector('c-diff button.n').click(); setTimeout(() => { __w.type('.line-form textarea', 'How far apart?'); __w.click('.line-form c-button button', 'Comment'); }, 300)", "=document.querySelector('c-diff .under .line-talk')?.textContent.includes('How far apart?') && !document.querySelector('.line-form')"),
        s("GitPullBack", "__w.click('.thread-main c-tabs a', 'Conversation')", "=document.querySelector('.tcomment a.where')?.textContent.endsWith('revision 1') && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge'"),
        s("GitPullMerged", "document.querySelector('.tside.merge select').value = 'squash'; __w.click('.tside.merge .gbtn', 'Merge')", "=document.querySelector('.tstatus c-badge')?.textContent === 'Merged' && document.querySelector('.tevent.merged')?.textContent.includes('merged') && !document.querySelector('.tside.merge')"),
        s("GitMergedBranch", "", "=[...document.querySelectorAll('.tside')].some((c) => !c.hidden && c.querySelector('h2')?.textContent === 'Branch' && c.textContent.includes('beans'))"),
        s("GitMergedBranchGone", "__w.click('.tside c-button button', 'Delete branch'); setTimeout(() => __w.click('.c-popup button', 'Delete branch'), 300)", "=![...document.querySelectorAll('.tside')].some((c) => !c.hidden && c.querySelector('h2')?.textContent === 'Branch') && !document.querySelector('.c-popup')"),
        s("GitPullsOpenNone", "__w.click('c-repohead .tabs a', 'Pull requests')", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests' && [...document.querySelectorAll('.states .state')].map((s) => s.textContent).join() === '0 Open,1 Closed'"),
        s("GitPullsMerged", "__w.click('.states .state', 'Closed')", "=[...document.querySelectorAll('.trow .ttitle')].map((t) => t.textContent).join() === 'Where the beans go' && document.querySelector('.trow .st-merged')"),
        s("GitMergedCommit", "__w.click('c-repohead .tabs a', 'Commits')", "=document.querySelector('.crow .cmsg')?.textContent === 'Where the beans go (#2)'"),
        s("GitActivity", "__w.click('c-repohead .tabs a', 'Activity')", "=Boolean(document.querySelector('c-year .days:not(.l0)')) && /^[1-9][0-9]* commits? in the last year/.test(document.querySelector('.year-top b').textContent) && document.querySelector('.rows-of').textContent.includes('0 open · 1 closed') && document.querySelector('.year-card .note') !== null"),
        // the account's own year: this one repository's, and the way back to it
        s("GitAccountActivity", "window.__year = document.querySelector('.year-top b').textContent; __w.click('c-repohead .owner')", "=(window.__note = `${window.__year}: ${document.querySelector('.git-profile .year-card')?.textContent.slice(0, 200)}`) && document.querySelector('.git-profile .who h1')?.textContent === 'david' && document.querySelector('.git-profile .year-top b')?.textContent === window.__year && Boolean(document.querySelector('.git-profile c-year .days:not(.l0)')) && !document.querySelector('.git-profile .year-card p.note') && [...document.querySelectorAll('.git-profile .year-card .about-line span:not(.note, .icon)')].map((r) => r.textContent).join() === 'garden'"),
        s("GitAccountRepo", "__w.click('.git-profile .year-card .about-line', 'garden')", "=document.querySelector('c-repohead .repo')?.textContent === 'garden' && document.querySelector('.year-top b')?.textContent === window.__year && !document.querySelector('.git-profile')"),
        s("GitSettings", "__w.click('c-repohead .tabs a', 'Settings')", "=document.querySelector('.settings-page input[aria-label=\\'Repository name\\']')?.value === 'garden'"),
        s("GitSettingsActions", "__w.click('.settings-side a', 'Actions')", "=document.querySelector('.ci-secrets .rrows')?.textContent === 'No secrets' && document.querySelector('select[aria-label=\\'When a job fails\\']:enabled')?.value === 'default'"),
        // an environment with a secret of its own, and a branch rule, each made and there after
        s("GitEnvironment", "(() => { const f = [...document.querySelectorAll('.ci-secrets')].find((c) => c.querySelector('h2').textContent === 'Environments').querySelector(':scope > form'); f.querySelector('c-field').value = 'production'; f.querySelector('c-check input').click(); f.querySelector('button[type=submit]').click(); })()", "=[...document.querySelectorAll('.ci-secrets .rrow')].some((r) => r.textContent.includes('production') && r.textContent.includes('the default branch; each run waits for your approval'))"),
        s("GitEnvironmentSecret", "(() => { const d = [...document.querySelectorAll('.ci-secrets details')].find((x) => x.textContent.includes('production')); d.open = true; const [name, value] = d.querySelectorAll('c-field'); name.value = 'DEPLOY_TOKEN'; value.value = 'made up'; d.querySelector('button[type=submit]').click(); })()", "=[...document.querySelectorAll('.ci-secrets .rrow.ci-of')].some((r) => r.textContent.includes('DEPLOY_TOKEN')) && !document.querySelector('.settings-page').textContent.includes('made up')"),
        s("GitRules", "__w.click('.settings-side a', 'Branch and tag rules')", "=document.querySelector('.rule-page .setting .note')?.textContent.startsWith('No rules')"),
        s("GitRule", "__w.click('.rule-bar button', 'New rule'); setTimeout(() => { document.querySelector('.rule-edit c-field').value = 'Main stays'; const add = [...document.querySelectorAll('.rule-edit c-select')].find((c) => c.textContent.includes('Add a rule')); add.value = 'nonFastForward'; add.dispatchEvent(new Event('change', { bubbles: true })); __w.click('.rule-edit button[type=submit]'); }, 300)", "=(window.__note = document.querySelector('.rule-edit .said')?.textContent || null, true) && document.querySelector('.rule-page .setting h3')?.textContent === 'Main stays' && document.querySelector('.rule-page .setting c-badge')?.textContent === 'Enforced'"),
        s("GitRuleKept", "__w.click('.rule-page .setting button', 'Edit')", "=document.querySelector('.rule-edit c-field')?.value === 'Main stays' && document.querySelector('.rule-list')?.textContent.includes('Refuse force pushes')"),
        s("GitMadePublic", "__w.click('.settings-side a', 'Access'); setTimeout(() => { __w.click('.settings-page button', 'Make public'); setTimeout(() => __w.click('.c-popup button', 'Make public'), 300); }, 300)", "=document.querySelector('c-repohead c-badge')?.textContent === 'Public' && [...document.querySelectorAll('.settings-page button')].some((b) => b.textContent === 'Make private')"),
        s("GitSearch", "__w.type('c-header .search input', 'plant'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=[...document.querySelectorAll('.git-search .repo-row .rname')].map((r) => r.textContent).join() === 'david/garden,ann/garden-planner'"),
        s("GitSearchCode", "__w.click('.git-search .kind', 'Code')", "=[...document.querySelectorAll('.hit-lines mark')].some((m) => m.textContent.toLowerCase() === 'plant') && [...document.querySelectorAll('.hit-head .path')].some((p) => p.textContent === 'src/main.rs')"),
        s("GitMemberRepo", "__w.click('.git-search .kind', 'Repositories'); setTimeout(() => __w.click('.repo-row .rname', 'ann/garden-planner'), 600)", "=document.querySelector('.readme .md h1')?.textContent === 'garden-planner' && ![...document.querySelectorAll('c-repohead .tabs a')].some((t) => t.textContent === 'Settings')"),
        s("GitMemberClone", "__w.click('.tools .gbtn.primary', 'Clone')", "=!document.querySelector('.clone-pop').hidden && document.querySelector('.clone-pop').textContent.includes('https://git.commonty.org/ann/garden-planner.git') && !document.querySelector('.clone-pop').textContent.includes('commonty://')"),
        s("GitMemberFork", "__w.click('.tools .gbtn', 'Fork')", "=!document.querySelector('.fork-pop').hidden && document.querySelector('.fork-pop .fork-name').value === 'garden-planner' && document.querySelector('.clone-pop').hidden"),
        // a file of someone's release: asked where, and said that it is there
        s("GitMemberFile", "__w.click('c-repohead .tabs a', 'Releases'); setTimeout(() => { __w.kept('recipes.pdf'); __w.click('.rel .asset .linkish', 'recipes.pdf'); }, 600)", "=window.__kept?.text === '%PDF- soups' && !document.querySelector('.rel .asset a') && document.querySelector('.rel .asset .linkish').disabled === false"),
        s("GitProfile", "__w.click('c-repohead .owner')", "=document.querySelector('.git-profile .who h1')?.textContent === 'ann' && document.querySelectorAll('.git-profile .repo-row').length === 2"),
        s("GitYours", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].map((r) => r.textContent).join() === 'garden'"),
        // Git's home after a restart (nothing kept in the page) with no
        // network, then a slow one: the list draws within 300 ms from the
        // device's own copy, the members' column and the fresh look after
        s("GitHomeNoNetwork", "__w.world({ offline: true, gitSlow: 5000 }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); })", ".home-page .apps"),
        s("GitHomeColdOffline", GIT_HOME_TIMED, "=window.__homeMs >= 0 && window.__homeMs < 300 && document.querySelector('.git-home .main-col .repo-row .rname')?.textContent === 'garden'"),
        s("GitHomeSlowNetwork", "__w.world({ offline: false, gitSlow: 800 }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); })", ".home-page .apps"),
        s("GitHomeColdSlow", GIT_HOME_TIMED, "=window.__homeMs >= 0 && window.__homeMs < 300 && document.querySelector('.git-home .main-col .repo-row .rname')?.textContent === 'garden'"),
        s("GitHomeMembersLate", "", "=document.querySelectorAll('.git-home .member-row').length > 0"),
        still("GitHomeFast", "__w.world({ gitSlow: 0 })", ".git-home .repo-row", "only the walk's network changes: the page stays as it is"),
        s("GitNotifications", "__w.click('.git-row .place.bell')", "=document.querySelector('.notif-page h1')?.textContent === 'Notifications' && document.querySelector('.nrows .empty')?.textContent === 'Nothing yet'"),
        s("GitAccountKeys", "__w.click('.git-row .place', 'Settings')", "=document.querySelector('.settings-side a[aria-current=page]')?.textContent === 'Keys' && document.querySelector('.settings-page.keys .key-form') !== null"),
        s("GitAccountKeyMade", "(() => { const f = document.querySelector('.key-form'); f.querySelector('c-field').value = 'Laptop editor'; [...f.querySelectorAll('.key-switch')].find((l) => l.textContent.startsWith('garden')).querySelector('c-toggle input, c-toggle button, c-toggle [role=switch]').click(); f.querySelector('button[type=submit]').click(); })()", "=document.querySelector('.made h2')?.textContent === 'Your new key' && document.querySelector('.made').textContent.includes('made-up-secret') && [...document.querySelectorAll('.keys-body c-row')].some((r) => r.textContent.includes('Laptop editor') && r.textContent.includes('garden'))"),
        s("GitAccountHeard", "__w.click('.settings-side a', 'Notifications')", "=[...document.querySelectorAll('.settings-page .setting')].some((r) => r.textContent.startsWith('garden') && r.querySelector('select:enabled')?.value === 'all')"),
        s("GitBackHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", ".git-home .repo-row"),
        s("GitOpenAgain", "__w.click('.repo-row .rname', 'garden')", "=document.querySelector('c-repohead .repo')?.textContent === 'garden'"),
        s("GitSettingsAgain", "__w.click('c-repohead .tabs a', 'Settings'); setTimeout(() => __w.click('.settings-side a', 'Danger zone'), 300)", ".danger-zone"),
        s("GitDelete", "__w.click('.danger-zone button', 'Delete'); __w.type('.confirm input', 'david/gardenx')", "=!document.querySelector('.confirm').hidden && [...document.querySelectorAll('.confirm button')].find((b) => b.textContent === 'Delete forever').disabled"),
        s("GitDeleted", "__w.type('.confirm input', 'david/garden'); __w.click('.confirm button', 'Delete forever')", "=document.querySelector('.git-home .main-col .empty')?.textContent === 'No repositories yet'"),
        // A repository opened cold, as after a restart (nothing of Git's kept
        // in the page or in memory) while Git's home takes its fresh look:
        // its real files within 100 ms, one opened before and ones never
        // opened (the fresh look of the list fetched them), on a fast
        // network and on one where every request to a box takes 800 ms
        s("GitColdRepos", "__w.world({ gitPush: 'orchard' }).then(() => __w.world({ gitPush: 'meadow' })).then(() => __w.world({ gitPush: 'hedge' })).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].map((r) => r.textContent).sort().join() === 'hedge,meadow,orchard'"),
        s("GitColdOpenedOnce", "__w.click('.repo-row .rname', 'orchard')", "=[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md'"),
        s("GitColdRestart", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdOpen", "__w.openRepo('orchard')", "=(window.__note = `opened before: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        s("GitColdRestartNew", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdNew", "__w.openRepo('meadow')", "=(window.__note = `never opened: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        s("GitColdRestartSlow", "__w.world({ gitSlow: 800, gitBoxSlow: 800 }).then(() => { window.__repo = -1; })", "=window.__repo === -1"),
        s("GitColdSlowHome", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdSlow", "__w.openRepo('hedge')", "=(window.__note = `never opened, 800 ms network: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        still("GitColdFast", "__w.world({ gitSlow: 0, gitBoxSlow: 0 })", "=document.querySelector('.readme .md h1')?.textContent === 'Garden planner'", "only the walk's network changes: the page stays as it is"),
        // a file drawn as what it is (docs/design/previews.md), its text, and
        // a change of it drawn before and after and as one
        s("GitPart", "__w.world({ gitPart: 'hedge' }).then(() => __w.click('c-repohead .tabs a', 'Code'))", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'part.stl')"),
        s("GitPartDrawn", "__w.click('.frow .fname', 'part.stl')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state} in ${Math.round(document.querySelector('c-preview')?.took)} ms: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 18 mm'"),
        s("GitPartText", "__w.click('c-preview [role=tab]', 'Text')", "=document.querySelector('c-preview c-code .lines')?.textContent.includes('solid post')"),
        // a PDF in the same viewer, let go of when its page is left; Save is there for every file
        s("GitPdf", "__w.click('c-repohead .tabs a', 'Code'); setTimeout(() => __w.click('.frow .fname', 'plans.pdf'), 500)", "=document.querySelector('.git .opened .pdfv-tile')?.naturalWidth > 0 && document.querySelector('.opened .fv-bar .name').textContent === 'plans.pdf' && document.querySelector('.opened .fv-bar [aria-label=Save]').offsetWidth > 0 && document.querySelector('.opened').offsetHeight >= 420 && document.querySelector('.last-bar').parentElement.offsetHeight >= 48"),
        s("GitPdfLeft", "window.__pdf = Number(new URL(document.querySelector('.pdfv-tile').src).pathname.split('/')[1]); __w.click('c-repohead .tabs a', 'Code'); setTimeout(() => window.__TAURI__.core.invoke('pdf', { action: { do: 'info', session: window.__pdf } }).then(() => { window.__let = 'still open'; }, () => { window.__let = 'closed'; }), 600); window.__let = ''", "=window.__pdf > 0 && window.__let === 'closed' && !document.querySelector('.pdfv')"),
        // drawn, and not only said to be: its picture holds this colour
        s("GitBoard", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'board.kicad_pcb')"),
        s("GitBoardDrawn", "__w.click('.frow .fname', 'board.kicad_pcb')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state} in ${Math.round(document.querySelector('c-preview')?.took)} ms: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '40 × 30 mm' && ((c) => { const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] > 150 && d[i + 1] < 90 && d[i + 2] < 90) n++; return n > 500; })(document.querySelector('c-preview canvas'))"),
        s("GitDrawing", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'mark.svg')"),
        s("GitDrawingDrawn", "__w.click('.frow .fname', 'mark.svg')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state}: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '120 × 80'"),
        // a ForgeCAD document, built from itself and the file it names; where
        // the app has no program for that, one line says so over the code
        s("GitForge", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'stand.fg')"),
        s("GitForgeDrawn", "__w.click('.frow .fname', 'stand.fg')", "=((p) => (window.__note = `${p?.dataset.state} in ${Math.round(p?.took)} ms: ${p?.querySelector('.size, .pv-said')?.textContent}`) && (p.dataset.state === 'done' ? p.querySelector('.size').textContent === '60 × 40 × 24 mm' && p.textContent.includes('lid') : p.dataset.state === 'plain' && p.querySelector('.pv-said').textContent === 'This kind of file can\\'t be drawn on this computer yet.' && p.textContent.includes('assembly')))(document.querySelector('c-preview'))"),
        // one that can't be drawn, here or anywhere: why, and its text
        s("GitDamaged", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'damaged.step')"),
        s("GitDamagedText", "__w.click('.frow .fname', 'damaged.step')", "=document.querySelector('c-preview')?.dataset.state === 'plain' && (window.__note = document.querySelector('c-preview .pv-said')?.textContent) && document.querySelector('c-preview').textContent.includes('ISO-10303-21')"),
        s("GitPartCommits", "__w.click('c-repohead .tabs a', 'Commits')", "=[...document.querySelectorAll('.crow .cmsg')].filter((m) => m.textContent === 'part.stl').length === 2"),
        s("GitPartChanged", "__w.click('.crow .cmsg', 'part.stl')", "=document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 6 mm → 60 × 40 × 18 mm' && [...document.querySelectorAll('c-preview .pv-names span')].map((n) => n.textContent).join() === 'Before,After'"),
        // its header pressed: all of it is seen
        s("GitPartWhole", "document.querySelector('c-preview .pv-path').click()", "=((r) => (window.__note = `${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect())"),
        s("GitPartOverlay", "__w.click('c-preview [role=tab]', 'Overlay')", "=!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved'"),
        // the same in a pull request's files: a part of a STEP file and a
        // board, before and after and as one
        s("GitPartPulls", "__w.world({ gitTaller: 'hedge' }).then(() => __w.click('c-repohead .tabs a', 'Pull requests'))", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests'"),
        s("GitPartNewPull", "__w.click('.tools a.gbtn', 'New pull request')", "=document.querySelector('#pull-head')?.value === 'taller' && document.querySelector('#pull-base')?.value === 'main'"),
        s("GitPartPullOpened", "__w.type('#pull-title', 'A taller bracket'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead h1, .thead')?.textContent.includes('A taller bracket') && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge'"),
        s("GitPartPullFiles", "__w.click('.thread-main c-tabs a', 'Files')", "=[...document.querySelectorAll('.pull-file-row .name')].map((n) => n.textContent).join() === 'All 2 files,board.kicad_pcb,bracket.step'"),
        s("GitPartPullBoard", "__w.click('.pull-file-row .name', 'board.kicad_pcb')", "=document.querySelectorAll('.pull-file').length === 1 && ((p) => (window.__note = `${p?.dataset.state}: ${p?.querySelector('.size, .pv-said')?.textContent}`) && p.dataset.state === 'done' && [...p.querySelectorAll('.pv-names span')].map((n) => n.textContent).join() === 'Before,After')(document.querySelector('.pull-file c-preview')) && ((r) => (window.__note += ` ${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect())"),
        s("GitPartPullBoardOverlay", "__w.click('c-preview [role=tab]', 'Overlay')", "=!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved'"),
        s("GitPartPullStep", "__w.click('.pull-file-row .name', 'bracket.step')", "=document.querySelectorAll('.pull-file').length === 1 && ((p) => (window.__note = `${p?.dataset.state}: ${p?.querySelector('.size, .pv-said')?.textContent}`) && (p.dataset.state === 'done' ? p.querySelector('.size').textContent === '60 × 40 × 6 mm → 60 × 40 × 18 mm' && [...p.querySelectorAll('.pv-names span')].map((n) => n.textContent).join() === 'Before,After' : p.dataset.state === 'plain' && p.querySelector('.pv-said').textContent.includes('can\\'t be drawn on this computer yet.')))(document.querySelector('.pull-file c-preview')) && (document.querySelector('c-preview').dataset.state === 'plain' || ((r) => (window.__note += ` ${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect()))"),
        still("GitPartPullStepOverlay", "(() => { if (document.querySelector('c-preview').dataset.state === 'done') __w.click('c-preview [role=tab]', 'Overlay'); })()", "=document.querySelector('c-preview').dataset.state === 'plain' || (!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved')", "where this computer can't draw a STEP file, its words stay as they are"),
        // a large repository, never opened here, over 50 Mbit/s and 40 ms away:
        // its files, newest commit and README before its copy is whole
        s("GitLargePushed", "window.__large = null; window.__began = performance.now(); __w.world({ gitLarge: 'workshop' }).then(() => __w.world({ gitBoxRate: 6250000, gitBoxSlow: 40, gitHold: true })).then(() => { window.__large = {}; })", "=window.__large || performance.now() - window.__began > 25000"),
        s("GitLarge", "(function go() { if (!window.__large) return setTimeout(go, 100); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })()", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].some((r) => r.textContent === 'workshop')"),
        s("GitLargeOpened", "__w.openLarge('workshop')", "=(window.__note = `never opened, large: ${JSON.stringify(window.__large)} ms`) && window.__large?.whole === false && Math.max(window.__large.files, window.__large.commit, window.__large.readme) < 5000"),
        // each tab beside Code, the large part still held back
        s("GitLargeTabs", "__w.largeTabs('workshop')", "=(window.__note = `tabs meanwhile: ${JSON.stringify(window.__tabs)}`) && window.__tabs?.whole === false && Object.values(window.__tabs).every((ms) => ms === false || ms >= 0)"),
        // any file is found, and a folder behind the large ones opens
        s("GitLargeFind", "(() => { const i = document.querySelector('.files-pop').parentElement.querySelector('input'); i.value = 'kernel/src/part299'; i.dispatchEvent(new Event('input', { bubbles: true })); __w.world({ gitWhole: 'workshop' }).then((w) => { window.__whole = w.whole; }); })()", "=window.__whole === false && [...document.querySelectorAll('.files-pop a.item')].map((a) => a.textContent).join() === 'crates/kernel/src/part299.rs'"),
        s("GitLargeFolder", "window.__whole = null; __w.click('.tree-card .frow .fname', 'tests'); __w.world({ gitWhole: 'workshop' }).then((w) => { window.__whole = w.whole; })", "=window.__whole === false && [...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === '..,shapes' && document.querySelector('.tree-card .last-bar .cmsg')?.textContent === 'Build 0'"),
        s("GitLargeCode", "__w.click('c-repohead .tabs a', 'Code')", "=document.querySelectorAll('.tree-card .frow .fname').length === 9"),
        s("GitLargeModels", "__w.world({ gitBoxRate: 0, gitBoxSlow: 0, gitHold: false }).then(() => __w.click('.tree-card .frow .fname', 'models'))", "=[...document.querySelectorAll('.tree-card .frow .fname')].filter((f) => f.textContent.startsWith('post-')).length === 131"),
        s("GitLargeModel", "__w.click('.tree-card .frow .fname', 'post-130.stl')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state}: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 140 mm'"),
        // the account's year again, over all its repositories
        s("GitAccountAll", "__w.click('c-repohead .owner')", "=(window.__note = document.querySelector('.git-profile .year-card')?.textContent.slice(-160)) && (() => { const n = (t) => Number(/^[0-9,]+/.exec(t)?.[0].replaceAll(',', '')), l = [...document.querySelectorAll('.git-profile .year-card .about-line .note')].map((r) => n(r.textContent)); return l.length === 4 && l.reduce((a, b) => a + b, 0) === n(document.querySelector('.git-profile .year-top b').textContent) && !document.querySelector('.git-profile .year-card p.note'); })()"),
        s("StateClockWrong", "__w.world({ offline: false, clockWrong: true }).then(async () => (await import('./app.js')).refresh())", "=document.querySelector('#offline:not([hidden])')?.textContent.includes('clock is wrong')"),
        s("StateClockRight", "__w.world({ clockWrong: false }).then(async () => (await import('./app.js')).refresh())", "=document.querySelector('#offline').hidden"),
        s("StateOffline", "__w.world({ offline: true })", "#offline:not([hidden]) c-button"),
        s("OfflineTryNow", "__w.click('#offline c-button button', 'Try now')", "#offline[hidden]"),
        // before an ask can be taken nothing of Friends shows
        // from another page, whichever section was walked before
        s("FriendsAway", "__w.menu('Settings')", "=document.querySelector('.settings c-sidenav') && !document.querySelector('.home-page')"),
        s("FriendsHomeTile", "__w.click('c-header .home')", "=document.querySelector('.home-page .app[data-key=friends] .count')?.textContent === '1'"),
        s("FriendsNotLive", "__w.world({ friendsLive: false }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=!document.querySelector('c-header .me .dot') && !document.querySelector('.home-page [data-key=friends]') && ![...document.querySelectorAll('c-header [role=menuitem]')].some((b) => b.textContent.startsWith('Friends'))"),
        s("FriendsNotLiveSearch", "__w.type('.big-search input', 'lindq'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=document.querySelector('.results .sect') && ![...document.querySelectorAll('.results h2')].some((h) => h.textContent === 'People') && !document.querySelector('.results').textContent.includes('Lindqvist')"),
        s("FriendsNotLiveGames", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Games'), 300)", "=document.querySelector('.games-page .mine:not(.friends-servers) .server') && [...document.querySelectorAll('.friends-servers')].every((n) => n.hidden) && !document.querySelector('.games-page').innerText.includes('Friend')"),
        s("FriendsNotLiveServer", "__w.click('.games-page .server', 'midgard')", "=document.querySelector('.server-page .addmember') && document.querySelector('.show-friends').hidden && !document.querySelector('.server-page').innerText.includes('riend')"),
        s("FriendsNotLiveDocs", "__w.menu('Docs'); (() => { const go = () => (document.querySelector('.doc-page h1') ? __w.type('.doc-side input', 'add friends') : setTimeout(go, 50)); go(); })()", "=document.querySelector('.doc-results, .doc-list .empty') && !document.querySelector('.doc-found[data-page$=\"/friends\"]')"),
        s("FriendsNotLiveHome", "__w.click('.doc-side c-button button'); setTimeout(() => __w.click('c-header .home'), 300)", "=!document.querySelector('.docs-page') && document.querySelector('.home-page .apps')"),
        s("FriendsLive", "__w.world({ friendsLive: true }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "c-header .me .dot"),
        s("FriendsLiveDocs", "__w.menu('Docs'); (() => { const go = () => (document.querySelector('.doc-page h1') ? __w.type('.doc-side input', 'add friends') : setTimeout(go, 50)); go(); })()", ".doc-found[data-page=\"sharing/friends\"]"),
        s("FriendsLiveHome", "__w.click('.doc-side c-button button'); setTimeout(() => __w.click('c-header .home'), 300)", "=!document.querySelector('.docs-page') && document.querySelector('.home-page .apps')"),
        // from Home's tile, back where it was, and from Home's search: a friend by the name they
        // set, anybody else by their whole username and no part of it
        s("FriendsFromHome", "window.__tiles = [...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join(); __w.click('.home-page .app', 'Friends')", "=window.__tiles === __w.homeWithout() && document.querySelector('.friends #friend-name') && document.querySelector('.friends .hint').textContent.startsWith('Your own username is ')"),
        s("FriendsSearchPart", "__w.click('c-header .home'); setTimeout(() => { __w.type('.big-search input', 'be'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 300)", "=(() => { const c = [...document.querySelectorAll('.results .sect')].find((x) => x.querySelector('h2').textContent === 'People'); const h = [...(c?.querySelectorAll('.hit') ?? [])]; return h.length === 1 && h[0].textContent.startsWith('Add a friend') && !c.querySelector('.empty'); })()"),
        s("FriendsSearchAdd", "__w.click('.results .hit', 'Add a friend')", ".friends #friend-name"),
        s("FriendsSearchName", "__w.click('c-header .home'); setTimeout(() => { __w.type('.big-search input', 'lindq'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 300)", "=[...document.querySelectorAll('.results .hit')].some((h) => h.textContent.includes('Ann Lindqvist') && h.textContent.includes('ann') && h.textContent.includes('Your friend'))"),
        s("FriendsSearch", "__w.click('c-header .home'); setTimeout(() => { __w.type('.big-search input', 'ben'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 300)", "=[...document.querySelectorAll('.results .hit')].some((h) => h.textContent.includes('Add as a friend'))"),
        s("FriendsSearchGo", "[...document.querySelectorAll('.results .hit')].find((h) => h.textContent.includes('Add as a friend')).click()", "=document.querySelector('.friends .looked-up .name')?.textContent === 'ben' && document.querySelector('#friend-name input').value === 'ben'"),
        // Friends, from the account menu: an ask waits there, counted
        s("FriendsMenu", "__w.click('c-header .me')", "=!document.querySelector('c-header [role=menu]').hidden && document.querySelector('c-header .me .dot') && [...document.querySelectorAll('c-header [role=menuitem]')].filter((b) => !b.hidden).slice(0, 3).map((b) => b.textContent).join() === 'Friends1,Settings,Docs'"),
        s("Friends", "__w.click('c-header [role=menuitem]', 'Friends')", "=document.querySelector('.friends [data-part=asks] .name')?.textContent === 'sam' && document.querySelectorAll('.friends [data-part=friends] .who-row').length === 2"),
        s("FriendsAccept", "__w.click('.friends [data-part=asks] c-button button', 'Accept')", "=document.querySelectorAll('.friends [data-part=friends] .who-row').length === 3 && !document.querySelector('.friends [data-part=asks]') && !document.querySelector('c-header .me .dot')"),
        // only a whole username finds somebody
        s("FriendsNoList", "__w.type('#friend-name input', 'be'); __w.click('.friends .add c-button button', 'Find')", "=document.querySelector('#friend-name .wrong [role=alert]')?.textContent.startsWith('Nobody has that username.') && document.querySelector('.friends .looked-up').hidden"),
        s("FriendsFind", "__w.type('#friend-name input', 'ben'); __w.click('.friends .add c-button button', 'Find')", "=document.querySelector('.friends .looked-up .name')?.textContent === 'ben'"),
        s("FriendsAsk", "__w.click('.friends .looked-up c-button button', 'Ask to be friends')", "=document.querySelector('.friends [data-part=asked] .name')?.textContent === 'ben' && document.querySelector('.friends .looked-up').hidden"),
        s("FriendsLink", "__w.click('.friends .more c-button button', 'Send a link instead')", "=document.querySelector('.friend-link code')?.textContent.startsWith('https://commonty.org/friend#') && document.querySelector('.friend-link canvas').width > 0"),
        s("FriendsUnlink", "__w.click('.c-popup-x'); __w.click('.friends [data-part=links] .act', 'Take back')", "=!document.querySelector('.c-popup') && !document.querySelector('.friends [data-part=links]')"),
        s("FriendsWho", "document.querySelector('.friends c-choice input[value=link]').click()", "=document.querySelector('.friends c-choice input[value=link]').checked && document.querySelector('.c-toast:last-child')?.textContent === 'Saved'"),
        // a name and a picture of one's own: nothing until set, a large photo made small, and taken away again
        still("FriendsFaces", "document.querySelector('.friends [data-part=me]').scrollIntoView({ block: 'center' })", "=document.querySelector('.friends [data-person^=aa] .name').textContent === 'Ann Lindqvist' && document.querySelector('.friends [data-person^=aa] .meta').textContent === 'ann' && document.querySelector('.friends .me .avatar').textContent === 'D' && !document.querySelector('.friends .me img') && document.querySelector('#friend-my-name input').value === ''", "nothing of one's own is shown until it is set"),
        s("FriendsMyName", "__w.type('#friend-my-name input', ' David  B '); __w.click('.friends .me c-button button', 'Save')", "=document.querySelector('#friend-my-name input').value === 'David B' && document.querySelector('.c-toast:last-child')?.textContent === 'Saved'"),
        s("FriendsMyPicture", "(() => { const c = document.createElement('canvas'); c.width = 3000; c.height = 2000; const g = c.getContext('2d'); for (let i = 0; i < 400; i++) { g.fillStyle = `hsl(${i * 47} 80% ${30 + i % 40}%)`; g.fillRect((i * 733) % 3000, (i * 397) % 2000, 420, 300); } c.toBlob((b) => { const t = new DataTransfer(); t.items.add(new File([b], 'me.png', { type: 'image/png' })); const f = document.querySelector('.friends .me input[type=file]'); f.files = t.files; f.dispatchEvent(new Event('change')); }, 'image/png'); })()", "=document.querySelector('.friends .me .avatar img')?.naturalWidth === 96 && document.querySelector('.friends .me .avatar img').src.length < 3700"),
        s("FriendsNoPicture", "__w.click('.friends .me c-button button', 'Remove picture')", "=!document.querySelector('.friends .me .avatar img') && document.querySelector('.friends .me .avatar').textContent === 'D'"),
        s("FriendsBlock", "__w.click('.friends [data-person^=aa] c-button button', 'Block'); setTimeout(() => __w.click('.c-popup .c-btn.danger', 'Block'), 200)", "=document.querySelector('.friends [data-part=blocked] .blocked-more')?.textContent === 'Blocked (1)' && document.querySelectorAll('.friends [data-part=friends] .who-row').length === 2"),
        // someone looked up stands there as the list says, also once that changes
        s("FriendsFoundBlocked", "__w.type('#friend-name input', 'ann'); __w.click('.friends .add c-button button', 'Find')", "=document.querySelector('.friends .looked-up')?.textContent.includes('You blocked this person')"),
        s("FriendsUnblock", "document.querySelector('.friends .blocked-more').click(); setTimeout(() => __w.click('.friends [data-part=blocked] c-button button', 'Unblock'), 300)", "=!document.querySelector('.friends [data-part=blocked]') && document.querySelector('.friends .looked-up').textContent.includes('Ask to be friends') && document.querySelector('.c-toast:last-child .words')?.textContent.includes('unblocked. To be friends, one of you asks again.')"),
        // an ask that comes while the list is open is drawn, and what is being typed stays
        s("FriendsComes", "__w.type('#friend-name input', 'half a na'); __w.world({ friendAsks: true }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=document.querySelector('.friends [data-part=asks] .name')?.textContent === 'lee' && document.querySelector('#friend-name input').value === 'half a na' && document.querySelector('c-header .me .dot')"),
        // what waits for a box is said while there is none, and no longer
        s("FriendsWaits", "__w.type('#friend-name input', ''); __w.world({ friendsAway: true }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=document.querySelector('.friends c-notice')?.textContent.includes('It goes when your boxes can be reached.')"),
        s("FriendsWaitsNot", "__w.world({ friendsAway: false }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=document.querySelector('.friends [data-part=friends]') && !document.querySelector('.friends c-notice')"),
        // and so is what waits for a friend's newest key
        s("FriendsKeyWaits", "__w.world({ friendsNoKey: true }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=document.querySelector('.friends c-notice')?.textContent.includes('Something waits to be sent. It goes by itself.')"),
        s("FriendsKeyThere", "__w.world({ friendsNoKey: false }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } })))", "=document.querySelector('.friends [data-part=friends]') && !document.querySelector('.friends c-notice')"),
        s("SettingsAccount", "__w.menu('Settings')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Account' && getComputedStyle(document.querySelector('.settings > .side')).display !== 'none' && getComputedStyle(document.querySelector('.settings > .page')).display !== 'none'"),
        s("SettingsKeys", "document.querySelector('c-sidenav [aria-selected=true]').focus(); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))", "=document.activeElement?.textContent === 'Apps' && document.activeElement.tabIndex === 0 && document.querySelector('c-sidenav [aria-selected=true]').tabIndex === -1"),
        s("SettingsRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsAdmin", "__w.click('c-row .act', 'Keep'); __w.click('c-sidenav button', 'Admin')", "=document.querySelector('.invite-form') && document.activeElement === document.querySelector('c-sidenav [aria-selected=true]') && document.activeElement.textContent === 'Admin'"),
        // its own message: one of the screen before may still stand
        s("StateToast", "__w.click('c-row .act', 'Make admin')", "=[...document.querySelectorAll('.c-toast .words')].some((w) => / is an admin$| proposed; the owner approves$/.test(w.textContent))"),
        s("AdminInvites", "", "=[...document.querySelectorAll('.open-invites c-row')].some((r) => r.textContent.includes('sam@example.com') && r.querySelector('.meta')?.textContent.startsWith('Sent '))"),
        s("CancelInvite", "__w.click('.open-invites c-row .act', 'Cancel invite')", ".open-invites c-row .ask"),
        s("InviteCancelled", "__w.click('.open-invites c-row .act.danger')", "=!document.querySelector('.open-invites c-row')"),
        s("MakeMember", "__w.click('c-row .act', 'Make member')", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('lingyun') && !r.querySelector('c-badge') && r.textContent.includes('Make admin'))"),
        s("RemoveMember", "__w.click('c-row .act', 'Ban uploads')", "c-row .ask"),
        s("MemberRemoved", "[...document.querySelectorAll('c-row')].find((r) => r.querySelector('.ask')).querySelector('.act.danger').click()", "=[...document.querySelectorAll('c-row')].some((r) => r.querySelector('.title .text')?.textContent === 'lingyun' && [...r.querySelectorAll('.act')].some((b) => b.textContent === 'Extend 30 days'))"),
        s("AdminBoxRecords", "", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && [...r.querySelectorAll('.act')].some((b) => b.textContent === 'Publish')) && document.querySelectorAll('.fleet-boxes c-row').length === 2 && [...document.querySelectorAll('.fleet-boxes c-row .meta')].some((m) => m.textContent === 'Added by ann')"),
        s("AdminKeyPublished", "__w.click('c-row .act', 'Publish')", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && r.querySelector('c-badge')?.textContent === 'Published')"),
        s("AdminRemoveBox", "[...document.querySelectorAll('.fleet-boxes c-row')].find((r) => r.textContent.includes('Added by ann')).querySelector('.act').click()", ".fleet-boxes c-row .ask"),
        s("AdminBoxRemoved", "document.querySelector('.fleet-boxes c-row .act.danger').click()", "=[...document.querySelectorAll('.fleet-boxes c-row')].some((r) => r.textContent.includes('Added by ann') && r.querySelector('c-badge')?.textContent === 'Removed')"),
        // the Admin tab opened again on a slow network: its box records and
        // the fleet's boxes drawn within 300 ms from what the device read
        // last, read again behind
        s("AdminBoxesSlow", "__w.world({ netSlow: 800 }).then(() => __w.click('c-sidenav button', 'Account'))", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Account'"),
        s("AdminBoxesCold", "(() => { window.__boxes = -1; const t = performance.now(); __w.click('c-sidenav button', 'Admin'); const tick = () => { if ([...document.querySelectorAll('.fleet-boxes c-row')].some((r) => r.textContent.includes('Added by ann') && r.querySelector('c-badge')?.textContent === 'Removed') && [...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('Your key for box records') && r.querySelector('c-badge')?.textContent === 'Published')) window.__boxes = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()", "=window.__boxes >= 0 && window.__boxes < 300"),
        still("AdminBoxesFast", "__w.world({ netSlow: 0 })", ".fleet-boxes c-row", "only the walk's network changes: the page stays as it is"),
        // Settings, Storage (David 2026-12-14: missing in 0.13): what the
        // account stores, what this device keeps, and its uploads as they go
        s("SettingsStorage", "__w.click('c-sidenav button', 'Storage')", "=document.querySelector('.storage-tab .storage:not([hidden]) .meter') && document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === 'Up to date' && [...document.querySelectorAll('.storage-tab select')].some((x) => x.ariaLabel === 'Keep recently viewed')"),
        s("SettingsKeptHere", "window.__TAURI__.core.invoke('here', { action: { do: 'keep', things: [{ app: 'files', id: 'Taxes 2026/', title: 'Taxes 2026' }] } }).then(() => { __w.click('c-sidenav button', 'Account'); setTimeout(() => __w.click('c-sidenav button', 'Storage'), 200); })", "=[...document.querySelectorAll('.kept-here c-row')].some((r) => r.textContent.includes('Taxes 2026') && !r.querySelector('c-badge'))"),
        s("SettingsStopKeeping", "[...document.querySelectorAll('.kept-here c-row')].filter((r) => r.textContent.includes('Taxes 2026')).forEach((r) => r.querySelector('.act').click())", "=![...document.querySelectorAll('.kept-here c-row')].some((r) => r.textContent.includes('Taxes 2026'))"),
        s("SettingsUploadsWaiting", "__w.world({ uploadsWaiting: 3, uploadsError: 'box-9b1c did not answer' })", "=document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === '3 waiting' && document.querySelector('.storage-tab c-row.uploads .meta')?.textContent === 'box-9b1c did not answer'"),
        s("SettingsUploadsDone", "__w.world({ uploadsWaiting: 0 })", "=document.querySelector('.storage-tab c-row.uploads c-badge')?.textContent === 'Up to date' && !document.querySelector('.storage-tab c-row.uploads .meta')"),
        s("SettingsHardware", "__w.click('c-sidenav button', 'Hardware')", "=document.querySelector('.joined-boxes') && !document.querySelector('.storage .meter') && [...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('attic') && r.textContent.includes('Keep it on') && !r.querySelector('.act'))"),
        s("FleetBoxes", "", "=document.querySelectorAll('.joined-boxes c-row').length === 1 && document.querySelector('.joined-boxes c-badge')?.textContent === 'Active' && document.querySelector('.joined-boxes .meta')?.textContent.startsWith('Last heard')"),
        s("FleetBoxPaused", "__w.click('.joined-boxes c-row .act', 'Pause')", "=document.querySelector('.joined-boxes c-badge')?.textContent === 'Paused' && [...document.querySelectorAll('.joined-boxes .act')].some((b) => b.textContent === 'Resume')"),
        s("FleetBoxResumed", "__w.click('.joined-boxes c-row .act', 'Resume')", "=document.querySelector('.joined-boxes c-badge')?.textContent === 'Active'"),
        s("HardwareRename", "__w.click('c-row .act', 'Rename')", "c-row input.rename"),
        s("HardwareRenamed", "__w.type('c-row input.rename', 'garage'); __w.click('c-row .act.save')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'garage')"),
        s("AddBox", "__w.click('c-button button', 'Add a box')", "c-field#box-code"),
        s("BoxCodeWrong", "__w.type('#box-code input', 'ABC'); __w.click('.flow c-button button', 'Add to the fleet')", "=[...document.querySelectorAll('.flow c-notice')].some((n) => !n.hidden && n.textContent.includes('no box is showing that code'))"),
        s("BoxClaimed", "__w.type('#box-code input', 'K7D2 P4X9'); __w.click('.flow c-button button', 'Add to the fleet')", "c-field#box-name"),
        s("BoxAdded", "__w.type('#box-name input', 'box-9b1c'); __w.click('.flow c-button button', 'Add box')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'box-9b1c') && document.querySelectorAll('.joined-boxes c-row').length === 2"),
        s("HardwareRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsDeveloper", "__w.click('c-row .act', 'Keep'); __w.click('c-sidenav button', 'Developer settings')", "=document.querySelectorAll('.tab.developer c-row.program').length === 2 && [...document.querySelectorAll('.tab.developer c-row.program .act')].map((b) => b.textContent).join() === 'Stop'"),
        // no heading over nothing: on every page of Settings, each shown section has something under its heading
        s("SettingsNoEmptyHeading", "import('./app.js').then(async (a) => { window.__empty = null; const found = []; const none = (s) => ![...s.children].some((c) => !c.matches('h2, .sect-head') && !c.hidden && (c.children.length || c.textContent.trim())); for (const tab of ['account', 'apps', 'storage', 'hardware', 'monty', 'device', 'network', 'programs', 'developer']) { a.go('settings', { tab }); await new Promise((r) => setTimeout(r, 900)); for (const s of document.querySelectorAll('.sect')) if (!s.hidden && s.getClientRects().length && none(s)) found.push(`${tab}: ${s.querySelector('h2')?.textContent}`); } window.__empty = found; })", "=!!window.__empty && (window.__note = JSON.stringify(window.__empty)) && window.__empty.length === 0"),
        // drawn again from what was read, at once, while the app is slow
        // to answer (its client out on a long sync): never Loading
        s("DeveloperFromKept", "__w.world({ agentHang: true }).then(() => { __w.click('c-sidenav button', 'Account'); setTimeout(() => { window.__dev = -1; const t = performance.now(); __w.click('c-sidenav button', 'Developer settings'); if (document.querySelectorAll('.tab.developer c-row.program').length === 2) window.__dev = performance.now() - t; }, 300); })", "=window.__dev >= 0 && window.__dev < 100 && !document.querySelector('.tab.developer')?.textContent.includes('Loading')"),
        still("DeveloperAnswersAgain", "__w.world({ agentHang: false })", "=document.querySelectorAll('.tab.developer c-row.program').length === 2", "only the walk's agent answers again: the page stays as it is"),
        s("DeveloperAsk", "__w.world({ agentAsk: true })", "=document.querySelector('#agent-ask .words')?.textContent === 'kitty wants to use Git' && document.querySelector('#agent-ask .path')?.textContent === '/usr/bin/kitty'"),
        s("DeveloperAnswered", "window.__done = false; setTimeout(() => [...document.querySelectorAll('#agent-ask button')].find((b) => b.textContent.trim() === 'Allow').click(), 1200); setTimeout(() => { window.dispatchEvent(new CustomEvent('commonty-agent')); window.__done = true; }, 1500)", "=window.__done && !document.querySelector('#agent-ask')"),
        s("DeveloperStop", "__w.click('.tab.developer c-row.program .act', 'Stop')", "=!document.querySelector('.tab.developer c-row.program .act')"),
        // Photos is allowed with a scope chosen in the question: read only, one album
        s("DeveloperPhotosAsk", "__w.world({ agentAskPhotos: true })", "=document.querySelector('#agent-ask .words')?.textContent === 'darktable wants to use Photos' && document.querySelectorAll('#agent-ask .ask-choice input').length === 4"),
        s("DeveloperPhotosScope", "window.__done = false; __w.click('#agent-ask .ask-choice label', 'These albums'); setTimeout(() => __w.click('#agent-ask .ask-albums label', 'Grandma 90'), 200); setTimeout(() => [...document.querySelectorAll('#agent-ask button')].find((b) => b.textContent.trim() === 'Allow').click(), 1300); setTimeout(() => { window.dispatchEvent(new CustomEvent('commonty-agent')); window.__done = true; }, 1600)", "=window.__done && !document.querySelector('#agent-ask') && document.querySelector('.tab.developer')?.textContent.includes('Photos: read only, 1 album')"),
        // a login that asks for the PIN, filled in a browser: Allow is the PIN, and a wrong one leaves the question
        s("DeveloperPinAsk", "__w.world({ agentAskPin: true })", "=document.querySelector('#agent-ask .words')?.textContent.includes('Bank') && !!document.querySelector('#agent-ask c-pin') && document.activeElement?.closest('#agent-ask c-pin')"),
        s("DeveloperPinWrong", "setTimeout(() => { __w.type('#agent-ask c-pin input', '111111'); __w.click('#agent-ask button', 'Allow'); }, 1200)", "=document.querySelector('.c-toast')?.textContent.includes('wrong PIN') && document.querySelector('#agent-ask c-pin').value === ''"),
        s("DeveloperPinRight", "__w.type('#agent-ask c-pin input', '123456'); __w.click('#agent-ask button', 'Allow'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 300)", "=!document.querySelector('#agent-ask')"),
        // nothing viewed need be kept on this device (photos.md, Browsing)
        s("SettingsKeepNothing", "__w.click('c-sidenav button', 'Storage')", "=[...document.querySelectorAll('select')].find((x) => x.ariaLabel === 'Keep recently viewed')?.querySelector('option')?.textContent === 'Nothing'"),
        // what Monty remembers goes only by the question's own button
        s("SettingsMontyKept", "(async () => { const rest = () => new Promise((r) => setTimeout(r, 300)); window.__done = false; window.__asked = []; __w.click('c-sidenav button', 'Monty'); await rest(); for (const no of [() => document.activeElement.click(), () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })), () => document.querySelector('.c-veil').dispatchEvent(new MouseEvent('mousedown', { bubbles: true }))]) { __w.click('.sect-head c-button button', 'Delete all'); await rest(); window.__asked.push(document.querySelector('.c-popup h2')?.textContent, document.activeElement.textContent); no(); await rest(); window.__asked.push(document.querySelector('.c-popup') === null); } window.__done = true; })()",
          "=window.__done && window.__asked.join() === 'Delete everything?,Cancel,true,Delete everything?,Cancel,true,Delete everything?,Cancel,true' && document.querySelectorAll('.monty-note').length === 2"),
        s("SettingsMontyForgot", "__w.click('.sect-head c-button button', 'Delete all'); __w.click('.c-popup .danger')", "=!document.querySelector('.c-popup') && document.querySelectorAll('.monty-note').length === 0 && [...document.querySelectorAll('.tab c-row')].some((r) => r.textContent.includes('Nothing yet'))"),
        s("SettingsDevice", "__w.click('c-sidenav button', 'This device')", "=document.querySelector('c-sidenav [aria-selected=true] .label')?.textContent === 'This device' && !!document.querySelector('c-toggle')"),
        // crash reports (app.md, Crash reports): off to start with, one
        // sentence of what goes; a report waiting is shown whole, then not sent
        s("CrashReportsOff", "", "=(() => { const r = [...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports'); return r && r.querySelector('c-toggle button')?.ariaChecked === 'false' && r.querySelector('.meta')?.textContent.startsWith('After a crash, sends') && !document.querySelector('.crash-ask'); })()"),
        s("CrashReportsOn", "[...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports').querySelector('c-toggle button').click()", "=[...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === 'Send crash reports')?.querySelector('c-toggle button')?.ariaChecked === 'true' && !document.querySelector('.crash-ask')"),
        s("CrashAsked", "__w.world({ crashWaiting: 1 }).then(() => import('./app.js')).then((a) => a.refresh())", "=(() => { const p = document.querySelector('.crash-ask'); const t = p?.querySelector('pre.crash-report')?.textContent ?? ''; return p && JSON.parse(t).kind === 'panic' && JSON.parse(t).at === 'app/tauri/src/movies.rs:120:9' && [...p.querySelectorAll('.c-popup-foot button')].map((b) => b.textContent).join() === \"Don't send,Always send,Send\"; })()"),
        s("CrashNotSent", "__w.click('.crash-ask .c-popup-foot button', \"Don't send\")", "=!document.querySelector('.crash-ask')"),
        // each row of About opens its own page
        s("AboutRows", "(async () => { window.__about = []; const a = await import('./app.js'); for (const t of [\"What's new\", 'Licences', 'Report a bug']) { let r; while (!(r = [...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent === t))) await new Promise(requestAnimationFrame); r.querySelector('.act').click(); window.__about.push(document.querySelector('.licences .page-title')?.textContent); a.go('settings', { tab: 'device' }); } })()", "=window.__about?.join() === \"What's new,Licences,Report a bug\" && document.querySelector('.tab c-toggle')"),
        s("ChangePin", "__w.click('c-row .act', 'Change')", "c-pin#pin-new"),
        s("PinChanged", "__w.type('#pin-now input', '123456'); __w.type('#pin-new input', '654321'); __w.click('.flow c-button button', 'Save PIN')", "=document.querySelector('.c-toast') && document.querySelector('c-toggle')"),
        // the code shows at once; a device asks; No is the default
        s("AddDevice", "__w.click('c-sidenav button', 'Account'); setTimeout(() => __w.click('c-button button', 'Add a device'), 300)", "=document.querySelector('.adding canvas') && document.querySelector('.adding code')?.textContent === 'K7D2-P4X9-M2C8-QRTV' && document.querySelector('c-field#approve-code')"),
        s("AddDeviceAsks", "__w.world({ compared: true })", "=document.querySelector('.adding .check-number')?.textContent === '482 913' && document.activeElement?.textContent === 'No' && document.querySelector('.adding .who')?.textContent.includes('Pixel 9')"),
        s("AddDeviceAdded", "setTimeout(() => __w.click('.adding c-button button', 'Approve'), 1100)", "=document.querySelector('.adding c-notice')?.textContent.includes('Added')"),
        // the other direction: a phone reads the code a new device shows
        s("ScanCode", "__w.world({ camera: true, compared: false }).then(() => import('./app.js')).then((a) => a.refresh().then(() => { a.go('addDevice'); setTimeout(() => __w.click('.flow c-button button', 'Scan its code'), 600); }))", "=document.querySelector('.adding c-notice')?.textContent.includes('is asking')"),
        // a TV's code: what it may play is said before the press, and it is
        // listed apart from the devices, to be removed
        s("AddTvAsks", "__w.world({ camera: false, tv: true }).then(() => import('./app.js')).then((a) => a.refresh().then(() => { a.go('settings', { tab: 'account' }); setTimeout(() => __w.click('c-button button', 'Add a device'), 300); setTimeout(() => __w.world({ compared: true }), 900); }))", "=document.querySelector('.adding h2')?.textContent === 'Let this TV play your films?' && document.querySelector('.adding .who')?.textContent.includes('Living room') && document.querySelector('.adding .check-number')?.textContent === '482 913' && document.activeElement?.textContent === 'No'"),
        s("AddTvAdded", "setTimeout(() => __w.click('.adding c-button button', 'Approve'), 1100)", "=document.querySelector('.adding c-notice')?.textContent.includes('Your films will appear on it')"),
        s("TvListed", "__w.click('.adding c-button button', 'Done')", "=[...document.querySelectorAll('.sect:not([hidden])')].find((x) => x.querySelector('h2')?.textContent === 'TVs')?.querySelector('c-row .title')?.textContent === 'Living room'"),
        // an album turned on for it; its PIN, set and then taken away
        s("TvChange", "[...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').querySelector('c-row .act').click()", "=document.querySelector('.flow h1')?.textContent === 'Living room' && [...document.querySelectorAll('.flow c-toggle button')].some((b) => b.ariaLabel === 'Grandma 90' && b.ariaChecked === 'false')"),
        s("TvAlbumOn", "document.querySelector('.flow c-toggle button').click(); setTimeout(() => __w.click('.back-link'), 300)", "=[...document.querySelectorAll('.sect:not([hidden])')].find((x) => x.querySelector('h2')?.textContent === 'TVs')?.textContent.includes('Shows photo albums')"),
        s("TvPin", "[...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').querySelector('c-row .act').click()", "=document.querySelector('.flow c-toggle button')?.ariaChecked === 'true' && document.querySelector('c-pin#tv-pin') && !document.querySelector('.flow').textContent.includes('Remove PIN')"),
        s("TvPinSet", "__w.type('#tv-pin input', '204816'); __w.click('.flow c-button button', 'Save PIN')", "=[...document.querySelectorAll('.sect:not([hidden])')].find((x) => x.querySelector('h2')?.textContent === 'TVs')?.textContent.includes('Asks for a PIN')"),
        s("TvPinChange", "[...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').querySelector('c-row .act').click()", "=document.querySelector('.flow')?.textContent.includes('Remove PIN')"),
        s("TvPinOff", "__w.click('.flow c-button button', 'Remove PIN')", "=(() => { const t = [...document.querySelectorAll('.sect:not([hidden])')].find((x) => x.querySelector('h2')?.textContent === 'TVs')?.textContent; return t?.includes('Shows photo albums') && !t.includes('Asks for a PIN'); })()"),
        s("TvRemoveAsks", "[...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').querySelector('c-row .act:last-child').click()", "=[...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').textContent.includes('will stop playing within seconds')"),
        s("TvRemoved", "__w.click('.sect c-row .acts .danger', 'Remove')", "=!document.querySelector('.tab').textContent.includes('Living room') && [...document.querySelectorAll('.sect')].find((x) => x.querySelector('h2')?.textContent === 'TVs').hidden"),
        s("AddKey", "__w.world({ camera: false, tv: false, compared: false }).then(() => import('./app.js')).then((a) => a.refresh()).then(() => { setTimeout(() => __w.click('c-button button', 'Add a security key'), 300); })", "c-field#manage-key-pin"),
        s("AddPasskey", "__w.click('.back-link'); setTimeout(() => __w.click('c-button button', 'Add a passkey'), 300)", "=document.querySelector('c-pin#again') && [...document.querySelectorAll('h1')].some((h) => h.textContent === 'Add a passkey')"),
        s("ChangePassword", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Change'), 300)", "c-field#new-password"),
        // the recovery key tested behind the window: a wrong one refused, then
        // told when it ends; "Good" stands beside what it did not prove
        s("TestRecovery", "__w.click('.back-link'); setTimeout(() => [...document.querySelectorAll('.tab c-row')].find((r) => r.querySelector('.title')?.textContent === 'Test my recovery').querySelector('.act').click(), 300)", "c-field#test-recovery"),
        s("TestRecoveryWrong", "__w.type('#test-recovery input', 'CRK1-BBBBB'); __w.click('.flow c-button button', 'Test')", "=document.querySelector('.flow form c-notice:not([hidden])')?.textContent.includes('not a recovery key')"),
        s("TestRecoveryRuns", "__w.type('#test-recovery input', 'CRK1-AAAAA'); __w.click('.flow c-button button', 'Test')", "=document.querySelector('.flow c-notice')?.textContent.includes('Testing') && !document.querySelector('c-field#test-recovery')"),
        s("TestRecoveryLeft", "__w.click('.back-link')", "=[...document.querySelectorAll('.tab c-row')].find((r) => r.querySelector('.title')?.textContent === 'Test my recovery')?.querySelector('.meta')?.textContent === 'Testing…'"),
        s("TestRecoveryGood", "__w.world({ recoveryTest: { running: false, last: { at: Math.floor(Date.now() / 1000), outcome: 'good', why: null, files: 230, restored: 41, bytes: 64000000, notWhole: 2, faults: [], failed: [], notProved: ['189 files not read this time', '2 files or older versions not whole on the boxes', 'that the files outlive the loss of a home', 'what others share with this account', 'that every box did not hold back something newer'] } } }).then(() => dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['settings'] } })))",
          "=(() => { const r = [...document.querySelectorAll('.tab c-row')].find((x) => x.querySelector('.title')?.textContent.startsWith('Test my recovery')); return r?.querySelector('c-badge')?.textContent === 'Good' && r.querySelector('.meta').textContent.startsWith('41 of 230 files restored and checked, 64 MB · 2 not whole on the boxes · '); })()"),
        s("TestRecoveryResult", "[...document.querySelectorAll('.tab c-row')].find((r) => r.querySelector('.title')?.textContent.startsWith('Test my recovery')).querySelector('.act').click()", "=document.querySelectorAll('.tested li').length === 5 && document.querySelector('.tested').textContent.includes('2 files or older versions not whole on the boxes') && document.querySelector('c-field#test-recovery')"),
        s("TestRecoveryFailed", "document.activeElement.blur(); __w.world({ recoveryTest: { running: false, last: { at: Math.floor(Date.now() / 1000), outcome: 'failed', why: null, files: 230, restored: 40, bytes: 63000000, notWhole: 0, faults: ['disk 2 of 4 does not answer', 'did not come back as recorded: 1'], failed: ['Letters/2024.odt'], notProved: ['that the files outlive the loss of a home'] } } }).then(() => dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['settings'] } })))",
          "=document.querySelector('.tested c-badge')?.textContent === 'Failed' && document.querySelectorAll('.tested c-notice').length === 2 && document.querySelector('.tested li')?.textContent === 'Letters/2024.odt'"),
        s("ReplaceRecovery", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Replace'), 300)", "c-field#current-recovery"),
        s("ReplaceRecoveryShown", "__w.type('#current-recovery input', 'CRK1-AAAAA'); __w.type('#again input', '123456'); __w.click('.flow c-button button', 'Continue')", ".flow c-codebox.print-this"),
        s("ReplaceRecoveryCheck", "__w.click('.flow c-button button', \"I've saved it\")", "c-field#group-4"),
        s("RecoveryReplaced", "__w.type('#group-1 input', 'QW3RT'); __w.type('#group-4 input', 'HJK9L'); __w.click('.flow c-button button', 'Replace')", "=document.querySelector('.c-toast') && document.querySelector('c-sidenav')"),
        // Settings, Apps (docs/design/app.md, Apps): Git turned off on a slow
        // network is gone from Home within 100 ms, from search and from its
        // own screen; a game server still running is asked about; all on
        // again after
        // every app but AI, which is turned on and off in itself, and Friends
        s("AppsTab", "__w.click('c-sidenav button', 'Apps')", "=document.querySelectorAll('.apps-tab .sect:first-child c-row').length === window.__home.length - 2 && !document.querySelector('.apps-tab c-row[data-app=ai]') && [...document.querySelectorAll('.apps-tab .sect h2')].map((h) => h.textContent).join() === 'Your apps,In ourfamily,In acme' && [...document.querySelectorAll('.apps-tab c-toggle button')].every((b) => b.ariaChecked === 'true')"),
        s("AppsGitAsk", "__w.world({ netSlow: 800 }).then(() => document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').click())", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .words')?.textContent === 'Git leaves Home and search on all your devices.' && document.querySelector('.apps-tab .app-ask:not([hidden]) .kept').textContent === 'Nothing is deleted: data, servers and sites are kept. Turning it back on restores it as it was.' && document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').ariaChecked === 'true'"),
        s("AppsGitOffHome", "(() => { window.__apps = -1; __w.click('.apps-tab .app-ask:not([hidden]) c-button.off button'); const t = performance.now(); __w.click('c-header .home'); setTimeout(() => { window.__apps = [...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout('Git') ? performance.now() - t : -1; }, 0); })()", "=window.__apps >= 0 && window.__apps < 100"),
        still("AppsGitScreen", "import('./app.js').then((m) => m.go('git'))", "=document.querySelector('.home-page') && !document.querySelector('.git-home') && document.querySelector('c-header .home span:last-child')?.textContent === 'Commonty'", "an app that is off has no screen: Home stays"),
        s("AppsSearch", "__w.type('.big-search input', 'lake'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", ".results .hit"),
        s("AppsSearchOwn", "__w.click('.results c-tabs button', 'david')", "=[...document.querySelectorAll('.results .sect h2')].map((h) => h.textContent).join() === 'Mail,Games,People,Files,Photos' && document.querySelector('.results c-tabs [aria-selected=true]')?.textContent === 'david'"),
        s("AppsGamesAsk", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .running')?.textContent === 'Still running: Valheim server. Stop it, or leave it running?' && document.querySelector('.apps-tab .app-ask:not([hidden]) c-button.leave') && document.querySelector('.apps-tab .app-ask:not([hidden]) c-button.stop')"),
        s("AppsGamesStopped", "__w.click('.apps-tab .app-ask:not([hidden]) c-button.stop button')", "=document.querySelector('.c-toast:last-child').textContent === 'Games is off, and what it ran is stopped' && document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').ariaChecked === 'false' && !document.querySelector('.apps-tab .app-ask:not([hidden])')"),
        s("AppsOnHome", "(() => { window.__apps = -1; document.querySelector('.apps-tab .sect:first-child c-row[data-app=git] c-toggle button').click(); document.querySelector('.apps-tab .sect:first-child c-row[data-app=games] c-toggle button').click(); const t = performance.now(); __w.click('c-header .home'); setTimeout(() => { window.__apps = [...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout() ? performance.now() - t : -1; }, 0); })()", "=window.__apps >= 0 && window.__apps < 100"),
        still("AppsFastNetwork", "__w.world({ netSlow: 0 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        // acme's owner hides Git in acme's space (its signed settings): gone
        // from acme's Home and screens, still in the person's own; shown again
        s("AppsSpaceAsk", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .app-ask:not([hidden]) .words')?.textContent === 'Git leaves Home and search in acme for everyone in it.' && document.querySelector('.apps-tab .app-ask:not([hidden]) .kept')"),
        s("AppsSpaceOff", "__w.click('.apps-tab .app-ask:not([hidden]) c-button.off button'); setTimeout(() => import('./space.js').then((m) => m.pickSpace('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1')).then(() => __w.click('c-header .home')), 600)", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === 'Files,Movies'"),
        still("AppsSpaceScreen", "import('./app.js').then((m) => m.go('git'))", "=document.querySelector('.home-page') && !document.querySelector('.git-home')", "an app that is off has no screen: Home stays"),
        s("AppsSpaceOwn", "import('./space.js').then((m) => m.pickSpace(null)).then(() => __w.click('c-header .home'))", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout()"),
        s("AppsSpaceOn", "__w.menu('Settings'); setTimeout(() => document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button').click(), 400)", "=document.querySelector('.apps-tab .sect:nth-child(3) c-row[data-app=git] c-toggle button')?.ariaChecked === 'true' && document.querySelector('.c-toast:last-child').textContent === 'Git is on in acme'"),
        s("AppsSpaceDone", "__w.click('c-header .home')", ".home-page .apps"),
        // a status read that began before a settings write and answers after
        // it (Home's order, the space): the write stands, the stale answer is
        // read again. Home's order and the space are put back after
        s("StatusRace", "(async () => { window.__race = null; const app = await import('./app.js'); const apps = await import('./apps.js'); const space = await import('./space.js'); const was = app.status.settings.homeOrder?.keys ?? []; await __w.world({ statusSlow: 500 }); const read = app.refresh(); await new Promise((r) => setTimeout(r, 100)); await apps.setHomeOrder(['git', 'mail']); const read2 = app.refresh(); await new Promise((r) => setTimeout(r, 100)); await space.pickSpace('b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'); await Promise.all([read, read2]); const got = { order: app.status.settings.homeOrder?.keys?.join(), space: app.status.settings.space }; await __w.world({ statusSlow: 0 }); await apps.setHomeOrder(was); await space.pickSpace(null); await app.refresh(); window.__race = got; })().catch((e) => window.__errors.push('walk: ' + e))", "=(window.__note = `after the writes: ${JSON.stringify(window.__race)}`) && window.__race && window.__race.order === 'git,mail' && window.__race.space === 'b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1b1'"),
        still("StatusRaceDone", "__w.click('c-header .home')", "=[...document.querySelectorAll('.home-page .app > span:last-child')].map((a) => a.textContent).join() === __w.homeWithout()", "the race put Home back; the steps after start from it"),
        // Home arranged by hand (docs/design/app.md, Apps): Git dragged in
        // front of Mail, the others moving aside while it passes, drawn
        // within 50 ms, kept for the account; then back with the keyboard
        // ten times there and back: the slowest drag within 50 ms, whatever
        // the machine is doing (a drag reads no layout per move, arrange.js).
        // Each aimed where the tiles came to rest, as a person's hand does:
        // the drag places by the tiles' layout, not their slide under way
        s("HomeDrag", "(() => { window.__drag = -1; window.__mid = ''; const row = document.querySelector('.home-page .apps'); const names = () => [...row.querySelectorAll('.app')].map((b) => b.dataset.name).join(); const tile = (n) => [...row.querySelectorAll('.app')].find((b) => b.dataset.name === n); const ev = (t, el, x, y) => el.dispatchEvent(new PointerEvent(t, { bubbles: true, pointerId: 7, pointerType: 'mouse', button: 0, clientX: x, clientY: y })); const settle = () => row.getAnimations({ subtree: true }).forEach((a) => a.finish()); const drag = (to) => { const g = tile('Git').getBoundingClientRect(); const t = performance.now(); ev('pointerdown', tile('Git'), g.left + 40, g.top + 40); ev('pointermove', row, g.left + 20, g.top + 40); ev('pointermove', row, to.x, to.y); const mid = names() + (tile('Git').classList.contains('dragging') ? ' dragging' : ''); ev('pointerup', row, to.x, to.y); return [performance.now() - t, mid]; }; let worst = 0; for (let i = 0; i < 10; i++) { settle(); const m = tile('Mail').getBoundingClientRect(); const [a, mid] = drag({ x: m.left + 5, y: m.top + 40 }); worst = Math.max(worst, a); window.__mid = mid; if (i < 9) { settle(); const last = [...row.querySelectorAll('.app')].pop().getBoundingClientRect(); worst = Math.max(worst, drag({ x: last.right - 5, y: last.top + 40 })[0]); } } window.__drag = worst; })()", "=(window.__note = `slowest drag ${window.__drag.toFixed(1)} ms, ${window.__mid}`) && window.__mid === __w.homeGitAt(0) + ' dragging' && window.__drag >= 0 && window.__drag < 50 && [...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(0) && !document.querySelector('.home-page .app.dragging')"),
        s("HomeDragKept", "window.__left = window.__stayed = false; __w.click('.home-page .app', 'Files'); setTimeout(() => { window.__stayed = Boolean(document.querySelector('.home-page')); __w.click('.home-page .app', 'Files'); }, 100); setTimeout(() => { window.__left = !document.querySelector('.home-page'); __w.click('c-header .home'); }, 400)", "=window.__stayed && window.__left && [...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(0)"),
        s("HomeKeys", "(() => { const b = [...document.querySelectorAll('.home-page .app')].find((x) => x.dataset.name === 'Git'); b.focus(); for (let i = 0; i < 3; i++) document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', altKey: true, bubbles: true })); })()", "=[...document.querySelectorAll('.home-page .app')].map((b) => b.dataset.name).join() === __w.homeGitAt(3) && document.activeElement?.dataset.name === 'Git' && document.querySelector('.home-page .apps .sr')?.textContent === 'Git, 4 of ' + window.__home.length"),
        // Games (docs/design/games.md, The Games screen): David's targets, failing in the walk.
        // The library painted within 100 ms of the tap, from what the app carries: every
        // game its name on a coloured tile, never a blank grid
        // AI (docs/design/ai.md): the app's own screens, on made-up chats and a made-up provider
        // Nothing to answer at first: this computer's model, which needs no account, with its size and time said before
        s("AiHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('.ai-start h1')?.textContent === 'Download a model' && document.querySelector('.ai-start .meta').textContent === '1.3 GB · 2 min at 100 Mbit/s · No account needed' && document.querySelectorAll('.ai-start .ai-model').length === 1"),
        s("AiFirstDownload", "__w.click('.ai-start .act', 'Download')", "=document.querySelector('.ai-start h1')?.textContent === 'Downloading' && document.querySelector('.ai-start .ai-progress')?.value > 0 && document.querySelector('.ai-start .act').textContent === 'Pause'"),
        s("AiFirstPaused", "(() => { const t = setInterval(() => { if (document.querySelector('.ai-start .meta').textContent.startsWith('640.4 MB')) { clearInterval(t); __w.click('.ai-start .act', 'Pause'); } }, 50); })()", "=document.querySelector('.ai-start h1')?.textContent === 'Download paused' && document.querySelector('.ai-start .meta').textContent === '640.4 MB of 1.3 GB · 1 min at 100 Mbit/s · No account needed'"),
        s("AiFirstRemoved", "__w.click('.ai-start .act', 'Remove'); setTimeout(() => __w.click('.c-popup .c-btn', 'Remove'), 300)", "=!document.querySelector('.c-popup') && document.querySelector('.ai-start h1')?.textContent === 'Download a model'"),
        // or a key, and where one is made
        s("AiKeyAsk", "__w.click('.ai-start c-button button', 'Add a provider key')", "=document.querySelector('.c-popup .ai-keysat')?.textContent === 'Get a key at platform.claude.com. A Claude plan does not include one.'"),
        s("AiKeyWhere", "(() => { const p = document.querySelector('.c-popup select'); p.value = 'mistral'; p.dispatchEvent(new Event('change', { bubbles: true })); })()", "=document.querySelector('.c-popup .ai-keysat')?.textContent === 'Get a key at console.mistral.ai.'"),
        // added, the page is ready to be typed in
        s("AiReady", "(() => { const p = document.querySelector('.c-popup select'); p.value = 'anthropic'; p.dispatchEvent(new Event('change', { bubbles: true })); __w.type('.c-popup input[type=password]', 'made-up-key'); __w.click('.c-popup c-button button', 'Add key'); })()", "=!document.querySelector('.c-popup') && document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-pick select').selectedOptions[0]?.textContent === 'claude-opus-5-5 · Anthropic'"),
        // a model on this computer is in its settings: the quick one first
        s("AiModels", "__w.click('.ai-side c-sidenav button', 'Settings')", "=[...document.querySelectorAll('.ai-model c-row .title')].map((t) => t.firstChild.textContent).join() === 'Qwen3.5 2B,Qwen3.5 4B' && [...document.querySelectorAll('.ai-model .meta')].map((t) => t.textContent).join() === '1.3 GB · 2 min at 100 Mbit/s · Apache-2.0,2.7 GB · 4 min at 100 Mbit/s · Apache-2.0 · Better answers, half as fast · 1.5 GB more free space needed'"),
        s("AiDownload", "__w.click('.ai-model .act', 'Download')", "=document.querySelector('.ai-model .ai-progress')?.value > 0 && [...document.querySelectorAll('.ai-model .act')].map((b) => b.textContent).join() === 'Pause' && / of 1\\.3 GB/.test(document.querySelector('.ai-model .meta').textContent) && document.querySelector('c-toggle button[aria-label=\"Use AI\"]').ariaChecked === 'true'"),
        s("AiPaused", "setTimeout(() => __w.click('.ai-model .act', 'Pause'), 600)", "=[...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Remove,Resume' && document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB of 1.3 GB')"),
        // what came of it is the person's to free, and it can be asked for again
        s("AiPartRemoveAsk", "__w.click('.ai-model .act', 'Remove')", "=document.querySelector('.c-popup h2')?.textContent === 'Remove Qwen3.5 2B?' && document.querySelector('.c-popup').textContent.includes('640.4 MB on this device is freed.')"),
        s("AiPartRemoved", "__w.click('.c-popup .c-btn', 'Remove')", "=!document.querySelector('.c-popup') && document.querySelector('.ai-model .meta').textContent === '1.3 GB · 2 min at 100 Mbit/s · Apache-2.0' && [...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Download'"),
        s("AiDownloadAgain", "__w.click('.ai-model .act', 'Download')", "=document.querySelector('.ai-model .ai-progress')?.value > 0"),
        s("AiPausedAgain", "(() => { const t = setInterval(() => { if (document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB')) { clearInterval(t); __w.click('.ai-model .act', 'Pause'); } }, 50); })()", "=[...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Remove,Resume' && document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB of 1.3 GB')"),
        s("AiDownloaded", "__w.click('.ai-model .act', 'Resume')", "=document.querySelector('.ai-model .act')?.textContent === 'Remove' && !document.querySelector('.ai-progress')"),
        // what is typed is there again: after another screen, and after a lock with the last keys just pressed
        // a long text is read before it is sent, and can be left unread; what is typed after it stays unread too
        s("AiReading", "__w.click('.ai-side c-sidenav button', 'New chat'); setTimeout(() => __w.type('.ai-composer textarea', 'Cancel this. '.repeat(100)), 400)", "=!document.querySelector('.ai-reading').hidden && document.querySelector('.ai-reading c-meter').ariaValueText === '25%, read'"),
        s("AiReadingCancelled", "__w.click('.ai-reading c-button button', 'Cancel'); setTimeout(() => __w.type('.ai-composer textarea', 'Cancel this. '.repeat(100) + 'And that. '.repeat(100)), 200); window.__later = false; setTimeout(() => { window.__later = true; }, 1500)", "=window.__later && document.querySelector('.ai-reading').hidden && document.querySelector('.ai-composer textarea').value.endsWith('And that. ')"),
        s("AiReadingAgain", "__w.type('.ai-composer textarea', 'Another text. '.repeat(100))", "=!document.querySelector('.ai-reading').hidden"),
        s("AiReadingDone", "", "=document.querySelector('.ai-reading').hidden && document.querySelector('.ai-composer textarea').value.startsWith('Another text.')"),
        // changed while it is read: the reading ends with the key, not after a pause. Left: nothing waits, and it is there and read again
        s("AiReadingLong", "__w.type('.ai-composer textarea', 'Cancel that. '.repeat(100))", "=!document.querySelector('.ai-reading').hidden"),
        s("AiReadingChanged", "__w.type('.ai-composer textarea', 'Gone'); window.__ended = document.querySelector('.ai-reading').hidden", "=window.__ended && document.querySelector('.ai-reading').hidden && document.querySelector('.ai-composer textarea').value === 'Gone'"),
        s("AiReadingLeave", "__w.type('.ai-composer textarea', 'Cancel it too. '.repeat(100)); window.__left = 0; { const t = setInterval(() => { if (document.querySelector('.ai-reading').hidden) return; clearInterval(t); __w.click('c-header .home'); window.__left = 1; }, 50); }", "=window.__left === 1 && document.querySelector('.home-page') && !document.querySelector('.ai-page')"),
        s("AiReadingBack", "__w.click('.home-page .app', 'AI')", "=!document.querySelector('.ai-reading').hidden && document.querySelector('.ai-composer textarea').value === 'Cancel it too. '.repeat(100)"),
        s("AiReadingDeleted", "__w.type('.ai-composer textarea', ''); window.__ended = document.querySelector('.ai-reading').hidden", "=window.__ended && document.querySelector('.ai-reading').hidden"),
        s("AiTyped", "__w.click('.ai-side c-sidenav button', 'New chat'); setTimeout(() => { __w.type('.ai-composer textarea', 'How do I hang'); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300); }, 400)", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang' && document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-pick select').selectedOptions[0]?.textContent === 'Qwen3.5 2B · this device' && document.querySelector('.ai-attach').hidden"),
        // spoken into the message, after what is typed, and not sent; Monty's own field too
        s("AiSpeak", "window.__TAURI__.core.invoke('dictation', { action: { do: 'download' } }).then(() => __w.click('.ai-side c-sidenav button', 'Settings')); setTimeout(() => __w.click('.ai-side c-sidenav button', 'New chat'), 500); setTimeout(() => document.querySelector('.ai-composer .talk button').click(), 1200)", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang good morning' && document.querySelector('.ai-composer .talk.live button').ariaLabel === 'Stop speaking' && document.querySelector('.dic-float').hidden"),
        s("AiSpoken", "document.querySelector('.ai-composer textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang Good morning.' && !document.querySelector('.ai-composer .talk.live') && !document.querySelector('.ai-you')"),
        s("AiMontySpeak", "document.querySelector('#monty .m-btn').click(); setTimeout(() => document.querySelector('#monty .talk button').click(), 300)", "=document.querySelector('#monty .m-in').value === 'good morning' && document.querySelector('#monty .talk.live')"),
        s("AiMontySpoken", "document.querySelector('#monty .talk button').click(); setTimeout(() => { window.__spoken = document.querySelector('#monty .m-in').value; document.querySelector('#monty .m-in').value = ''; document.querySelector('#monty [aria-label=Close]').click(); }, 600)", "=window.__spoken === 'Good morning.' && document.querySelector('#monty .m-panel').hidden"),
        // however his panel goes while he listens, the recording ends with it; and so when the AI page is left
        s("AiMontyCloses", "(async () => { const rest = (ms) => new Promise((r) => setTimeout(r, ms)), at = (q) => document.querySelector('#monty ' + q), run = async () => (await window.__TAURI__.core.invoke('dictation', { action: { do: 'level' } })).run; window.__ends = []; const esc = () => at('.m-in').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); for (const close of [() => at('[aria-label=Close]').click(), esc, () => at('.m-btn').click(), () => at('.m-arrow').click()]) { if (at('.m-panel').hidden) at('.m-btn').click(); await rest(200); at('.talk button').click(); await rest(700); const on = await run(); close(); await rest(150); __ends.push(on === 1 && await run() === null && at('.m-panel').hidden && !at('.talk.live')); } at('.m-arrow').click(); at('.m-in').value = ''; await rest(1500); window.__endsDone = true; })()", "=window.__endsDone && window.__ends.join() === 'true,true,true,true' && !document.querySelector('#monty.m-tucked') && document.querySelector('#monty .m-panel').hidden"),
        s("AiSpeakLeft", "(async () => { const rest = (ms) => new Promise((r) => setTimeout(r, ms)), run = async () => (await window.__TAURI__.core.invoke('dictation', { action: { do: 'level' } })).run; document.querySelector('.ai-composer .talk button').click(); await rest(700); const on = await run(); __w.click('.ai-side c-sidenav button', 'Settings'); await rest(300); window.__left = [on, await run()]; __w.click('.ai-side c-sidenav button', 'New chat'); })()", "=window.__left?.[0] === 1 && window.__left[1] === null && document.querySelector('.ai-composer textarea') && !document.querySelector('.talk.live')"),
        s("AiTypedLock", "__w.type('.ai-composer textarea', 'How do I hang a shelf?'); __w.menu('Lock')", "=document.querySelector('.locked c-pin#pin, .locked c-button') && !document.body.textContent.includes('Kettle')"),
        // nothing of the person's is left in the page meanwhile
        s("AiForgotten", "import('./screens/ai/state.js').then((m) => { window.__ai = [m.ai.state, m.ai.chats, m.ai.opened.size, m.ai.live.size]; })", "=window.__ai?.join() === ',,0,0'"),
        s("AiTypedKept", "__w.world({ updateReady: false }); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => __w.click('.home-page .app', 'AI'), 600)", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang a shelf?'"),
        // an answer comes word by word; what is typed under it meanwhile stays
        s("AiWriting", "__w.click('.ai-send button'); setTimeout(() => __w.type('.ai-composer textarea', 'And a mirror?'), 700)", "=document.querySelector('[data-live] .ai-text')?.textContent.startsWith('Measure') && document.querySelector('.ai-send button').ariaLabel === 'Stop' && document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-you').textContent === 'How do I hang a shelf?' && document.querySelector('.ai-side [aria-selected=true] .label').textContent === 'How do I hang a shelf?'"),
        s("AiWritingLock", "window.__cut = document.querySelector('[data-live] .ai-text').textContent.length; __w.menu('Lock')", "=document.querySelector('.locked c-pin#pin, .locked c-button') && window.__cut > 0"),
        // cut by the lock, it goes on where it was, and says at its end what answered
        s("AiWentOn", "__w.world({ updateReady: false }); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => __w.click('.home-page .app', 'AI'), 600); setTimeout(() => __w.click('.ai-recents button', 'How do I hang a shelf?'), 1200)", "=document.querySelector('.ai-answer .ai-text')?.textContent.startsWith('Measure the shelf twice') && document.querySelector('.ai-answer .ai-text').textContent.endsWith('tighten both.') && document.querySelectorAll('.ai-answer').length === 1 && document.querySelector('.ai-where')?.textContent === 'This device · Qwen3.5 2B' && document.querySelector('.ai-composer textarea').value === 'And a mirror?'"),
        s("AiChat", "__w.click('.ai-recents button', 'Kettle descaling')", "=[...document.querySelectorAll('.ai-answer')].some((a) => a.textContent.includes('vinegar')) && document.querySelector('.ai-composer textarea').value === ''"),
        // changed where it stands, and what is typed below stays
        s("AiEdit", "__w.type('.ai-composer textarea', 'Not sent yet'); document.querySelector('.ai-you .ai-edit button').click()", "=document.activeElement === document.querySelector('.ai-editing textarea') && document.activeElement.value === 'How do I descale a kettle?' && document.querySelector('.ai-composer textarea').value === 'Not sent yet'"),
        s("AiEditCancelled", "__w.click('.ai-editing c-button button', 'Cancel')", "=!document.querySelector('.ai-editing') && document.querySelector('.ai-you').firstChild.textContent === 'How do I descale a kettle?' && !document.querySelector('.ai-send button').disabled"),
        // sent, the words below are still there, also after a lock
        s("AiEditSent", "document.querySelector('.ai-you .ai-edit button').click(); __w.type('.ai-editing textarea', 'How do I clean a kettle?'); __w.click('.ai-editing c-button button', 'Send')", "=document.querySelectorAll('.ai-you').length === 1 && document.querySelector('.ai-you').textContent === 'How do I clean a kettle?' && document.querySelector('.ai-composer textarea').value === 'Not sent yet' && document.querySelector('.ai-send button').ariaLabel === 'Send' && document.querySelector('.ai-answer .ai-text')?.textContent.endsWith('tighten both.')"),
        s("AiEditLock", "__w.menu('Lock')", "=!!document.querySelector('.locked c-pin#pin, .locked c-button')"),
        s("AiEditKept", "__w.world({ updateReady: false }); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => __w.click('.home-page .app', 'AI'), 600); setTimeout(() => __w.click('.ai-recents button', 'Kettle descaling'), 1200)", "=document.querySelector('.ai-composer textarea').value === 'Not sent yet' && document.querySelector('.ai-title')?.textContent === 'Kettle descaling'"),
        s("AiEmpty", "__w.type('.ai-composer textarea', '')", "=document.querySelector('.ai-send button').disabled"),
        s("AiDeleteAsk", "__w.click('.ai-head c-iconbutton button')", "=document.querySelector('.c-popup h2')?.textContent === 'Delete this chat?'"),
        s("AiDeleted", "__w.click('.c-popup .c-btn.danger')", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.ai-recents .label')].map((a) => a.textContent).join() === 'How do I hang a shelf?,Trip to Lisbon'"),
        // a provider: who is waited for and how long, that it thinks, that it is full, and asked again by the person
        s("AiWaiting", "__w.click('.ai-recents button', 'Trip to Lisbon'); setTimeout(() => { const p = document.querySelector('.ai-pace select'); p.value = 'thorough'; p.dispatchEvent(new Event('change', { bubbles: true })); __w.type('.ai-composer textarea', 'Is it busy?'); __w.click('.ai-send button'); }, 500)", "=document.querySelector('[data-live] .ai-waits [role=status]')?.textContent === 'Waiting for Anthropic' && /^[1-9]\\d* s$/.test(document.querySelector('.ai-secs').textContent) && !document.querySelector('.ai-pace').hidden && document.querySelector('.ai-pace select').value === 'thorough'"),
        s("AiThinking", "import('./screens/ai/state.js').then((m) => m.ask({ do: 'walkGo' }))", "=document.querySelector('[data-live] .ai-waits [role=status]')?.textContent === 'Thinking'"),
        s("AiFull", "import('./screens/ai/state.js').then((m) => m.ask({ do: 'walkGo' }))", "=document.querySelector('.ai-failed c-notice')?.textContent === 'Anthropic is overloaded right now' && document.querySelector('.ai-failed c-button button').textContent === 'Try again' && document.querySelectorAll('.ai-answer').length === 1"),
        s("AiTryAgain", "__w.click('.ai-failed c-button button', 'Try again')", "=!document.querySelector('.ai-failed') && document.querySelector('.ai-answer .ai-where')?.textContent.startsWith('Anthropic · your key') && document.querySelector('.ai-branch').textContent.includes('2/2')"),
        // its settings, and nothing offered that does not work yet
        s("AiSettings", "__w.click('.ai-side c-sidenav button', 'Settings')", "=[...document.querySelectorAll('.ai-main .sect h2')].map((h) => h.textContent).join() === 'AI,Models on this device,ChatGPT plan,Provider keys,Programs on this computer' && !/Connectors|MCP|Skills|Run code|Images/.test(document.querySelector('.ai-page').textContent)"),
        // ChatGPT: what is sent is said before the press; the browser is waited for, and can be given up
        s("AiChatgpt", "[...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].find((b) => b.textContent === 'Continue with ChatGPT').click()", "=[...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Cancel' && [...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelector('.meta').textContent === 'Finish signing in in your browser'"),
        // an answer nobody knows is a line that can be copied
        s("AiChatgptCancel", "[...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].find((b) => b.textContent === 'Cancel').click()", "=[...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Continue with ChatGPT' && [...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelector('.meta').textContent.startsWith('New, and may not work yet. Sent to OpenAI: ') && document.querySelector('.ai-main c-notice span:not(.icon)')?.textContent === 'OpenAI refused the sign-in' && document.querySelector('.ai-main c-notice .c-copy') !== null"),
        s("AiChatgptWhose", "[...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].find((b) => b.textContent === 'Continue with ChatGPT').click()", "=document.querySelector('.c-popup h2')?.textContent === 'Use this ChatGPT account?' && document.querySelector('.c-popup .c-popup-text').textContent === 'ann@example.org' && [...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].map((b) => b.textContent).sort().join() === 'Cancel,Use account'"),
        s("AiChatgptIn", "__w.click('.c-popup c-button button', 'Use account')", "=!document.querySelector('.c-popup') && [...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Sign out' && [...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelector('.meta').textContent.startsWith('ann@example.org · ')"),
        // its model picked: whose plan it is stands by the words, and no picture is offered
        s("AiChatgptPlan", "__w.click('.ai-side c-sidenav button', 'New chat'); setTimeout(() => { const p = document.querySelector('.ai-pick select'); p.value = [...p.options].find((o) => o.textContent === 'GPT X · ChatGPT').value; p.dispatchEvent(new Event('change', { bubbles: true })); }, 500)", "=document.querySelector('.ai-plan:not([hidden]) span')?.textContent === 'Using ChatGPT plan' && document.querySelector('.ai-attach').hidden"),
        // signed out, the choice stays ChatGPT's: no key takes its place unasked
        s("AiChatgptOut", "__w.click('.ai-side c-sidenav button', 'Settings'); setTimeout(() => { [...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].find((b) => b.textContent === 'Sign out').click(); setTimeout(() => __w.click('.c-popup .c-btn', 'Sign out'), 200); setTimeout(() => __w.click('.ai-side c-sidenav button', 'New chat'), 700); }, 400)", "=document.querySelector('.ai-pick select')?.selectedOptions[0]?.textContent === 'gpt-x · ChatGPT, signed out'"),
        s("AiChatgptDone", "(() => { const p = document.querySelector('.ai-pick select'); p.value = p.options[0].value; p.dispatchEvent(new Event('change', { bubbles: true })); __w.click('.ai-side c-sidenav button', 'Settings'); })()", "=document.querySelectorAll('.ai-main c-row .title').length > 0 && [...document.querySelectorAll('.ai-main c-row .title')].filter((t) => /^(Sign-out not confirmed by OpenAI|Disconnect Commonty in ChatGPT)$/.test(t.firstChild.textContent)).length === 2 && [...[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'ChatGPT').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Continue with ChatGPT'"),
        s("AiChatgptSeen", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'Disconnect Commonty in ChatGPT').querySelector('.act').click()", "=![...document.querySelectorAll('.ai-main c-row .title')].some((t) => t.firstChild.textContent === 'Disconnect Commonty in ChatGPT')"),
        s("AiAddKey", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.textContent.startsWith('Add a key')).querySelector('.act').click()", "=document.querySelector('.c-popup c-field input[type=password]') && document.querySelector('.c-popup c-field[hidden]')"),
        s("AiAddKeyClosed", "__w.click('.c-popup c-button button', 'Cancel')", "=!document.querySelector('.c-popup')"),
        // a key by a name of its own
        s("AiKeyNamed", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.textContent.startsWith('Add a key')).querySelector('.act').click(); setTimeout(() => { __w.type('.c-popup input[type=password]', 'made-up-key'); __w.type('.c-popup input[placeholder=Optional]', 'Work'); __w.click('.c-popup c-button button', 'Add key'); }, 300)", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.ai-main c-row .title')].some((t) => t.firstChild.textContent === 'Work')"),
        s("AiKeyNamedGone", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.querySelector('.title')?.firstChild.textContent === 'Work').querySelector('.act').click(); setTimeout(() => __w.click('.c-popup .c-btn', 'Remove'), 300)", "=!document.querySelector('.c-popup') && ![...document.querySelectorAll('.ai-main c-row .title')].some((t) => t.firstChild.textContent === 'Work')"),
        s("AiPrograms", "document.querySelector('c-toggle button[aria-label=\"Let programs use AI\"]').click()", "=[...document.querySelectorAll('.ai-main c-row .meta')].some((m) => m.textContent === 'http://127.0.0.1:41414/v1')"),
        s("AiProgramKey", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.textContent.startsWith('Add a program')).querySelector('.act').click(); setTimeout(() => { __w.type('.c-popup c-field input', 'Notes'); __w.click('.c-popup c-button button', 'Make key'); }, 300)", "=document.querySelector('.c-popup h2')?.textContent === 'Key for Notes' && [...document.querySelectorAll('.c-popup c-codebox code')].map((c) => c.textContent.slice(0, 7)).join() === 'ck-aaaa,http://'"),
        // the person's own box: its model is fetched there, and answers from here on
        // off until the person turns it on
        s("AiBox", "__w.click('.c-popup c-button button', 'Done'); import('./screens/ai/state.js').then((m) => m.ask({ do: 'walkBox' }))", "=[...document.querySelectorAll('.ai-main .sect h2')].map((h) => h.textContent).join() === 'AI,Models on your boxes,Models on this device,ChatGPT plan,Provider keys,Programs on this computer' && document.querySelector('c-toggle button[aria-label=\"AI on home\"]')?.ariaChecked === 'false' && !document.querySelector('.ai-model .meta').textContent.startsWith('home')"),
        s("AiBoxOn", "document.querySelector('c-toggle button[aria-label=\"AI on home\"]').click()", "=document.querySelector('c-toggle button[aria-label=\"AI on home\"]')?.ariaChecked === 'true' && document.querySelector('.ai-model .meta').textContent === 'home · 12.1 GB · 16 min at 100 Mbit/s · Apache-2.0' && document.querySelector('.ai-model .act').textContent === 'Download'"),
        s("AiBoxDownload", "__w.click('.ai-model .act', 'Download')", "=document.querySelector('.ai-model .act')?.textContent === 'Pause' && document.querySelector('.ai-model .ai-progress')?.value > 0"),
        s("AiBoxPaused", "__w.click('.ai-model .act', 'Pause')", "=document.querySelector('.ai-model .act')?.textContent === 'Resume' && document.querySelector('.ai-model .meta').textContent.startsWith('home · 6.1 GB of 12.1 GB')"),
        s("AiBoxReady", "__w.click('.ai-model .act', 'Resume'); setTimeout(() => __w.click('.ai-side c-sidenav button', 'New chat'), 400); setTimeout(() => { const p = document.querySelector('.ai-pick select'); p.value = 'own'; p.dispatchEvent(new Event('change', { bubbles: true })); }, 1200)", "=[...document.querySelectorAll('.ai-pick option')].slice(0, 2).map((o) => o.textContent).join() === 'gpt-oss 20B · your box,Qwen3.5 2B · this device' && document.querySelector('.ai-pick').value === 'own' && document.querySelector('.ai-attach').hidden"),
        s("AiBoxAnswer", "__w.type('.ai-composer textarea', 'Is it level?'); __w.click('.ai-send button')", "=document.querySelector('.ai-where')?.textContent === 'Your box home · gpt-oss 20B'"),
        // Monty answers from that box: word by word, and Stop leaves what he wrote
        s("MontyOpen", "document.querySelector('#monty .m-btn').click()", "=!document.querySelector('#monty .m-panel').hidden && document.activeElement === document.querySelector('#monty .m-in')"),
        s("MontyWriting", "window.__ask = (t) => { const i = document.querySelector('#monty .m-in'); i.value = t; document.querySelector('#monty form').requestSubmit(); }; __ask('how long does an egg take?')", "=/^Six minutes/.test([...document.querySelectorAll('#monty .m-monty')].at(-1)?.textContent) && document.querySelector('#monty .m-send').textContent === 'Stop'"),
        s("MontyAnswer", "", "=document.querySelector('#monty .m-monty')?.textContent.endsWith('when the water boils.') && document.querySelectorAll('#monty .m-monty').length === 1 && document.querySelector('#monty .m-send').textContent === 'Send'"),
        s("MontyStop", "__ask('tell me a long story'); setTimeout(() => document.querySelector('#monty .m-send').click(), 1200)", "=(() => { const l = [...document.querySelectorAll('#monty .m-monty')]; return l.length === 2 && /^word1 .*word\\d+$/.test(l[1].textContent) && document.querySelector('#monty .m-send').textContent === 'Send'; })()"),
        s("MontyGo", "__ask('what did I send?')", "=document.querySelector('.mail .folders [aria-current], .mail c-sidenav [aria-current], .mail .list-head h1')?.textContent.startsWith('Sent')"),
        // Mail keeps the folder it was left on: the phone's steps start in the inbox
        s("MontyTwo", "__w.click('.folder', 'Inbox'); __ask('my shows')", "=[...document.querySelectorAll('#monty .m-opt')].map((b) => b.textContent).join() === 'Shows,Movies & TV'"),
        s("MontyTwoGo", "document.querySelector('#monty .m-opt').click()", "=document.querySelector('.mv-main button[aria-pressed=true]')?.textContent === 'Shows'"),
        s("MontyClosed", "document.querySelector('#monty .m-head button[aria-label=Close]').click(); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('#monty .m-panel').hidden && document.querySelector('.ai-side')"),
        // the box off, this device's own model answers; steps it makes up give way to the page
        s("MontyHere", "__w.click('.ai-side c-sidenav button', 'Settings'); setTimeout(() => document.querySelector('c-toggle button[aria-label=\"AI on home\"]').click(), 300); setTimeout(() => { document.querySelector('#monty .m-btn').click(); __ask('how long does an egg take?'); }, 700)", "=document.querySelector('c-toggle button[aria-label=\"AI on home\"]')?.ariaChecked === 'false' && [...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent.endsWith('when the water boils.') && document.querySelector('#monty .m-send').textContent === 'Send'"),
        s("MontyHereGo", "__ask('how do I see what I sent?')", "=document.querySelector('.mail .folders [aria-current], .mail c-sidenav [aria-current], .mail .list-head h1')?.textContent.startsWith('Sent') && ![...document.querySelectorAll('#monty .m-line')].some((l) => l.textContent.startsWith('Open the'))"),
        // a company answers as him by the person's choice: what it gets is said first, and used up it is said and the others are offered
        s("MontyAway", "document.querySelector('#monty .m-head button[aria-label=Close]').click(); __w.click('.folder', 'Inbox'); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300); setTimeout(() => __w.click('.ai-side c-sidenav button', 'Settings'), 900); setTimeout(() => { const p = document.querySelector('.ai-monty select'); p.value = [...p.options].find((o) => o.textContent.startsWith('claude-opus')).value; p.dispatchEvent(new Event('change', { bubbles: true })); }, 1700)", "=document.querySelector('.ai-monty select')?.selectedOptions[0]?.textContent.startsWith('claude-opus')"),
        s("MontyAwayAsk", "document.querySelector('#monty .m-btn').click(); __ask('how do I share an album?')", "=(() => { const l = [...document.querySelectorAll('#monty .m-line')].map((x) => x.textContent); return /^Monty asks .+: it gets your question, this conversation and the app's name\\.$/.test(l.at(-2)) && l.at(-1) === 'You choose who sees it.' && [...document.querySelectorAll('#monty c-button')].some((b) => b.textContent.startsWith('Guide: ')) && document.querySelector('#monty .m-with')?.textContent.startsWith('Answers with '); })()"),
        // what he says he did is held against what was done: nothing yet
        s("MontyNotDone", "__ask('put yoga in my calendar')", "=[...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent === \"Sure. I haven't done that. Nothing was made or changed.\" && ![...document.querySelectorAll('#monty .m-line')].some((l) => l.textContent.includes('have added'))"),
        // what he would do is on a card first; done after a press, and it opens. Pages is left as it was
        s("MontyDoes", "__ask('make a page with a packing list')", "=(() => { const c = document.querySelector('#monty .m-does'); return c?.querySelector('b').textContent === 'Make a page' && c.querySelector('p').textContent === 'Packing list' && c.querySelector('.m-text').textContent === '- [ ] Towels\\n- [ ] Sun cream' && ![...document.querySelectorAll('#monty .m-line')].some((l) => l.textContent.includes('DO {')); })()"),
        s("MontyDone", "__w.click('#monty .m-does c-button button', 'Make it')", "=[...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent === 'Made the page \u{201c}Packing list\u{201d}.' && !document.querySelector('#monty .m-does')"),
        s("MontyDoneOpen", "__w.click('#monty .m-log c-button button', 'Open')", "=document.querySelector('.pmain')?.textContent.includes('Sun cream') && document.querySelector('.pmain .ptitle, .pmain h1')?.textContent === 'Packing list'"),
        s("MontyReallyDone", "__ask('put yoga in my calendar')", "=[...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent === 'Sure. What I did in this conversation: Made the page \u{201c}Packing list\u{201d}.' && ![...document.querySelectorAll('#monty .m-line')].some((l) => l.textContent.includes('have added'))"),
        s("MontyEvent", "__ask('dentist on friday at half past three')", "=(() => { const c = document.querySelector('#monty .m-does'); return c?.querySelectorAll('p')[1]?.textContent.endsWith(', 15:30') && c.querySelector('select')?.options.length > 0 && !c.querySelector('c-button button').disabled; })()"),
        // into a calendar made for it, which holds it on that day
        s("MontyEventDone", "(() => { const p = document.querySelector('#monty .m-does select'); p.value = 'new'; p.dispatchEvent(new Event('change', { bubbles: true })); __w.click('#monty .m-does c-button button', 'Make it'); })()", "=[...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent === 'Made the event \u{201c}Dentist\u{201d}.'"),
        s("MontyEventOpen", "__w.click('#monty .m-log c-button button', 'Open')", "=document.querySelector('.pmain')?.textContent.includes('15:30 Dentist')"),
        s("MontyEventNo", "__ask('dentist on friday at half past three'); setTimeout(() => { __w.click('#monty .m-does c-button button', 'Cancel'); import('./app.js').then(async ({ invoke }) => { const ask = (action) => invoke('pages', { action }); for (const n of (await ask({ do: 'open' })).tree.filter((n) => ['Packing list', 'Calendar'].includes(n.title))) await ask({ do: 'delete_page', page: n.id }); window.__gone = true; }); }, 1500)", "=window.__gone && [...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent === 'Okay, not doing that.' && !document.querySelector('#monty .m-does')"),
        s("MontyAwayUp", "__ask('how long does an egg take?')", "=[...document.querySelectorAll('#monty .m-line')].at(-1).textContent === 'Your plan is used up for now' && [...document.querySelectorAll('#monty c-button')].some((b) => b.textContent === 'Ask Qwen3.5 2B · this device')"),
        // a choice that can't be read: he asks, and nobody is asked for him
        s("MontyUnread", "import('./screens/ai/state.js').then((m) => m.ask({ do: 'set', monty: 'unread' })).then(() => __ask('how long does an egg take?'))", "=[...document.querySelectorAll('#monty .m-line')].at(-1).textContent === \"Your choice of who answers can't be read now. Pick one\" && document.querySelector('#monty .m-with').hidden && ['Ask claude-', 'Ask Qwen3.5 2B · this device'].every((t) => [...document.querySelectorAll('#monty c-button')].some((b) => b.textContent.startsWith(t)))"),
        s("MontyInstead", "__w.click('#monty c-button button', 'Ask Qwen3.5 2B · this device')", "=[...document.querySelectorAll('#monty .m-line')].at(-1)?.textContent.endsWith('when the water boils.')"),
        s("MontyHereClosed", "import('./screens/ai/state.js').then((m) => m.ask({ do: 'set', monty: null })); document.querySelector('#monty .m-head button[aria-label=Close]').click(); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('#monty .m-panel').hidden && document.querySelector('.ai-side')"),
        s("AiOff", "__w.click('.ai-side c-sidenav button', 'Settings'); setTimeout(() => document.querySelector('c-toggle button[aria-label=\"Use AI\"]').click(), 300)", "=document.querySelector('c-toggle button[aria-label=\"Use AI\"]')?.ariaChecked === 'false'"),
        s("AiOffHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('.ai-start h1')?.textContent === 'AI is off' && document.querySelector('.ai-start c-button button')?.textContent === 'Turn on AI'"),
        // and says what he needs when there is none
        s("MontyNone", "document.querySelector('#monty .m-btn').click(); setTimeout(() => __ask('hi'), 200)", "=document.querySelector('#monty .m-log c-button button')?.textContent === 'Choose a model'"),
        // the guide for a question, with no model to ask; pressed, it opens in Docs
        s("MontyGuide", "__ask('how do I share an album?')", "=[...document.querySelectorAll('#monty .m-log c-button button')].some((b) => b.textContent.trim() === 'Guide: Share an album')"),
        s("MontyGuideOpen", "[...document.querySelectorAll('#monty .m-log c-button button')].find((b) => b.textContent.trim() === 'Guide: Share an album').click()", "=document.querySelector('.doc-page h1')?.textContent === 'Share an album'"),
        // a tour of a page: a line, then the control it is about in a frame, to its end
        s("MontyTours", "__ask('show me around')", "=[...document.querySelectorAll('#monty .m-log c-button button')].filter((b) => b.textContent.trim().startsWith('Tour of ')).length >= 4"),
        s("MontyTour", "[...document.querySelectorAll('#monty .m-log c-button button')].find((b) => b.textContent.trim() === 'Tour of Files').click()", "=document.querySelector('#monty .m-tour p')?.textContent.startsWith('These are your files') && document.querySelector('.fs-list, .fs-grid, .fs-none') && !document.querySelector('#monty .m-ring')"),
        s("MontyTourShows", "document.querySelector('#monty .m-tour c-button button').click()", "=(() => { const r = document.querySelector('#monty .m-ring')?.getBoundingClientRect(), c = document.querySelector('[data-monty=\"files.search\"]')?.getBoundingClientRect(); return r && c && r.left <= c.left && r.right >= c.right && r.top <= c.top && r.bottom >= c.bottom; })()"),
        s("MontyTourEnd", "document.querySelector('#monty .m-tour c-button button').click(); setTimeout(() => document.querySelector('#monty .m-tour c-button button').click(), 700)", "=!document.querySelector('#monty .m-tour') && !document.querySelector('#monty .m-ring')"),
        // each control every tour offered here is about is on the page its script opened
        s("MontyToursAll", "window.__stops = null; (async () => { const at = (f) => import(new URL(f, location.href).href); const [t, p, k] = [await at('./monty/tours.js'), await at('./monty/places.js'), await at('./kit/monty.js')]; const { tours } = await window.__TAURI__.core.invoke('monty', { action: { do: 'open' } }); const all = t.runnable(tours, p.can(() => true)), missing = []; for (const tour of all) for (const s of t.stops(tour)) { if (s.place) { document.dispatchEvent(new CustomEvent('monty-go', { detail: { place: s.place, item: null } })); await new Promise((r) => setTimeout(r, 300)); } let c = null; for (let i = 0; s.control && !c && i < 40; i++) { c = k.findControl(document, s.control); if (!c?.getClientRects().length) { c = null; await new Promise((r) => setTimeout(r, 100)); } } if (s.control && !c) missing.push(tour.id + ' ' + s.control); } window.__stops = all.map((x) => x.id).join() + ' | ' + missing.join(); console.log(window.__stops); window.__TAURI__.core.invoke('set_setting', { name: 'walk-note', value: 'tours ' + window.__stops }); })()", "=window.__stops?.endsWith('| ') && window.__stops.split(',').length === 12"),
        s("MontyNoneClosed", "document.querySelector('#monty .m-head button[aria-label=Close]').click()", "=document.querySelector('#monty .m-panel').hidden"),
        s("GamesLibrary", "(() => { window.__g = -1; __w.click('c-header .home'); import('./screens/games/games.js').then((m) => m.warm()).then(() => { const ms = []; for (let i = 0; i < 3; i++) { if (i) __w.click('c-header .home'); const t = performance.now(); __w.click('.home-page .app', 'Games'); ms.push(performance.now() - t); } const d = Math.min(...ms); window.__note = `opened in ${ms.map(Math.round).join(', ')} ms`; const c = [...document.querySelectorAll('.ggrid .tile .cover')]; if (c.length > 100 && c.every((x) => x.dataset.name && getComputedStyle(x).backgroundColor !== 'rgba(0, 0, 0, 0)' && getComputedStyle(x, '::before').content.length > 2) && c.slice(0, 12).every((x) => x.querySelector('img.in')?.complete)) window.__g = d; }); })()", "=window.__g >= 0 && window.__g < 100 && document.querySelectorAll('.games-page .mine:not(.friends-servers) .servers .server').length === 2 && [...document.querySelectorAll('.games-page .mine:not(.friends-servers) .servers .cover')].every((c) => c.querySelector('img, .icon'))"),
        // the first opening of a session has the servers in place at once: nothing moves after
        s("GamesFirstOpening", "(() => { window.__first = null; __w.click('c-header .home'); import('./screens/games/games.js').then((m) => { m.forgetSession(); return m.warm(); }).then(() => { __w.click('.home-page .app', 'Games'); const top = () => document.querySelector('.ggrid li')?.getBoundingClientRect().top; const at = top(); const n = document.querySelectorAll('.mine:not(.friends-servers) .server').length; setTimeout(() => { window.__first = { n, moved: top() - at }; }, 1500); }); })()", "=(window.__note = JSON.stringify(window.__first ?? null)) && window.__first?.n === 2 && window.__first.moved === 0"),
        // covers come from the app (the walk's own, never Steam) and fade in over the
        // tiles; a game with no Steam id keeps its tile
        s("GamesCovers", "", "=(window.__note = JSON.stringify({ tiles: document.querySelectorAll('.ggrid li').length, shown: document.querySelectorAll('.ggrid .cover img.in').length, put: document.querySelectorAll('.ggrid .cover img').length, minecraft: [...document.querySelectorAll('.ggrid li')].find((l) => l.dataset.n === 'minecraft')?.querySelector('.cover')?.innerHTML, lazy: document.querySelectorAll('.ggrid img[loading]').length })) && document.querySelectorAll('.ggrid .cover img.in').length >= 5 && [...document.querySelectorAll('.ggrid li')].find((l) => l.dataset.n === 'minecraft')?.querySelector('.cover')?.dataset.name === 'Minecraft' && [...document.querySelectorAll('.ggrid li')].find((l) => l.dataset.n === 'minecraft').querySelector('img.in')?.getAttribute('src') === 'screens/games/art/minecraft.svg' && !document.querySelector('.ggrid img[loading]')"),
        // a window that draws no frames (hidden, or a busy machine) still gets
        // every cover, and one that failed to load is asked for again
        s("GamesCoversNoFrames", "(() => { window.__raf = window.requestAnimationFrame; __w.click('c-header .home'); setTimeout(() => { window.requestAnimationFrame = () => 0; __w.click('.home-page .app', 'Games'); }, 500); })()", "=(() => { const c = [...document.querySelectorAll('.ggrid .cover')]; const put = c.filter((x) => x.querySelector('img.in')).length; window.__note = `${put} of ${c.length} covers in`; return c.length > 100 && put === c.length && (window.__raf && (window.requestAnimationFrame = window.__raf), true); })()"),
        s("GamesCoverAgain", "(() => { const li = [...document.querySelectorAll('.ggrid li')].find((l) => l.dataset.n === 'minecraft'); window.__old = li.querySelector('img'); window.__old.dispatchEvent(new Event('error')); })()", "=(() => { const i = [...document.querySelectorAll('.ggrid li')].find((l) => l.dataset.n === 'minecraft')?.querySelector('img.in'); return !!i && i !== window.__old && !window.__old.isConnected; })()"),
        // a keystroke filters the grid within a frame
        s("GamesSearch", "(() => { const q = '.games-page .gsearch input'; const ms = []; for (let i = 0; i < 5; i++) { __w.type(q, ''); const t = performance.now(); __w.type(q, 'valh'); ms.push(performance.now() - t); } window.__s = Math.min(...ms); window.__note = `filtered in ${ms.map(Math.round).join(', ')} ms`; })()", "=window.__s < 16 && [...document.querySelectorAll('.ggrid li')].filter((l) => !l.hidden).length === 3"),
        // the whole library scrolled a frame at a time: no cover on screen is
        // ever still on its way, and the frames' times are noted
        s("GamesScroll", "(() => { const v = document.querySelector('#view'); window.__s = null; const gaps = []; let last = performance.now(), blank = 0, n = 0; const step = (t) => { gaps.push(t - last); last = t; blank += [...document.querySelectorAll('.ggrid .cover')].filter((c) => { const r = c.getBoundingClientRect(), i = c.querySelector('img'); return r.height > 0 && r.bottom > 0 && r.top < innerHeight && !(i?.complete && i.naturalWidth && getComputedStyle(i).opacity === '1'); }).length; v.scrollTop += 60; if (++n < 120) requestAnimationFrame(step); else { gaps.shift(); gaps.sort((a, b) => a - b); window.__s = { blank, median: gaps[gaps.length >> 1], p95: gaps[Math.floor(gaps.length * .95)] }; window.__note = `scroll: blank ${blank}, frame median ${window.__s.median.toFixed(1)} ms, p95 ${window.__s.p95.toFixed(1)} ms`; v.scrollTop = 0; } }; requestAnimationFrame(step); })()", "=window.__s && window.__s.blank === 0"),
        // a game's ribbon opens within 50 ms
        // the page's own work for the click: the best of five, which a machine
        // busy with something else does not stretch; the last one stays open
        s("GamesRibbon", "(() => { const ms = []; for (let i = 0; i < 5; i++) { if (i) __w.click('.ribbon .close'); const t = performance.now(); __w.click('.ggrid li:not([hidden]) .tile', 'Valheim'); ms.push(document.querySelector('.ribbon .open h2')?.textContent.startsWith('Valheim') ? performance.now() - t : -1); } window.__r = Math.min(...ms); window.__note = `ribbon in ${ms.map(Math.round).join(', ')} ms`; })()", "=window.__r >= 0 && window.__r < 50 && document.querySelector('.ribbon .fields input') && document.querySelector('.ribbon .cover.big')?.dataset.name.startsWith('Valheim') && document.querySelector('.ribbon .cover.big img') && document.querySelector('.ribbon .start') && document.querySelector('.games-page.veiled') && Math.abs(document.querySelector('.games-page .veil').getBoundingClientRect().top - document.querySelector('c-header').getBoundingClientRect().bottom) < 2 && getComputedStyle(document.querySelector('.ggrid li.soft')).filter.includes('blur') && ![...document.querySelectorAll('.ggrid li.soft')].some((li) => li.getBoundingClientRect().top >= innerHeight)"),
        // the ribbon as David keeps it: the window's width, 460 px high (400 in a narrow one), the
        // cover standing over it, Start at the far right
        s("GamesRibbonLook", "", "=(() => { const b = (q) => document.querySelector(q).getBoundingClientRect(); const r = b('.ribbon'), c = b('.ribbon .cover.big'), f = b('.ribbon .fields'), t = b('.ribbon .start'), wide = innerWidth > 1100; window.__note = JSON.stringify({ ribbon: [r.width, r.height], cover: [c.width, c.height] }); return Math.abs(r.width - document.querySelector('#view').clientWidth) < 2 && r.left === 0 && Math.abs(r.height - (wide ? 460 : 400)) < 1 && Math.abs(c.width - (wide ? 450 : 300)) < 1 && c.top < r.top - 50 && c.bottom > r.bottom + 50 && c.right < f.left && f.right < t.left && f.bottom <= r.bottom; })()"),
        // the line under the choice says what the one chosen means
        s("GamesWhere", "(() => { const c = document.querySelector('.ribbon .where'), l = () => document.querySelector('.ribbon .runs-on').textContent; const pick = (v) => { const i = c.querySelector('select'); i.value = v; i.dispatchEvent(new Event('change', { bubbles: true })); return l(); }; window.__on = [l(), pick('mine'), pick('any')]; })()", "=window.__on.join('|') === 'Your boxes first, then others|Only yours, up to a share of them|Your boxes first, then others' && !/chip-in|allowance/i.test(document.querySelector('.ribbon').textContent)"),
        s("GamesRibbonClosed", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=!document.querySelector('.ribbon') && !document.querySelector('.veil') && !document.querySelector('.games-page .soft')"),
        s("GamesMoreSettings", "__w.click('.ggrid li:not([hidden]) .tile', 'Valheim'); setTimeout(() => { __w.click('.ribbon summary'); setTimeout(() => { const f = document.querySelector('.ribbon .fields'); f.scrollTop = f.scrollHeight; }, 200); }, 200)", "=(() => { const f = document.querySelector('.ribbon .fields'); if (!f?.classList.contains('end') || getComputedStyle(f).maskImage !== 'none') return false; const last = [...f.querySelectorAll('[data-set]')].pop().getBoundingClientRect(); return last.bottom <= f.getBoundingClientRect().bottom; })()"),
        // every game's More settings: scrolled to its end, the last one is whole in view, no fade on it.
        // A quarter of the games a step, as each waits for drawn frames; the last step sees that none was left out
        s("GamesMoreEvery1", "__w.type('.games-page .gsearch input', ''); window.__more = { seen: new Set(), n: 0 }; window.__moreOf = async (part) => { window.__cut = null; const cut = []; let n = 0; const frame = () => new Promise((r) => { requestAnimationFrame(r); setTimeout(r, 100); }); for (const li of [...document.querySelectorAll('.ggrid li')].filter((_, i) => i % 4 === part)) { li.querySelector('.tile').click(); const d = document.querySelector('.ribbon details'); if (d) { n++; d.open = true; await frame(); const f = document.querySelector('.ribbon .fields'); f.scrollTop = f.scrollHeight; await frame(); await frame(); const all = [...f.querySelectorAll('c-field, c-select')].pop().getBoundingClientRect(), b = f.getBoundingClientRect(); if (all.bottom > b.bottom + 1 || getComputedStyle(f).maskImage !== 'none') cut.push(li.dataset.n); } document.querySelector('.ribbon .close').click(); window.__more.seen.add(li); } window.__more.n += n; window.__cut = { part, n, cut }; }; window.__moreOf(0)", "=(window.__note = JSON.stringify(window.__cut)) && window.__cut?.part === 0 && window.__cut.cut.length === 0"),
        s("GamesMoreEvery2", "window.__moreOf(1)", "=(window.__note = JSON.stringify(window.__cut)) && window.__cut?.part === 1 && window.__cut.cut.length === 0"),
        s("GamesMoreEvery3", "window.__moreOf(2)", "=(window.__note = JSON.stringify(window.__cut)) && window.__cut?.part === 2 && window.__cut.cut.length === 0"),
        s("GamesMoreEvery4", "window.__moreOf(3)", "=(window.__note = JSON.stringify([window.__cut, window.__more.n])) && window.__cut?.part === 3 && window.__cut.cut.length === 0 && window.__more.n > 50 && [...document.querySelectorAll('.ggrid li')].every((li) => window.__more.seen.has(li))"),
        s("GamesMoreClosed", "document.querySelector('.ggrid .tile').click(); window.__ribbon = Boolean(document.querySelector('.ribbon')); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=window.__ribbon && !document.querySelector('.ribbon')"),
        // opened from a library scrolled part way: the library stays there, what shows of it blurred,
        // and what is scrolled in under the open game too; closed, it is there still
        s("GamesRibbonScrolled", "(() => { __w.type('.games-page .gsearch input', ''); const v = document.querySelector('#view'); v.scrollTop = 900; window.__top = v.scrollTop; const li = [...document.querySelectorAll('.ggrid li')].find((l) => l.getBoundingClientRect().top > 100); li.querySelector('.tile').click(); window.__opened = v.scrollTop; })()", "=(() => { const v = document.querySelector('#view'); const on = [...document.querySelectorAll('.ggrid li')].filter((l) => { const r = l.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }); return window.__top > 500 && window.__opened === window.__top && v.scrollTop === window.__top && document.querySelector('.ribbon') && on.length > 5 && on.every((l) => getComputedStyle(l).filter.includes('blur')); })()"),
        s("GamesRibbonUnder", "document.querySelector('#view').scrollTop += 700", "=(() => { const on = [...document.querySelectorAll('.ggrid li')].filter((l) => { const r = l.getBoundingClientRect(); return r.bottom > 0 && r.top < innerHeight; }); return on.length > 5 && on.every((l) => l.classList.contains('soft')); })()"),
        s("GamesRibbonBack", "(() => { window.__top = document.querySelector('#view').scrollTop; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); })()", "=!document.querySelector('.ribbon') && !document.querySelector('.games-page .soft') && window.__top > 1000 && document.querySelector('#view').scrollTop === window.__top && document.activeElement?.classList.contains('tile')"),
        // no room: what the game needs and what is free, staying by the button
        s("GamesNoRoom", "__w.type('.games-page .gsearch input', 'satisfactory'); __w.click('.ggrid li:not([hidden]) .tile', 'Satisfactory'); setTimeout(() => __w.click('.ribbon .start button'), 100)", "=document.querySelector('.ribbon .refusal')?.textContent.startsWith('Satisfactory needs 12 GB of memory and 4 cores. The most free on one box is 3 GB of memory and 2 cores on your boxes, and 6 GB') && !document.querySelector('.ribbon .start button').disabled"),
        // and with a controller up to 0.48, which gives no numbers
        s("GamesNoRoomOld", "__w.world({ gamesOld: true }).then(() => __w.click('.ribbon .start button'))", "=document.querySelector('.ribbon .refusal')?.textContent === 'Satisfactory needs 12 GB of memory and 4 cores. The most one box offers you now is 7.7 GB of memory and 4 cores (home1).' && !document.querySelector('.ribbon .start button').disabled"),
        // no box has its games image made yet: that, and no word of room
        s("GamesGettingReady", "__w.world({ gamesOld: false, gamesNoImage: true }).then(() => __w.click('.ribbon .start button'))", "=document.querySelector('.ribbon .refusal')?.textContent === 'The boxes are still getting ready for games. Satisfactory can be started once one is.' && !document.querySelector('.ribbon .start button').disabled"),
        s("GamesStart", "__w.world({ gamesNoImage: false, gamesQuiet: true }).then(() => { __w.type('.games-page .gsearch input', 'terraria'); __w.click('.ggrid li:not([hidden]) .tile', 'Terraria'); setTimeout(() => __w.click('.ribbon .start button'), 100); })", "=/^terraria-[0-9a-f]{6}$/.test(document.querySelector('.server-page .spanel h2')?.textContent ?? '') && document.querySelector('.server-page .copy input').value === `${document.querySelector('.server-page .spanel h2').textContent}.david.internal:7777` && !document.querySelector('.server-page .gsection ul.plist li') && [...document.querySelectorAll('.server-page .gsection p')].some((p) => p.textContent === 'Only you, so far.' && !p.hidden) && ((i) => i.scrollWidth <= i.clientWidth)(document.querySelector('.server-page .copy input'))"),
        // a game whose server takes no mods: why, in one line
        s("GameModsWhy", "__w.click('.server-page c-tabs button', 'Mods')", "=(() => { const p = document.querySelector('.gsection .spec'); return p?.textContent === \"This game's server takes no mods. The plain Terraria server loads none. Make a Terraria: tModLoader or Terraria: TShock server for them.\" && (innerWidth < 1100 || p.getBoundingClientRect().height < 30) && !document.querySelector('.gsection input, .gsection button'); })()"),
        // running by the list asked for since, which has `quiet` too (GameNeverHeard)
        s("GamesRunning", "setTimeout(() => __w.click('.server-page .back button'), 1800)", "=[...document.querySelectorAll('.games-page .server')].some((c) => c.textContent.includes('terraria') && c.textContent.includes('running')) && [...document.querySelectorAll('.games-page .server')].some((c) => c.textContent.includes('quiet'))"),
        // a server's page from My servers within 100 ms, from what was read before
        s("GameServerPage", "(() => { window.__p = -1; const t = performance.now(); __w.click('.games-page .server', 'midgard'); if (document.querySelector('.server-page .spanel h2')?.textContent === 'midgard') window.__p = performance.now() - t; })()", "=window.__p >= 0 && window.__p < 100 && document.querySelector('.server-page c-tabs') && getComputedStyle(document.querySelector('.server-page c-tabs button')).backgroundColor === 'rgba(0, 0, 0, 0)' && getComputedStyle(document.querySelector('.server-page .back')).backgroundColor !== getComputedStyle(document.querySelector('c-header')).backgroundColor"),
        // friends (sam and cleo, as Friends' steps left them), then who was met on
        // other servers; a member met nowhere (kim) is not named, and an invited one is offered no more
        still("GameOffers", "document.querySelector('.addmember').scrollIntoView({ block: 'center' })", "=[...document.querySelectorAll('.addmember .people-offers .pname')].map((n) => n.textContent).join() === 'cleo,sam' && !document.querySelector('.server-page').textContent.includes('kim')", "brought into view"),
        s("GameMember", "__w.click('.addmember .people-offers button', 'cleo'); __w.click('.addmember button', 'Invite')", "=[...document.querySelectorAll('.gsection .plist li')].some((li) => li.textContent.startsWith('cleo')) && ![...document.querySelectorAll('.addmember .pname')].some((o) => o.textContent === 'cleo')"),
        // shown to friends only when chosen, for this server
        s("GameShowFriends", "window.__was = document.querySelector('.show-friends c-toggle button')?.ariaChecked; document.querySelector('.show-friends c-toggle button').click()", "=window.__was === 'false' && document.querySelector('.show-friends c-toggle button')?.ariaChecked === 'true' && !document.querySelector('.c-toast.error')"),
        s("GameShowFriendsKept", "__w.click('.server-page c-tabs button', 'Mods'); setTimeout(() => __w.click('.server-page c-tabs button', 'Players'), 200)", "=document.querySelector('.show-friends c-toggle button')?.ariaChecked === 'true'"),
        s("GameShowFriendsOff", "document.querySelector('.show-friends c-toggle button').click()", "=document.querySelector('.show-friends c-toggle button')?.ariaChecked === 'false'"),
        // the tab drawn anew while the link is on its way: it shows all the same
        s("GameInvite", "__w.click('.server-page .gsection button', 'Invite a guest'); __w.click('.server-page c-tabs button', 'Settings'); __w.click('.server-page c-tabs button', 'Players')", "=document.querySelector('.invite-link .copy input')?.value.startsWith('https://commonty.org/guest#') && [...document.querySelectorAll('.gsection .plist .kind')].some((k) => k.textContent === 'guest')"),
        s("GameConsole", "__w.click('.server-page c-tabs button', 'Console'); setTimeout(() => { __w.type('.cmdline input', 'save'); document.querySelector('.cmdline input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); }, 300)", "=document.querySelector('.gsection .c-term')?.textContent.includes('Game server connected') && document.querySelector('.gsection .c-term').textContent.includes('> save')"),
        // one screen: the command line inside it, with no field drawn around it, ready to type in
        // from a click anywhere or a letter; a click with text marked to copy leaves it marked
        s("GameConsoleTerminal", "(() => { const q = (x) => document.querySelector('.gsection .term ' + x), typed = () => document.activeElement === q('.cmdline input'), blur = () => document.activeElement.blur(), key = (k, more) => q('.c-term textarea').dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); blur(); q('.c-term .view').click(); window.__typed = typed(); key('a', { ctrlKey: true }); blur(); q('.c-term .view').click(); window.__left = !typed(); key('b'); window.__letter = typed(); })()", "=(() => { const t = document.querySelector('.gsection .term'), i = t?.querySelector('.cmdline input'), c = i && getComputedStyle(i), l = t?.querySelector('.c-term'), b = (n) => n.getBoundingClientRect(); return window.__typed && window.__left && window.__letter && c.borderTopWidth === '0px' && c.backgroundColor === 'rgba(0, 0, 0, 0)' && c.color === getComputedStyle(t).color && c.fontFamily === getComputedStyle(l).fontFamily && c.fontSize === getComputedStyle(l).fontSize && c.fontWeight === getComputedStyle(l).fontWeight && Math.abs(b(t.querySelector('.cmdline')).left + 10 - b(l.querySelector('.line')).left) < 1 && b(i).top >= b(l).bottom - 1 && b(i).bottom <= b(t).bottom; })()"),
        // a terminal: black, its text to mark, nothing left waited for, and Up brings back what was typed
        s("GameConsoleHistory", "document.querySelector('.cmdline input').dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true })); document.querySelector('.gsection .c-term textarea').dispatchEvent(new KeyboardEvent('keydown', { key: 'a', ctrlKey: true, bubbles: true, cancelable: true }))", "=(() => { const l = document.querySelector('.gsection .c-term'), marked = [...l.querySelectorAll('.line span')].filter((e) => getComputedStyle(e).backgroundColor === 'rgb(47, 90, 138)').map((e) => e.textContent).join(' '); return document.querySelector('.cmdline input').value === 'save' && getComputedStyle(l.parentElement.parentElement).backgroundColor === 'rgb(16, 18, 20)' && marked.includes('Game server connected') && marked.includes('> save') && l.querySelector('textarea').readOnly && l.closest('.term').querySelector('.term-note').hidden; })()"),
        s("GameMods", "__w.click('.server-page c-tabs button', 'Mods'); setTimeout(() => { __w.type('.gsection input[type=search]', 'bepinex'); document.querySelector('.gsection input[type=search]').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); setTimeout(() => __w.click('.gsection .plist button', 'Add'), 400); }, 300)", "=[...document.querySelectorAll('.gsection .plist li span:first-child')].some((n) => n.textContent.includes('BepInExPack_Valheim')) && [...document.querySelectorAll('.gsection button')].filter((b) => b.textContent === 'Turn off').length === 2"),
        // a code for the players' mod manager, and what it can't bring named; a changed mod takes it away
        s("GamePackCode", "__w.click('.pack-code button', 'Make a pack code')", "=document.querySelector('.pack-code input')?.value === '0190a1b2-0000-7000-8000-000000000001' && document.querySelector('.pack-code').textContent.includes('Not in the code: Jotunn.dll.')"),
        s("GamePackCodeOld", "__w.click('.gsection .plist button', 'Turn off')", "=[...document.querySelectorAll('.pack-code button')].some((b) => b.textContent === 'Make a pack code') && !document.querySelector('.pack-code input')"),
        s("GameModsOnAgain", "__w.click('.gsection .plist button', 'Turn on')", "=[...document.querySelectorAll('.gsection button')].filter((b) => b.textContent === 'Turn off').length === 2"),
        // its planned stops, once its box knows of such; what is next is said by its name
        s("GameSchedule", "__w.world({ gamesPlan: true }).then(() => { const go = () => { const t = [...document.querySelectorAll('.server-page c-tabs button')].find((b) => b.textContent === 'Schedule'); if (!t) return setTimeout(go, 200); t.click(); const add = () => { if (!document.querySelector('.schedule .restarts')) return setTimeout(add, 200); __w.type('.schedule .restarts input', '5'); __w.click('.schedule .restarts button', 'Add restart'); }; add(); }; go(); })", "=document.querySelector('.schedule .plist li')?.innerText.replace(/\\s+/g, ' ').startsWith('Every day 05:00') && document.querySelector('.spanel .planned')?.textContent.startsWith('Restarts ')"),
        s("GameDowntime", "{ const d = document.querySelector('.schedule .down'), [a, b] = d.querySelectorAll('select'), f = [...d.querySelectorAll('input')]; a.selectedIndex = 1; a.dispatchEvent(new Event('change', { bubbles: true })); ['14:00', '18:00', 'New map'].forEach((v, i) => { f[i].value = v; }); window.__until = b.selectedIndex; __w.click('.schedule .down button', 'Add downtime'); }", "=window.__until === 1 && document.querySelectorAll('.schedule .plist').length === 2 && document.querySelectorAll('.schedule .plist')[1].textContent.includes('New map') && /^Down from .* until .*: New map$/.test(document.querySelector('.spanel .planned')?.textContent ?? '')"),
        s("GameScheduleGone", "__w.click('.schedule .plist button', 'Remove'); setTimeout(() => __w.click('.schedule .plist button', 'Remove'), 600)", "=!document.querySelector('.schedule .plist') && !document.querySelector('.spanel .planned')"),
        // the owner's size, changed from its settings
        s("GameSize", "__w.click('.server-page c-tabs button', 'Settings'); setTimeout(() => { document.querySelector('.size-form select[aria-label=Memory]').value = '6144'; __w.click('.size-form button', 'Resize and restart'); }, 300)", "=document.querySelector('.size-form select[aria-label=Memory]')?.selectedOptions[0]?.text === '6 GB'"),
        s("GameSizeForm", "document.querySelector('.size-form').scrollIntoView({ block: 'center' })", "=document.querySelector('.size-form').getBoundingClientRect().bottom <= innerHeight"),
        // the kept worlds, newest first, and a deleted server's beside them
        s("GameWorlds", "__w.click('.server-page c-tabs button', 'Worlds')", "=document.querySelectorAll('.gsection ul.plist')[0]?.children.length === 2 && [...document.querySelectorAll('.gsection h3')].some((h) => h.textContent === 'From oldworld, deleted') && [...document.querySelectorAll('.gsection button')].some((b) => b.textContent === 'Back up now')"),
        // the game does not say it saved: nothing ends until the person says so
        // a box that stops answering is said once, over every tab, and what is
        // known without it stays
        s("GameBoxSilent", "__w.world({ gamesMute: true }).then(() => __w.click('.server-page c-tabs button', 'Players'))", "=!document.querySelector('.unheard').hidden && (document.querySelector('.games-page').innerText.match(/did not answer|has not answered|not known/gi) ?? []).length === 1 && !!document.querySelector('.addmember')"),
        s("GameBoxSilentWorlds", "__w.click('.server-page c-tabs button', 'Worlds')", "=(document.querySelector('.games-page').innerText.match(/did not answer|has not answered|not known/gi) ?? []).length === 1 && document.querySelectorAll('.gsection ul.plist')[0]?.children.length >= 2"),
        s("GameBoxBack", "__w.world({ gamesMute: false }).then(() => __w.click('.unheard button', 'Try again'))", "=document.querySelector('.unheard').hidden"),
        // a box never heard from: every tab has what is known without it, and Settings shows
        // no form until it has the server's own, which it then draws by itself
        s("GameNeverHeard", "__w.click('.server-page .back button'); (() => { const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('quiet')); if (!c) return setTimeout(go, 200); c.click(); const look = () => { if (document.querySelector('.unheard')?.hidden !== false) return setTimeout(look, 200); window.__tabs = [...document.querySelectorAll('.server-page c-tabs button')].map((b) => { b.click(); const s = document.querySelector('.server-page .gsection'); return [b.textContent, s.querySelectorAll('button, input, select, pre').length, s.querySelectorAll('[data-set]').length, /not known/i.test(document.querySelector('.server-page').innerText)]; }); __w.click('.server-page c-tabs button', 'Settings'); }; look(); }; go(); })()", "=(window.__note = JSON.stringify(window.__tabs ?? document.querySelector('.games-page')?.innerText.slice(0, 600) ?? location.href)) && window.__tabs?.length === 6 && window.__tabs.every(([t, n, set, odd]) => (n > 0 || t === 'Chip in') && set === 0 && !odd) && !!document.querySelector('.size-form') && !!document.querySelector('[data-waits]') && document.querySelector('.unheard p').textContent === 'Its box does not have this server.'"),
        s("GameHeardAtLast", "__w.world({ gamesQuiet: false }).then(() => __w.click('.unheard button', 'Try again'))", "=document.querySelector('.unheard').hidden && document.querySelector('.gsection [data-set=SERVER_NAME]')?.value === 'Quiet hall'"),
        s("GameUncounted", "(() => { window.__said = document.querySelector('.gsection .uncounted')?.textContent; __w.click('.server-page c-tabs button', 'Players'); })()", "=window.__said?.includes('does not stop by itself') && !/who is on|on now/i.test(document.querySelector('.gsection').innerText) && ![...document.querySelectorAll('.gsection h3')].some((h) => !h.textContent)"),
        // no tab says that something is not known: with an answer, without one, and of a game that does not say who plays
        s("GameTabsSay", "window.__odd = [...document.querySelectorAll('.server-page c-tabs button')].map((b) => { b.click(); return /not known/i.test(document.querySelector('.server-page').innerText) ? b.textContent : ''; }).join(''); __w.click('.server-page c-tabs button', 'Players')", "=window.__odd === '' && document.querySelectorAll('.server-page c-tabs button').length === 6"),
        s("GameHeardLeft", "__w.click('.server-page .back button'); setTimeout(() => __w.click('.games-page .server', 'midgard'), 300)", "=document.querySelector('.server-page .spanel h2')?.textContent === 'midgard' && !!document.querySelector('.server-page c-tabs')"),
        s("GameUnsaved", "__w.world({ gamesSilent: true }).then(() => __w.click('.server-page .spanel button', 'Stop'))", "=document.querySelector('.server-page .ending b')?.textContent === 'The game has not confirmed that it saved.' && [...document.querySelectorAll('.ending button')].map((b) => b.textContent).join() === 'Stop anyway,Keep it running' && document.querySelector('.server-page .state-word')?.textContent === 'running'"),
        s("GameKeptOn", "__w.click('.ending button', 'Keep it running')", "=!document.querySelector('.ending') && [...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Stop')"),
        s("GameDeleteUnsaved", "__w.click('.server-page .spanel button', 'Delete'); setTimeout(() => __w.click('.server-page .spanel button', 'Delete it'), 100)", "=document.querySelector('.ending .spec')?.textContent.includes('the last kept world is what stays') && [...document.querySelectorAll('.ending button')].map((b) => b.textContent).join() === 'Delete anyway,Keep it running'"),
        // a game still saving is waited for, or let go of: an answer that comes then ends nothing
        // (pressed once the app waits: the two asks run beside each other)
        s("GameSaving", "__w.click('.ending button', 'Keep it running'); __w.world({ gamesSilent: false, gamesSlow: true }).then(() => { __w.click('.server-page .spanel button', 'Stop'); window.__saving = document.querySelector('.ending')?.textContent; setTimeout(() => __w.click('.ending button', \"Don't wait\"), 300); })", "=window.__saving?.startsWith('Saving the world…') && document.querySelector('.ending b')"),
        s("GameLetGo", "__w.click('.ending button', 'Keep it running'); window.__kept = 0; setTimeout(() => { window.__kept = 1; }, 2500)", "=window.__kept && !document.querySelector('.ending') && document.querySelector('.server-page .state-word')?.textContent === 'running'"),
        // a game that gave up: why, and Start brings it up again
        s("GameFailed", "__w.world({ gamesSlow: false, gamesFailed: true })", "=document.querySelector('.server-page .state-word')?.textContent === 'failed' && document.querySelector('.server-page .spanel').textContent.includes('What went wrong: the game exited') && [...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Start')"),
        s("GameFailedStarted", "__w.click('.server-page .spanel button', 'Start')", "=document.querySelector('.server-page .state-word')?.textContent === 'running' && !document.querySelector('.server-page .spanel').textContent.includes('What went wrong')"),
        s("GameStopped", "__w.world({ gamesSlow: false }).then(() => __w.click('.server-page .spanel button', 'Stop'))", "=!document.querySelector('.ending') && document.querySelector('.server-page .state-word')?.textContent === 'stopped' && [...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Start')"),
        // deleted, then left: it is listed under Trash, and comes back from there
        s("GameDeleted", "__w.click('.server-page .spanel button', 'Delete'); setTimeout(() => { __w.click('.server-page .spanel button', 'Delete it'); const back = () => (document.querySelector('.server-page .state-word')?.textContent === 'deleted' ? __w.click('.server-page .back button') : setTimeout(back, 100)); back(); }, 100)", "=document.querySelector('.games-page .trash summary')?.textContent === 'Trash1' && ![...document.querySelectorAll('.games-page .server')].some((c) => c.textContent.includes('midgard'))"),
        s("GameTrash", "document.querySelector('.games-page .trash summary').click()", "=(() => { const r = document.querySelector('.games-page .trash[open] c-row'); return r?.textContent.includes('midgard') && ['Restore', 'Delete forever'].every((t) => [...r.querySelectorAll('button')].some((b) => b.textContent === t)) && r.getBoundingClientRect().height > 0; })()"),
        s("GameRestored", "__w.click('.games-page .trash c-row button', 'Restore'); (() => { const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('midgard')); if (c) c.click(); else setTimeout(go, 100); }; go(); })()", "=document.querySelector('.server-page .spanel h2')?.textContent === 'midgard' && document.querySelector('.server-page .state-word')?.textContent === 'running'"),
        // Satisfactory's mods from ficsit.app: one brings its loader, and players are told what they need
        s("GameFactory", "{ __w.click('.server-page .back button'); const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('plant')); if (!c) return setTimeout(go, 200); c.click(); setTimeout(() => __w.click('.server-page c-tabs button', 'Mods'), 400); }; setTimeout(go, 200); }", "=document.querySelector('.server-page .spanel h2')?.textContent === 'plant' && !!document.querySelector('.gsection c-search input') && !document.querySelector('.gsection').textContent.includes('Everyone who plays')"),
        s("GameFactoryMods", "__w.type('.gsection c-search input', 'smart'); document.querySelector('.gsection c-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); setTimeout(() => { [...document.querySelectorAll('.gsection .plist li')].find((l) => l.textContent.includes('Smart!'))?.querySelector('button').click(); }, 500)", "=['SML 3.12.1', 'SmartFoundations 35.1.8'].every((n) => [...document.querySelectorAll('.gsection .plist li span:first-child')].some((x) => x.textContent === n)) && [...document.querySelectorAll('.gsection .plist button')].filter((b) => b.textContent === 'Its page').length === 2 && document.querySelector('.gsection').textContent.includes('Everyone who plays needs these mods on their own computer too, at the same versions. Satisfactory Mod Manager puts them in.') && !document.querySelector('.gsection .restart').hidden"),
        // a game with no place to search: a mod dropped on the window, and the order they load in
        s("GameModFiles", "{ __w.click('.server-page .back button'); const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('exiles')); if (!c) return setTimeout(go, 200); c.click(); setTimeout(() => __w.click('.server-page c-tabs button', 'Mods'), 400); }; setTimeout(go, 200); }", "=document.querySelector('.server-page .spanel h2')?.textContent === 'exiles' && document.querySelector('.mod-drop')?.textContent.includes(\"Drop a mod's file here\") && !document.querySelector('.gsection c-search') && document.querySelectorAll('.gsection ul.plist:last-of-type li').length === 1"),
        s("GameModDropped", "__w.world({ gamesDrop: 'Hosav.pak' }).then(() => window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' })))", "=[...document.querySelectorAll('.gsection ul.plist:last-of-type li > span:first-child')].map((x) => x.textContent).join() === 'Pippi.pak,Hosav.pak' && !document.querySelector('.gsection .restart').hidden"),
        s("GameModOrder", "__w.click('.gsection button', 'Earlier')", "=[...document.querySelectorAll('.gsection ul.plist:last-of-type li > span:first-child')].map((x) => x.textContent).join() === 'Hosav.pak,Pippi.pak'"),
        // a game whose server fetches its mods itself: one by its page's address, and what is in it
        // one made by an older box release, whose box has no newer system: one line, nothing to press
        s("GameModsNewServer", "{ __w.click('.server-page .back button'); const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('county')); if (!c) return setTimeout(go, 200); c.click(); setTimeout(() => __w.click('.server-page c-tabs button', 'Mods'), 400); }; setTimeout(go, 200); }", "=document.querySelector('.server-page .spanel h2')?.textContent === 'county' && document.querySelector('.gsection')?.textContent === 'This server was made before mods for this game. They come with a new server, once its box is up to date.' && !document.querySelector('.gsection input, .gsection button')"),
        // its last backup is more than storage takes from a box: said, and it stays on the server
        s("GameBackupTooLarge", "__w.click('.server-page c-tabs button', 'Worlds')", "=/The last backup is .* GB, too large to keep in your storage: at most 2 GB fits\\. It is on the server only\\./.test(document.querySelector('.gsection')?.textContent ?? '')"),
        // a server made by an older box release: a rebuild brings mods, and is asked for here
        s("GameModsOlder", "{ __w.click('.server-page .back button'); const go = () => { const c = [...document.querySelectorAll('.games-page .server')].find((x) => x.textContent.includes('knox')); if (!c) return setTimeout(go, 200); c.click(); setTimeout(() => __w.click('.server-page c-tabs button', 'Mods'), 400); }; setTimeout(go, 200); }", "=document.querySelector('.server-page .spanel h2')?.textContent === 'knox' && document.querySelector('.gsection')?.textContent.includes('A rebuild brings mods to this server. Its world, settings and backups stay.') && [...document.querySelectorAll('.gsection button')].some((b) => b.textContent === 'Rebuild') && !document.querySelector('.gsection input')"),
        s("GameModIds", "__w.click('.gsection button', 'Rebuild')", "=document.querySelector('.server-page .spanel h2')?.textContent === 'knox' && !!document.querySelector(\".gsection input[placeholder=\\\"A mod's Steam Workshop address or id\\\"]\") && !document.querySelector('.mod-drop, .gsection c-search')"),
        s("GameModIdAdded", "__w.type('.gsection input', 'https://steamcommunity.com/sharedfiles/filedetails/?id=2392709985'); __w.click('.gsection button', 'Add'); setTimeout(() => document.querySelector('.gsection')?.scrollIntoView({ block: 'start' }), 1200)", "=document.querySelector('.gsection .plist li > span:first-child')?.textContent === 'Better Towing' && document.querySelectorAll('.gsection .parts li').length === 2 && document.querySelector('.gsection input').value === '' && !document.querySelector('.gsection .restart').hidden"),
        s("GameModPartOff", "__w.click('.gsection .parts li:last-child button', 'Turn off')", "=document.querySelector('.gsection .parts li:last-child button')?.textContent === 'Turn on' && document.querySelector('.gsection .parts li button')?.textContent === 'Turn off'"),
        // the running game has it only after a restart, which is said, and asked for here
        s("GameModIdRestart", "window.__restart = document.querySelector('.gsection .restart').textContent; __w.click('.gsection .restart button', 'Restart')", "=window.__restart.startsWith('Restart the server to use the change: it fetches new mods as it starts.') && document.querySelector('.gsection .restart').hidden && document.querySelector('.server-page .state-word')?.textContent === 'running' && document.querySelector('.gsection .plist li > span:first-child')?.textContent === 'Better Towing'"),
        // a wrong paste says what is wanted and changes nothing
        s("GameModIdWrong", "__w.type('.gsection input', 'https://example.org/mod'); __w.click('.gsection button', 'Add')", "=document.body.textContent.includes('not the address of a Steam Workshop page') && document.querySelectorAll('.gsection .plist:not(.parts) > li').length === 1 && document.querySelector('.gsection .restart').hidden"),
        s("GameModIdRemoved", "__w.type('.gsection input', ''); __w.click('.gsection .plist:not(.parts) > li > button, .gsection .plist:not(.parts) > li > c-button button', 'Remove')", "=!document.querySelector('.gsection .plist li') && !document.querySelector('.gsection .restart').hidden"),
        // off, it takes no change, and says when it does
        s("GameModsOff", "__w.click('.server-page .spanel button', 'Stop')", "=document.querySelector('.server-page .state-word')?.textContent === 'stopped' && document.querySelector('.gsection').textContent.includes('Mods can be changed while the server is up.') && !document.querySelector('.gsection input') && !document.querySelector('.gsection .restart')"),
        // a friend's server: its name and game, and Join
        s("GameFriends", "__w.click('.server-page .back button')", "=[...document.querySelectorAll('.friends-servers .server')].length === 2 && document.querySelector('.friends-servers .server .who').textContent.includes(\"ann's\") && [...document.querySelectorAll('.friends-servers .server')].every((c) => c.scrollWidth <= c.clientWidth)"),
        // before any friend shows one, the way to add a friend is there
        s("GameFriendsNone", "__w.world({ friendsShow: false }).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Games'), 300); })", "=document.querySelector('.friends-servers .none')?.textContent === 'Your friends show no server to join now. To show them yours, open it and turn on Show to friends.' && document.querySelector('.friends-servers .fhead c-button').getBoundingClientRect().height > 0"),
        // a window of 360: two games beside each other, not one as wide as it
        s("GamesNarrow", "(() => { const g = document.querySelector('.ggrid'); g.style.width = '312px'; window.__across = getComputedStyle(g).gridTemplateColumns.split(' ').length; g.style.width = ''; })()", "=window.__across === 2"),
        s("GameFriendsGo", "__w.click('.friends-servers .fhead c-button button', 'Friends')", ".friends #friend-name"),
        // ready to type in at once; a friend let in to one's own server, from their row
        s("FriendsReady", "", "=document.activeElement?.closest('c-field')?.id === 'friend-name'"),
        // she is on midgard already, and not yet on another
        s("FriendsInvite", "__w.click('.friends [data-person^=cc] c-button button', 'Invite to play')", "=(() => { const all = [...document.querySelectorAll('.c-popup .invite-to c-row')]; const m = all.find((r) => r.textContent.includes('midgard')); return m?.textContent.includes('Invited') && !m.querySelector('.act') && all.some((r) => r.querySelector('.act')?.textContent === 'Invite'); })()"),
        s("FriendsInvited", "[...document.querySelectorAll('.c-popup .invite-to c-row')].find((r) => r.querySelector('.act')).querySelector('.act').click()", "=(() => { const all = [...document.querySelectorAll('.c-popup .invite-to c-row')]; return all.length > 1 && all.filter((r) => r.textContent.includes('Invited')).length === 2; })()"),
        s("FriendsInvitedClosed", "__w.click('.c-popup-x')", "=!document.querySelector('.c-popup')"),
        s("GameFriendsBack", "__w.world({ friendsShow: true }).then(() => { __w.click('.friends [data-person^=cc] c-button button', 'Game server'); })", ".friends-servers .server"),
        s("GameFriendsJoin", "__w.click('.friends-servers .server c-button button', 'Join')", "=document.querySelector('.friends-servers .server .state-word')?.textContent === 'Asked to join' && document.querySelector('.friends-servers .server .who').textContent.endsWith('Opens once their device is on') && document.querySelectorAll('.friends-servers .servers c-button').length === 1"),
        // blocked, sam's server is off the list and the seven others stay; unblocked, it is back
        s("GamesBlocked", "window.__TAURI__.core.invoke('people', { action: { do: 'block', person: '02'.repeat(32) } })", "=!document.querySelector('.games-page .mine:not(.friends-servers)').textContent.includes('craft') && document.querySelectorAll('.games-page .mine:not(.friends-servers) .server').length === 7"),
        s("GamesUnblocked", "window.__TAURI__.core.invoke('people', { action: { do: 'unblock', person: '02'.repeat(32) } })", "=document.querySelector('.games-page .mine:not(.friends-servers)').textContent.includes('craft')"),
        // somebody who is no friend invites: asked about first, and then it is among one's own
        s("GameOffer", "window.__offers = document.querySelector('.games-page .offers'); window.__offers.scrollIntoView(); window.__seen = 1", "=window.__seen === 1 && window.__offers.querySelector('c-row')?.textContent.includes('kim invited you') && !document.querySelector('.games-page .mine:not(.friends-servers)').textContent.includes('harbor')"),
        s("GameOfferJoin", "__w.click('.games-page .offers .act', 'Join')", "=document.querySelector('.server-page .spanel h2')?.textContent === 'harbor'"),
        s("GameOfferJoined", "__w.click('.server-page .back button')", "=document.querySelector('.games-page .offers')?.hidden && document.querySelector('.games-page .mine:not(.friends-servers)').textContent.includes('harbor')"),
        s("GameInvited", "__w.click('.games-page .server', 'craft')", "=document.querySelector('.server-page .spanel h2')?.textContent === 'craft' && document.querySelector('.server-page .spanel .desc')?.textContent.includes(\"sam's\") && ![...document.querySelectorAll('.server-page c-tabs button')].some((b) => b.textContent === 'Console' || b.textContent === 'Worlds') && !document.querySelector('.gsection button')?.textContent.includes('Invite')"),
        // a member invited chips in, and takes it back
        s("GameChipIn", "__w.click('.server-page c-tabs button', 'Chip in'); setTimeout(() => __w.click('.gsection button', 'Chip in'), 300)", "=[...document.querySelectorAll('.gsection button')].some((b) => b.textContent === 'Take back mine')"),
        // a server its owner stopped is no player's to wake: who can start it is said; an asleep one is
        s("GameMemberStopped", "__w.world({ gamesOff: true }).then(() => setTimeout(() => { window.__off = 1; }, 6000))", "=window.__off === 1 && document.querySelector('.server-page .stopped')?.textContent === 'Stopped. Only sam can start it.' && ![...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Join')"),
        s("GameMemberAsleep", "__w.world({ gamesAsleep: true })", "=!document.querySelector('.server-page .stopped') && [...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Join')"),
        s("GuestStopped", "__w.world({ gamesOff: true }).then(() => import('./app.js').then((m) => m.go('guestServer', { thing: 'game:craft' })))", "=document.querySelector('.server-page .stopped')?.textContent === 'Stopped. Only sam can start it.' && ![...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Join')"),
        s("GuestRunning", "__w.world({ gamesOff: false }).then(() => import('./app.js').then((m) => m.go('guestServer', { thing: 'game:craft' })))", "=document.querySelector('.server-page .state-word')?.textContent === 'running' && [...document.querySelectorAll('.server-page .spanel button')].some((b) => b.textContent === 'Join')"),
        // a manager's page: nothing that is the owner's, and with the server turned off nothing its box refuses
        s("GameManager", "__w.world({ gamesManager: true }).then(() => { __w.click('.server-page .back button'); setTimeout(() => __w.click('.games-page .server', 'craft'), 300); setTimeout(() => { const all = {}; for (const b of [...document.querySelectorAll('.server-page c-tabs button')]) { b.click(); all[b.textContent] = [...document.querySelectorAll('.server-page .gsection button, .server-page .spanel button')].map((x) => x.textContent); } window.__all = all; __w.click('.server-page c-tabs button', 'Players'); }, 2500); })", "=(window.__note = JSON.stringify(window.__all ?? null)) && window.__all && ['Settings', 'Console', 'Worlds'].every((t) => t in window.__all) && window.__all.Players.includes('Stop') && window.__all.Worlds.includes('Back up now') && !Object.values(window.__all).flat().some((t) => /^(Invite|Invite a guest|Make manager|Make member|Delete|Resize.*|Upload a world)$/.test(t))"),
        s("GameManagerOff", "window.__all = null; __w.world({ gamesOff: true }).then(() => setTimeout(() => { const all = {}; for (const b of [...document.querySelectorAll('.server-page c-tabs button')]) { b.click(); all[b.textContent] = [...document.querySelectorAll('.server-page .gsection button, .server-page .spanel button')].map((x) => x.textContent); } window.__all = all; __w.click('.server-page c-tabs button', 'Mods'); }, 6000))", "=(window.__note = JSON.stringify(window.__all ?? null)) && window.__all && !Object.values(window.__all).flat().some((t) => /^(Start|Stop|Restart|Back up now|Roll back to this|Invite.*|Turn off|Turn on|Add)$/.test(t))"),
        s("GameManagerDone", "__w.world({ gamesManager: false, gamesOff: false }).then(() => { window.__managerDone = true; })", "=window.__managerDone"),
        // a guest has Games and no Settings: joining through the system is there
        s("GuestGames", "__w.world({ guest: true }).then(() => import('./app.js')).then((m) => m.refresh().then(() => m.go('settings')).then(() => { window.__noSettings = !document.querySelector('.settings'); return m.go('games'); }))", "=window.__noSettings && !!document.querySelector('.games-page form.row') && !document.querySelector('.ggrid') && document.querySelector('.network-tab c-row')?.textContent.includes('Off:')"),
        s("GuestServer", "__w.click('.games-page .server', 'craft')", "=document.querySelector('.server-page .copy input')?.value === 'craft.sam.internal' && [...document.querySelectorAll('.server-page .network-tab button')].some((b) => b.textContent === 'Turn on')"),
        s("GuestNetworkOn", "__w.click('.server-page .network-tab button', 'Turn on'); setTimeout(() => __w.click('.server-page .network-tab c-button button', 'Allow'), 100)", "=document.querySelector('.server-page .network-tab c-row')?.textContent.includes('On:')"),
        s("GuestGone", "__w.world({ guest: false }).then(() => import('./app.js')).then((m) => m.refresh().then(() => m.go('games')))", "=!!document.querySelector('.ggrid')"),
        // Projects (docs/design/projects.md, Screens), on the real core with a
        // made-up world: My issues, a team's list grouped by status, the filter
        // language, keys on a picked issue painted in the same frame, the board
        // drawn again from what the page holds, an issue with its fields bar and
        // thread, triage, a new issue numbered from the device's block, the
        // roadmap and a project page
        s("ProjectsMine", "import('./app.js').then((m) => m.go('projects'))", "=document.querySelector('.pj-page .pj-title')?.textContent === 'My issues' && document.querySelectorAll('.pj-page .pj-row').length > 40 && [...document.querySelectorAll('.pj-team')].map((t) => t.textContent).join() === 'Eng,Home'"),
        s("ProjectsTeam", "__w.click('.pj-nav-item', 'Issues')", "=document.querySelector('.pj-title')?.textContent === 'Eng · Issues' && document.querySelectorAll('.pj-row').length > 150 && [...document.querySelectorAll('.pj-group .name')].map((g) => g.textContent).join() === 'Backlog,Todo,In progress,In review,Done,Cancelled'"),
        s("ProjectsFilter", "__w.filter('label:bug priority:urgent -assignee:none')", "=(() => { const r = [...document.querySelectorAll('.pj-row')]; return r.length > 3 && r.length < 40 && r.every((x) => x.querySelector('.prio .p1') && x.querySelector('.labels') && x.querySelector('.labels').ariaLabel.includes('Bug') && x.querySelector('.pj-avatar')); })()"),
        // what is at hand set by its keys, Caps Lock on or not; Esc one step back
        s("ProjectsKeys", "window.__keys = []; __w.chain('ArrowDown', 'x', ...['s', 'p', 'a', 'l', 'S'].flatMap((k) => [() => document.dispatchEvent(new KeyboardEvent('keydown', { key: k, modifierCapsLock: k === 'S', bubbles: true, cancelable: true })), () => { window.__keys.push(document.querySelector('.c-picker')?.ariaLabel); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); }]), () => { window.__keys.push(document.querySelectorAll('.pj-row.picked').length); }, 'Escape')", "=window.__keys.join() === 'Status,Priority,Assignee,Labels,Status,1' && !document.querySelector('.pj-row.picked, .c-picker') && document.querySelector('.pj-row.cursor')"),
        s("ProjectsStatusKey", "__w.filtered('is:open priority:high', () => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'x', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 's', bubbles: true })); })", "=document.querySelector('.c-picker')?.ariaLabel === 'Status' && document.querySelectorAll('.pj-row.picked').length === 1"),
        // opened again: the window loses the focus as its sizes are looked at, which closes a list
        s("ProjectsStatusPainted", "window.__paint = -1; __w.chain('s', () => { window.__id = document.querySelector('.pj-row.picked').dataset.id; window.__paint = __w.work(() => { __w.click('.c-picker [role=option]', 'Done'); return !!document.querySelector(`.pj-row[data-id=\"${window.__id}\"]`)?.querySelector('.pj-dot.k-completed'); }); })", "=(window.__note = `status painted in ${window.__paint.toFixed(1)} ms (${window.__work})`) && window.__paint >= 0 && window.__paint < 50 && !document.querySelector('.c-picker')"),
        s("ProjectsRowPicker", "__w.filtered('', () => document.querySelectorAll('.pj-row .who')[12].click())", "=(() => { const p = document.querySelector('.c-picker')?.getBoundingClientRect(), a = document.querySelectorAll('.pj-row .who')[12].getBoundingClientRect(); return p && document.querySelector('.c-picker').ariaLabel === 'Assignee' && (p.top >= a.bottom || p.bottom <= a.top) && p.right <= innerWidth && p.bottom <= innerHeight; })()"),
        s("ProjectsPickerLong", "window.__pick = -1; import('./kit/picker.js').then((m) => { const of = document.querySelector('.pj-title'), items = Array.from({ length: 1000 }, (_, i) => ({ value: i, label: `Person ${i}`, group: i < 500 ? 'Here' : 'Elsewhere' })); const t = performance.now(); m.picker(of, { label: 'Long', items, onpick() {} }); document.querySelector('.c-picker').getBoundingClientRect(); window.__pick = performance.now() - t; const u = performance.now(); const f = document.querySelector('.c-picker input'); f.value = '9'; f.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.c-picker .pick-list').getBoundingClientRect(); window.__narrow = performance.now() - u; })", "=(window.__note = `1,000 entries in ${window.__pick.toFixed(1)} ms, narrowed in ${window.__narrow?.toFixed(1)}`) && window.__pick >= 0 && window.__pick < 50 && window.__narrow < 50 && document.querySelectorAll('.c-picker .pick-line').length < 40"),
        s("ProjectsPickerShut", "window.__had = false; __w.chain(() => document.querySelectorAll('.pj-row .who')[12].click(), () => { const f = document.querySelector('.c-picker input'); window.__had = document.activeElement === f; f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })", "=window.__had && !document.querySelector('.c-picker') && document.querySelector('.pj-row')"),
        s("ProjectsBoard", "(() => { __w.filter(''); setTimeout(() => __w.click('.pj-seg button', 'Board'), 300); })()", "=document.querySelectorAll('.pj-colhead').length === 6 && document.querySelectorAll('.pj-card').length > 150 && document.querySelector('.pj-colhead .name')?.textContent === 'Backlog' && document.querySelectorAll('.pj-colhead .pj-add').length === 6"),
        s("ProjectsBoardAgain", "(() => { window.__board = __w.work(() => { __w.click('.pj-seg button', 'List'); __w.click('.pj-seg button', 'Board'); return document.querySelectorAll('.pj-card').length > 150; }); })()", "=(window.__note = `list and board again in ${window.__board.toFixed(1)} ms (${window.__work})`) && window.__board >= 0 && window.__board < 100"),
        // the same once the list's own answer has come, and with the board laid
        // out: how it goes for people; a card let go in another column is
        // there at once, before anything is saved
        s("ProjectsBoardLater", "window.__later = -1; __w.click('.pj-seg button', 'List'); setTimeout(() => { window.__later = __w.work(() => { __w.click('.pj-seg button', 'Board'); return document.querySelectorAll('.pj-card').length > 150 && document.querySelector('.pj-board')?.offsetHeight > 1000; }); }, 1200)", "=(window.__note = `board after the list in ${window.__later.toFixed(1)} ms (${window.__work})`) && window.__later >= 0 && window.__later < 100"),
        // both come back as they were left: no row or card is made, taken out or
        // put in again, on any machine, and each is scrolled where it was
        s("ProjectsBoardKept", "(() => { const go = (t) => __w.click('.pj-seg button', t); const main = () => document.querySelector('.pj-main'); const seen = (q) => { const e = document.querySelector(q); return !!e && !e.closest('.away'); }; const moved = []; const o = new MutationObserver(() => {}); o.observe(document.querySelector('.pj-page'), { childList: true, subtree: true }); go('List'); main().scrollTop = 300; window.__kept = [seen('.pj-row') && !seen('.pj-card')]; go('Board'); window.__kept.push(main().scrollTop === 0, seen('.pj-card') && !seen('.pj-row')); go('List'); window.__kept.push(main().scrollTop === 300); main().scrollTop = 0; go('Board'); for (const m of o.takeRecords()) for (const n of [...m.addedNodes, ...m.removedNodes]) if (n.nodeType === 1 && (n.matches('.pj-row, .pj-card') || n.querySelector('.pj-row, .pj-card'))) moved.push(n.className); window.__moved = moved.join(); })()", "=(window.__note = `kept ${window.__kept.join()}, moved: ${window.__moved || 'none'}`) && window.__kept.length === 4 && window.__kept.every(Boolean) && window.__moved === '' && document.querySelectorAll('.pj-card').length > 150"),
        s("ProjectsBoardDrop", "(() => { const d = new DataTransfer(); const at = (n, t) => n.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true, clientY: 0 })); const card = document.querySelector('.pj-cell-col[data-key=\"backlog\"] .pj-card'); const id = card.dataset.id; at(card, 'dragstart'); at(document.querySelector('.pj-cell-col[data-key=\"todo\"]'), 'drop'); window.__dropped = !!document.querySelector(`.pj-cell-col[data-key=\"todo\"] .pj-card[data-id=\"${id}\"]`) && document.querySelectorAll(`.pj-card[data-id=\"${id}\"]`).length === 1; })()", "=window.__dropped === true"),
        // a row dragged in the list: between two others, to another group, a
        // step by the keys, and each taken back
        s("ProjectsRowDrag", "(() => { __w.click('.pj-seg button', 'List'); setTimeout(() => { __w.rows = (g) => [...document.querySelectorAll(`.pj-row[data-g=\"${g}\"]`)].map((r) => r.dataset.id); __w.drag = (from, to, below) => { const d = new DataTransfer(); const at = (n, t, y) => n.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true, clientY: y })); const b = to.getBoundingClientRect(); const y = b.top + (below ? b.height - 2 : 2); at(from, 'dragstart', 0); at(to, 'dragover', y); const line = !!document.querySelector('.drop-above, .drop-below, .drop-in'); at(to, 'drop', y); return line; }; const r = [...document.querySelectorAll('.pj-row[data-g]')]; __w.g = r.find((x) => __w.rows(x.dataset.g).length > 3).dataset.g; const was = __w.was = __w.rows(__w.g); const row = (id) => r.find((x) => x.dataset.id === id); __w.line = __w.drag(row(was[0]), row(was[2]), true); __w.now = [was[1], was[2], was[0], ...was.slice(3)].join(); __w.painted = __w.rows(__w.g).join() === __w.now; }, 300); })()", "=__w.line && __w.painted && __w.rows(__w.g).join() === __w.now"),
        s("ProjectsRowDragGroup", "(() => { const id = __w.rows(__w.g)[0]; __w.to = [...document.querySelectorAll('.pj-group')].find((x) => x.dataset.g !== __w.g).dataset.g; __w.id = id; __w.drag(document.querySelector(`.pj-row[data-id=\"${id}\"]`), document.querySelector(`.pj-group[data-g=\"${__w.to}\"]`), false); __w.painted = __w.rows(__w.to)[0] === id; })()", "=__w.id && __w.painted && __w.rows(__w.to)[0] === __w.id && !__w.rows(__w.g).includes(__w.id)"),
        s("ProjectsRowUndone", "(() => { const z = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true })); z(); setTimeout(z, 500); })()", "=__w.rows(__w.g).join() === __w.was.join()"),
        s("ProjectsRowStep", "(() => { const key = (key, more) => document.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, ...more })); const at = () => document.querySelector('.pj-row.cursor').dataset.id; for (let i = 0; i < 900 && at() !== __w.was[0]; i++) key(i < 450 ? 'k' : 'j'); key('ArrowDown', { altKey: true, shiftKey: true }); __w.painted = __w.rows(__w.g).slice(0, 2).join() === [__w.was[1], __w.was[0]].join() && at() === __w.was[0]; setTimeout(() => key('ArrowUp', { altKey: true, shiftKey: true }), 500); })()", "=__w.painted && __w.rows(__w.g).join() === __w.was.join()"),
        s("ProjectsIssue", "__w.click('.pj-seg button', 'List'); setTimeout(() => __w.click('.pj-row .title', 'Gate refuses expired tickets'), 300)", "=document.querySelector('.pj-issue-title')?.value === 'Gate refuses expired tickets' && document.querySelectorAll('.pj-props .pj-prop').length === 9 && document.querySelector('.pj-branch button')?.ariaLabel.startsWith('Copy branch name eng-') && __w.words('.pj-desc')?.startsWith('A ticket older')"),
        // Esc closes a list to pick from and nothing else; what a click sets,
        // adds or takes away is on the page before the app is asked, and half
        // a comment stays through it
        s("ProjectsIssueEsc", "window.__open = false; __w.chain('s', () => { window.__open = !!document.querySelector('.c-picker'); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })", "=window.__open && !document.querySelector('.c-picker') && document.querySelector('.pj-issue-title')?.value === 'Gate refuses expired tickets' && document.querySelector('.pj-issue-head .back-link')"),
        s("ProjectsIssuePainted", "window.__added = window.__taken = false; __w.write('.pj-comment-in', 'Half a'); __w.chain('l', () => { const label = () => [...document.querySelectorAll('.pj-props .pj-label')].map((x) => x.textContent); const had = label().length; const all = () => [...document.querySelectorAll('.c-picker [role=option]')]; const o = all().find((x) => !label().includes(x.textContent)); o.click(); window.__added = label().length === had + 1; all().find((x) => x.textContent === o.textContent).click(); window.__taken = label().length === had; document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })", "=window.__added && window.__taken && __w.words('.pj-comment-in') === 'Half a'"),
        // "@" offers the team's people, and Enter names the first of them
        s("ProjectsMention", "(() => { __w.write('.pj-comment-in', 'Ask @'); setTimeout(() => { window.__whom = document.querySelectorAll('.pj-comment-box .slash [role=option]').length; document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); }, 200); })()", "=window.__whom > 0 && /^Ask @[\\w.-]+ ?$/.test(__w.words('.pj-comment-in')) && !document.querySelector('.pj-comment-box .slash')"),
        s("ProjectsComment", "(() => { __w.write('.pj-comment-in', 'Looked at it; the clock was off.'); __w.click('.pj-comment-box c-button button'); })()", "=[...document.querySelectorAll('.pj-comment p')].some((p) => p.textContent === 'Looked at it; the clock was off.')"),
        // what is typed is drawn: a press opens the text, leaving it saves, a
        // checklist is ticked where it is read, and a link never takes this window
        s("ProjectsWritten", "(() => { __w.write('.pj-desc', 'The clock is **two minutes** fast\\nSee https://example.org/ntp, not <Clock>\\n\\n- [ ] Set it\\n- [x] Look at the log\\n  - [ ] Ask Sam'); window.__opened = document.querySelector('.pj-desc').contains(document.activeElement); document.activeElement.blur(); })()", "=window.__opened && document.querySelector('.pj-desc b')?.textContent === 'two minutes' && document.querySelectorAll('.pj-desc .blk.todo').length === 3 && document.querySelector('.pj-desc a')?.textContent === 'https://example.org/ntp' && document.querySelector('.pj-desc').textContent.includes('<Clock>')"),
        s("ProjectsWrittenTick", "(() => { const at = location.href; document.querySelectorAll('.pj-desc .tick input')[2].click(); document.querySelector('.pj-desc a').click(); window.__stayed = location.href === at; })()", "=window.__stayed && __w.words('.pj-desc').endsWith('- [ ] Set it\\n- [x] Look at the log\\n  - [x] Ask Sam') && document.querySelectorAll('.pj-desc .tick input:checked').length === 2"),
        // the "/" menu of the shared editor, in a window that would cut it off
        s("ProjectsSlash", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); setTimeout(() => __w.write('.pj-in-desc', '/'), 600)", "=(() => { const m = document.querySelector('.pj-create .slash')?.getBoundingClientRect(), b = document.querySelector('.pj-create .c-popup-body')?.getBoundingClientRect(); return m && m.top >= b.top - 1 && m.bottom <= b.bottom + 1; })()"),
        s("ProjectsSlashPicked", "(() => { __w.write('.pj-in-desc', '/check'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); setTimeout(() => { window.__box = Boolean(document.querySelector('.pj-in-desc .blk.todo')); __w.write('.pj-in-desc', ''); __w.click('.pj-create .c-popup-head button'); }, 200); })()", "=window.__box && !document.querySelector('.pj-create')"),
        s("ProjectsTriage", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); setTimeout(() => document.querySelector('.pj-team + .pj-nav-item').click(), 300)", "=document.querySelector('.pj-title')?.textContent === 'Eng · Triage' && document.querySelectorAll('.pj-row').length === 1 && document.querySelector('.pj-row .title')?.textContent.startsWith('The invite link says expired')"),
        s("ProjectsAccept", "__w.click('.pj-row .accept button'); setTimeout(() => __w.click('.pj-opt', 'Todo'), 200)", "=document.querySelector('.pj-none')?.textContent === 'Nothing to triage'"),
        s("ProjectsCreate", "(() => { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); setTimeout(() => { __w.type('.pj-in-title', 'Show the number block left'); document.querySelector('.pj-in-title').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); window.__gone = !document.querySelector('.c-veil'); }, 200); })()", "=window.__gone && document.querySelector('.c-toast:last-child')?.textContent === 'ENG-302 made' && !document.querySelector('.c-veil')"),
        s("ProjectsRoadmap", "__w.click('.pj-nav-item', 'Roadmap')", "=document.querySelectorAll('.pj-tl-bar').length === 2 && [...document.querySelectorAll('.pj-tl-name')].map((n) => n.textContent).join() === 'Gate service,House move' && document.querySelector('.pj-tl-body').style.getPropertyValue('--today').endsWith('px')"),
        s("ProjectsProject", "__w.click('.pj-tl-name', 'House move')", "=document.querySelector('.pj-project .pj-title')?.textContent === 'House move' && document.querySelector('.pj-mile .name')?.textContent === 'Boxes packed' && document.querySelector('.pj-update .pj-health')?.textContent === 'At risk' && document.querySelectorAll('.pj-project-issues .pj-row').length === 4 && document.querySelector('.pj-project .back-link')?.textContent === 'Roadmap'"),
        s("ProjectsCommands", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true }))", "=document.querySelector('.c-veil .c-popup h2')?.textContent === 'Find' && [...document.querySelectorAll('.pj-opt .words')].some((o) => o.textContent === 'Go to Roadmap')"),
        // an issue by words of its title in any order, asked of the app itself
        s("ProjectsFound", "__w.said = [...document.querySelectorAll('.pj-row .title')].map((t) => t.textContent).at(-1); __w.type('.pj-pick-find', __w.said.split(' ').reverse().join(' '))", "=[...document.querySelectorAll('.pj-find .pj-opt .words')].some((o) => o.textContent.endsWith(__w.said))"),
        s("ProjectsCommandsClosed", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=!document.querySelector('.c-veil')"),
        s("ProjectsCommandsKey", "window.__find = []; { const at = () => window.__find.push(document.querySelector('.c-veil .c-popup h2')?.textContent ?? document.querySelector('.c-picker')?.ariaLabel ?? '-'), k = () => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true, cancelable: true })); __w.chain(['.pj-nav-item', 'Issues'], 's', () => { at(); k(); }, () => { at(); k(); }, at); }", "=window.__find.join() === 'Status,Find,-'"),
        // a cycle's own page, and the team's settings inside Commonty's Settings
        s("ProjectsCyclePage", "__w.click('.pj-nav-item', 'Cycles'); setTimeout(() => __w.click('.pj-cycle.now'), 300)", "=/^Eng · Cycle \\d+$/.test(document.querySelector('.pj-title')?.textContent ?? '') && document.querySelectorAll('.pj-row').length > 20 && document.querySelector('.pj-bar .back-link')?.textContent === 'Cycles'"),
        s("ProjectsSettings", "__w.click('.pj-nav-item', 'Settings')", "=document.querySelector('.pj-page .pj-title')?.textContent === 'Settings' && document.querySelector('.pj-seg [aria-selected=true]')?.textContent === 'Eng' && document.querySelector('.pj-bar .back-link')?.textContent === 'Back' && document.querySelectorAll('.pj-settings .pj-wip').length === 7 && document.querySelector('.pj-settings code')?.textContent === 'ENG'"),
        s("ProjectsSettingsMine", "__w.click('.pj-seg button', 'For me')", "=document.querySelectorAll('.pj-settings-page .pj-notify-row[data-kind]').length === 10"),
        s("ProjectsSettingsBack", "__w.click('.pj-bar .back-link')", "=/^Eng · Cycle/.test(document.querySelector('.pj-title')?.textContent ?? '')"),
        // the inbox, made on this device from teammates' changes (docs/design/
        // projects.md, Notifications): G then I, read and archived painted at
        // once; the links on an issue and a project (Integrations): the pull
        // request followed to In review, a page by its title, Link; each
        // person's notification settings
        s("ProjectsInbox", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'g', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'i', bubbles: true }))", "=document.querySelector('.pj-title')?.textContent === 'Inbox' && [...document.querySelectorAll('.pj-note-row .what')].map((w) => w.textContent).join('|') === 'Ann Li assigned you|Sam Ortiz mentioned you|Ann Li posted an update|Gus filed it for triage' && document.querySelectorAll('.pj-note-row.unread').length === 4 && document.querySelector('.pj-nav-item.on .count')?.textContent === '4'"),
        s("ProjectsInboxRead", "__w.click('.pj-note-row .read button')", "=document.querySelectorAll('.pj-note-row.unread').length === 3 && !document.querySelector('.pj-note-row').classList.contains('unread')"),
        s("ProjectsInboxArchive", "__w.click('.pj-note-row .archive button')", "=document.querySelectorAll('.pj-note-row').length === 3 && document.querySelector('.pj-note-row .what')?.textContent === 'Sam Ortiz mentioned you'"),
        s("ProjectsIssueLinks", "__w.click('.pj-note-row .ttl', 'Gate refuses expired tickets')", "=document.querySelector('.pj-issue-title')?.value === 'Gate refuses expired tickets' && document.querySelector('.pj-linkchip[data-kind=\"pull\"] .title')?.textContent === 'david/gate#14 Refuse expired tickets' && document.querySelector('.pj-linkchip[data-kind=\"pull\"] .st')?.textContent === 'In review' && document.querySelector('.pj-props .pj-prop')?.textContent.includes('In review') && document.querySelector('.pj-linkchip[data-kind=\"page\"] .title')?.textContent === 'Gate service spec' && document.querySelector('.pj-follow button')?.ariaLabel === 'Subscribed'"),
        // the inbox stays beside what is opened from it, and that is read
        still("ProjectsInboxBeside", "document.activeElement?.blur()", "=innerWidth <= 1000 || (document.querySelector('.pj-inbox')?.offsetWidth > 250 && document.querySelector('.pj-split-open .pj-issue') && document.querySelector('.pj-note-row.on:not(.unread)'))", "the step before opened it: the focus leaving must change nothing"),
        still("ProjectsActivityPull", "document.querySelector('.pj-act-line a')?.scrollIntoView({ block: 'center' })", "=(() => { const l = document.querySelector('.pj-act-line a'); return l?.getAttribute('href') === '/david/gate/pull/14' && l.closest('li').textContent.startsWith('David set the status to In review from david/gate#14') && !document.querySelector('.pj-thread').textContent.includes('[object'); })()", "the line is there since the issue opened; the act brings it into view for the looks at every size"),
        s("ProjectsActivityPullOpens", "document.querySelector('.pj-act-line a').click(); import('./app.js').then((m) => { window.__at = [m.here(), Boolean(document.querySelector('.pj-page'))]; m.go('projects'); })", "=window.__at?.join() === 'git,false' && document.querySelector('.pj-issue-title')?.value === 'Gate refuses expired tickets'"),
        s("ProjectsLinkPull", "__w.click('.pj-links .pj-addline', 'Link'); setTimeout(() => { __w.click('.pj-opt', 'Pull request'); setTimeout(() => { __w.click('.pj-opt', 'david/gate#15 Speed up the board'); setTimeout(() => __w.click('.pj-opt', 'Only link it'), 300); }, 400); }, 300)", "=[...document.querySelectorAll('.pj-linkchip[data-kind=\"pull\"] .title')].map((t) => t.textContent).join('|') === 'david/gate#14 Refuse expired tickets|david/gate#15 Speed up the board' && !document.querySelector('.c-veil')"),
        s("ProjectsNotifySettings", "__w.click('.pj-nav-item', 'Notifications')", "=document.querySelector('.pj-title')?.textContent === 'Notifications' && document.querySelectorAll('.pj-notify-row[data-kind]').length === 10 && document.querySelector('.pj-notify-row[data-kind=\"assigned\"] [data-choice]')?.textContent === 'Inbox and pop-up' && document.querySelector('.pj-bar .back-link')?.textContent === 'Inbox'"),
        s("ProjectsNotifyOff", "document.querySelector('.pj-notify-row[data-kind=\"comments\"] [data-choice]').click(); setTimeout(() => __w.click('.c-picker [role=option]', 'Off'), 300); setTimeout(() => { __w.click('.pj-notify-off .pj-addline'); setTimeout(() => { __w.click('.pj-opt', 'Home'); setTimeout(() => __w.click('.pj-opt', 'Every kind'), 300); }, 300); }, 600)", "=document.querySelector('.pj-notify-row[data-kind=\"comments\"] [data-choice]')?.value === 'off' && [...document.querySelectorAll('.pj-notify-off .name')].some((n) => n.textContent === 'Home · every kind') && !document.querySelector('.c-veil')"),
        s("ProjectsProjectLinks", "__w.click('.pj-nav-item', 'Roadmap'); setTimeout(() => __w.click('.pj-tl-name', 'Gate service'), 400)", "=document.querySelector('.pj-project .pj-title')?.textContent === 'Gate service' && document.querySelector('.pj-links .pj-linkchip[data-kind=\"repo\"] .title')?.textContent === 'david/gate' && document.querySelector('.pj-links .pj-linkchip[data-kind=\"page\"] .title')?.textContent === 'Gate service spec' && [...document.querySelectorAll('.pj-links .pj-pull .name')].map((t) => t.textContent).join('|') === 'david/gate#14 Refuse expired tickets|david/gate#15 Speed up the board' && document.querySelector('.pj-project .pj-follow button')?.ariaLabel === 'Follow updates'"),
        // the extras (docs/design/projects.md, Build plan 2), added to the
        // world now: the Gantt chart with follows drawn and a manual issue
        // warned, a bar dragged before what it follows snapping back with
        // why, time, money with the grant, workload, reports, a CSV import
        // mapped and written, an issue's custom fields and schedule, and the
        // team's custom fields and working days in Settings
        s("ProjectsGantt", "__TAURI__.core.invoke('projects', { action: { do: 'walkExtras' } }).then(() => __w.click('.pj-nav-item', 'Gantt'))", "=document.querySelector('.pj-title')?.textContent === 'Eng · Gantt' && document.querySelectorAll('.pj-gt-bar').length >= 10 && document.querySelectorAll('.pj-gt-bar.g-span').length === 1 && document.querySelector('.pj-gt-bar.g-manual.late') && document.querySelector('.pj-gt-lines')?.getBoundingClientRect().width > 0 && document.querySelectorAll('.pj-gt-lines polyline').length >= 2 && getComputedStyle(document.querySelector('.pj-gt-lines polyline')).stroke !== 'none' && [...document.querySelectorAll('.pj-gt-notes .pj-note.bad')].some((n) => n.textContent.includes('working days before what it follows finishes'))"),
        s("ProjectsGanttDrag", "(() => { const b = document.querySelectorAll('.pj-gt-bar.g-auto')[2]; const r = b.getBoundingClientRect(); const at = (t, x) => b.dispatchEvent(new PointerEvent(t, { button: 0, clientX: x, clientY: r.top + 4, pointerId: 7, bubbles: true })); at('pointerdown', r.left + 4); at('pointermove', r.left - 176); at('pointerup', r.left - 176); })()", "=document.querySelector('.c-toast:last-child')?.textContent.startsWith('Starts after ENG-')"),
        s("ProjectsGanttKeys", "window.__keys = []; __w.chain('ArrowDown', 's', () => {}, () => { window.__keys.push(document.querySelector('.c-picker')?.ariaLabel); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })", "=window.__keys.join() === 'Status' && !document.querySelector('.c-picker') && document.activeElement.matches('.pj-gt-name')"),
        s("ProjectsTime", "__w.click('.pj-nav-item', 'Time and money')", "=document.querySelector('.pj-title')?.textContent === 'Eng · Time and money' && document.querySelectorAll('.pj-tile.wide .pj-table tbody tr').length >= 20 && document.querySelector('.pj-chart')?.width > 0 && document.querySelector('.pj-big')?.textContent !== '0 h'"),
        s("ProjectsMoney", "__w.click('.pj-tabs button', 'Money')", "=(() => { const h = [...document.querySelectorAll('.pj-tile h3')].map((x) => x.firstChild?.textContent); return h.includes('Gate service') && h.includes('Rates') && h.includes('Other costs') && [...document.querySelectorAll('.pj-table td')].some((c) => c.textContent === 'Test devices'); })()"),
        s("ProjectsWorkload", "__w.click('.pj-tabs button', 'Workload')", "=document.querySelectorAll('.pj-load-who').length === 3 && document.querySelectorAll('.pj-load-cell').length === 24 && [...document.querySelectorAll('.pj-load-who .cap')].map((c) => c.textContent).join() === '40 h,32 h,24 h'"),
        s("ProjectsReports", "__w.click('.pj-nav-item', 'Reports')", "=document.querySelector('.pj-title')?.textContent === 'Eng · Reports' && document.querySelectorAll('.pj-reports .pj-tile').length === 3 && [...document.querySelectorAll('.pj-chart')].every((c) => c.width > 0) && [...document.querySelectorAll('.pj-legend .pj-key')].some((k) => k.textContent === 'Ideal')"),
        s("ProjectsImport", "__w.click('.pj-nav-item', 'Import'); setTimeout(() => { document.querySelectorAll('.pj-import c-choice input')[6].click(); setTimeout(() => { const i = document.querySelector('.pj-file'); const d = new DataTransfer(); d.items.add(new File(['Title,Status\\nPaint the fence,Todo\\nFix the gate latch,Done\\n'], 'chores.csv', { type: 'text/csv' })); i.files = d.files; i.dispatchEvent(new Event('change')); }, 200); }, 300)", "=document.querySelector('.pj-import .pj-found')?.textContent === '2 issues' && [...document.querySelectorAll('.pj-import .pj-map .theirs')].map((t) => t.textContent).join() === 'Title,Status,Done,Todo'"),
        s("ProjectsImported", "__w.click('.pj-tile-foot c-button button', 'Import')", "=document.querySelector('.c-toast:last-child')?.textContent === '2 issues imported' && document.querySelector('.pj-title')?.textContent === 'Eng · Issues'"),
        s("ProjectsIssueExtras", "__w.click('.pj-nav-item', 'Gantt'); setTimeout(() => document.querySelector('.pj-gt-name')?.click(), 500)", "=(() => { const k = [...document.querySelectorAll('.pj-props .pj-prop .k')].map((x) => x.textContent); return ['Area', 'Customer', 'Schedule', 'Not before', 'Duration'].every((w) => k.includes(w)) && document.querySelector('.pj-issue-time h3')?.textContent.startsWith('Time · '); })()"),
        s("ProjectsSettingsExtras", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); setTimeout(() => __w.click('.pj-nav-item', 'Settings'), 300)", "=[...document.querySelectorAll('.pj-settings h2')].some((h) => h.textContent === 'Custom fields') && [...document.querySelectorAll('.pj-settings .pj-item')].some((r) => r.textContent.includes('Area')) && document.querySelectorAll('.pj-settings .pj-day [aria-checked=\"true\"]').length === 5"),
        s("ProjectsSettingsExtrasBack", "__w.click('.pj-bar .back-link')", "=document.querySelector('.pj-page .pj-nav') && !document.querySelector('.pj-settings')"),
        // the calendar (Views): an issue made on a day is due then, and
        // dragged to another day is due there; a list saved for oneself,
        // then the team's, then gone; what a list shows; a board by a
        // custom field; a recurring issue; a comment edited
        s("ProjectsInboxKeys", "window.__keys = []; __w.chain(['.pj-nav-item', 'Inbox'], 'ArrowDown', () => { window.__keys.push(Boolean(document.querySelector('.pj-issue') && document.querySelector('.pj-note-row.on'))); }, 'Escape')", "=window.__keys.join() === 'true' && document.querySelector('.pj-title')?.textContent === 'Inbox'"),
        s("ProjectsCalendar", "__w.click('.pj-nav-item', 'Issues'); setTimeout(() => { __w.click('.pj-seg button', 'Calendar'); setTimeout(() => { document.querySelector('.pj-day-cell.today .pj-add').click(); setTimeout(() => { __w.type('.pj-in-title', 'Order the gate hinge'); document.querySelector('.pj-in-title').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })); window.__made = document.querySelector('.pj-day-cell.today .pj-day-issue .t')?.textContent; }, 200); }, 300); }, 300)", "=window.__made === 'Order the gate hinge' && document.querySelectorAll('.pj-day-cell').length % 7 === 0 && document.querySelector('.pj-day-cell.today .pj-day-issue .t')?.textContent === 'Order the gate hinge' && !document.querySelector('.c-veil')"),
        s("ProjectsCalendarDrag", "(() => { const d = new DataTransfer(); const at = (n, t) => n.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true })); at(document.querySelector('.pj-day-cell.today .pj-day-issue'), 'dragstart'); window.__day = [...document.querySelectorAll('.pj-day-cell:not(.out):not(.today)')][9].dataset.day; const to = document.querySelector(`.pj-day-cell[data-day=\"${window.__day}\"]`); at(to, 'dragover'); at(to, 'drop'); })()", "=document.querySelector(`.pj-day-cell[data-day=\"${window.__day}\"] .pj-day-issue .t`)?.textContent === 'Order the gate hinge' && !document.querySelector('.pj-day-cell.today .pj-day-issue')"),
        s("ProjectsCalendarKeys", "window.__keys = []; __w.chain('ArrowDown', 's', () => { window.__keys.push(document.querySelector('.c-picker')?.ariaLabel); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })", "=window.__keys.join() === 'Status' && !document.querySelector('.c-picker') && document.activeElement.matches('.pj-day-issue')"),
        // how the list is shown was kept as it was chosen, by the app itself
        s("ProjectsShapeKept", "window.__shape = null; import('./app.js').then((m) => m.invoke('projects', { action: { do: 'home' } })).then((h) => { window.__shape = Object.entries(h.shapes).filter(([k, v]) => k.startsWith('list ') && v[1].layout === 'calendar').length; })", "=window.__shape === 1"),
        s("ProjectsViewMine", "__w.chain(['.pj-display button'], ['.pj-display-body c-button button', 'Save view'], () => { __w.type('.c-veil input', 'My month'); __w.click('.c-veil c-button button', 'For me'); })", "=document.querySelector('.c-toast:last-child')?.textContent === 'Saved for you' && [...document.querySelectorAll('.pj-nav-item')].some((n) => n.textContent.includes('My month')) && !document.querySelector('.c-veil')"),
        s("ProjectsViewShared", "__w.chain(['.pj-nav-item', 'My month'], ['.pj-display button'], ['.pj-display-body c-button button', 'Share with the team'])", "=document.querySelector('.c-toast:last-child')?.textContent === 'Saved for the team' && document.querySelector('.pj-cal') && !document.querySelector('.pj-display-body')"),
        s("ProjectsViewGone", "__w.chain(['.pj-display button'], () => { window.__shared = ![...document.querySelectorAll('.pj-display-body c-button button')].some((b) => b.textContent === 'Share with the team'); __w.click('.pj-display-body c-button button', 'Delete view'); })", "=window.__shared && document.querySelector('.pj-title')?.textContent === 'Eng · Issues' && document.querySelector('.pj-team')?.offsetHeight > 10 && ![...document.querySelectorAll('.pj-nav-item')].some((n) => n.textContent.includes('My month'))"),
        s("ProjectsShown", "__w.chain(['.pj-seg button', 'List'], ['.pj-display button'], ['.pj-shown button', 'Priority'])", "=document.querySelector('.pj-shown button')?.getAttribute('aria-pressed') === 'false' && getComputedStyle(document.querySelector('.pj-row .prio')).visibility === 'hidden' && getComputedStyle(document.querySelector('.pj-row .title')).visibility === 'visible'"),
        s("ProjectsFieldBoard", "__w.chain(['.pj-seg button', 'Board'], () => { if (!document.querySelector('.pj-display-body')) __w.click('.pj-display button'); }, () => { document.querySelector('.pj-display-body [data-choice=Group]').click(); }, ['.c-picker [role=option]', 'Area'], ['.pj-display button'])", "=(() => { const c = [...document.querySelectorAll('.pj-colhead .name')].map((n) => n.textContent); return ['Gate', 'App', 'Docs'].every((o) => c.includes(o)); })()"),
        s("ProjectsRecurring", "__w.click('.pj-nav-item', 'Settings'); setTimeout(() => __w.click('.pj-settings .pj-addline button', 'New recurring issue'), 600); setTimeout(() => { __w.type('.c-popup .pj-rec input', 'Water the plants'); __w.click('.c-popup-foot button', 'Add'); }, 1000)", "=[...document.querySelectorAll('.pj-settings .pj-item')].some((r) => r.textContent.includes('Water the plants') && r.textContent.includes('Every Monday'))"),
        s("ProjectsCommentEdit", "__w.click('.pj-bar .back-link'); setTimeout(() => { __w.click('.pj-nav-item', 'Inbox'); setTimeout(() => { __w.click('.pj-note-row .ttl', 'Gate refuses expired tickets'); setTimeout(() => { __w.click('.pj-comment .pj-edit button[aria-label=Edit]'); __w.write('.pj-comment .pj-comment-in', 'The clock was off by an hour.'); __w.click('.pj-comment c-button button', 'Save'); }, 500); }, 400); }, 400)", "=[...document.querySelectorAll('.pj-comment p')].some((p) => p.textContent === 'The clock was off by an hour.') && !document.querySelector('.pj-comment .pj-comment-in')"),
        // an answer stands inside the comment it answers, and an emoji under it
        s("ProjectsReply", "__w.chain(() => __w.click('.pj-comment .pj-answer'), () => { __w.write('.pj-comment .pj-comment-box .etext', 'Set it right'); [...document.querySelectorAll('.pj-comment .pj-comment-box c-button button')].at(-1).click(); })", "=[...document.querySelectorAll('.pj-comment .pj-answers .pj-comment p')].some((p) => p.textContent === 'Set it right') && !document.querySelector('.pj-comment .pj-comment-box')"),
        s("ProjectsReact", "__w.click('.pj-comment > .who .pj-react'); setTimeout(() => __w.click('.icopick .ico'), 1500)", "=document.querySelector('.pj-comment > .pj-reacts [aria-pressed=true]') && !document.querySelector('.icopick')"),
        // a picture pasted into an answer is there from this device's disk, and drawn
        s("ProjectsPicture", "__w.chain(() => __w.click('.pj-comment .pj-answer'), () => { const c = Object.assign(document.createElement('canvas'), { width: 64, height: 40 }); c.getContext('2d').fillRect(0, 0, 64, 40); __w.write('.pj-comment .pj-comment-box .etext', 'As drawn'); c.toBlob((png) => { const e = new Event('paste', { bubbles: true, cancelable: true }); Object.defineProperty(e, 'clipboardData', { value: { files: [new File([png], 'plan.png', { type: 'image/png' })], items: [], types: ['Files'], getData: () => '' } }); document.activeElement.dispatchEvent(e); setTimeout(() => [...document.querySelectorAll('.pj-comment .pj-comment-box c-button button')].at(-1)?.click(), 700); }); })", "=[...document.querySelectorAll('.pj-answers .pj-written .epic img')].some((i) => { i.scrollIntoView({ block: 'center' }); return i.naturalWidth === 64; })"),
        // every popup open at every size, for the layout check (2026-12-25:
        // New issue was wider than its popup and no step ended with it open)
        s("ProjectsPopDue", "__w.chain('D', ['.c-picker [role=option]', 'Another day'])", "=__w.popped('Due date')"),
        s("ProjectsPopLogTime", "__w.chain(['.pj-issue-time c-button button', 'Log time'])", "=__w.popped('Log time')"),
        s("ProjectsPopSubIssue", "__w.chain(['.pj-subs .pj-addline button', 'Add sub-issue'])", "=__w.popped('New sub-issue') && document.querySelector('.pj-create [data-prop=Parent]').ariaLabel.includes('Gate refuses expired tickets')"),
        s("ProjectsPopField", "__w.chain(['.pj-prop .v[title=Customer]'])", "=__w.popped('Customer')"),
        s("ProjectsPopKeys", "__w.chain('?')", "=__w.popped('Keys')"),
        s("ProjectsPopTeam", "__w.chain(['.pj-nav-item', 'New team'])", "=__w.popped('New team')"),
        s("ProjectsPopView", "__w.chain(['.pj-nav-item', 'Issues'], ['.pj-display button'], ['.pj-display-body c-button button', 'Save view'])", "=__w.popped('Save view')"),
        s("ProjectsPopLabels", "__w.chain('l')", "=document.querySelector('.c-picker')?.ariaLabel === 'Labels'"),
        s("ProjectsPopDependency", "__w.chain(['.pj-nav-item', 'Gantt'], ['.pj-bar c-button button', 'Add dependency'])", "=__w.popped('Add dependency')"),
        s("ProjectsPopBudget", "__w.chain(['.pj-nav-item', 'Time and money'], ['.pj-tabs button', 'Money'], ['.pj-tile .pj-act button', 'Budget'])", "=document.querySelector('.c-veil .c-popup input') && document.querySelector('.c-veil .c-popup h2').textContent.startsWith('Budget for ')"),
        s("ProjectsPopHours", "__w.chain(['.pj-tabs button', 'Workload'], ['.pj-load-who'])", "=__w.popped('Ann Li') || !!document.querySelector('.c-veil .c-popup textarea')"),
        s("ProjectsPopProject", "__w.chain(['.pj-nav-item', 'Projects'], ['.pj-bar c-button button', 'New project'])", "=__w.popped('New project')"),
        s("ProjectsPopMilestone", "__w.chain(['.pj-project-row', 'Gate service'], ['.pj-addline button', 'Add milestone'])", "=__w.popped('New milestone')"),
        s("ProjectsPopUpdate", "__w.chain(() => { __w.write('.pj-update-new .etext', 'Doors are in'); document.querySelector('.pj-update-new [data-prop=Health]').click(); }, ['.c-picker [role=option]', 'At risk'], ['.pj-update-new c-button button', 'Post'])", "=document.querySelector('.pj-update .pj-written')?.textContent.trim() === 'Doors are in' && document.querySelector('.pj-update .pj-health')?.textContent === 'At risk' && !__w.words('.pj-update-new .etext')"),
        // a milestone made, an issue of the project put in it from the right
        // click, and the project's issues grouped by milestone
        s("ProjectsMilestone", "__w.chain(['.pj-addline button', 'Add milestone'], () => { __w.type('.c-popup input', 'Doors open'); __w.click('.c-popup-foot button', 'Add'); }, () => document.querySelector('.pj-project-issues .pj-row').dispatchEvent(new MouseEvent('contextmenu', { button: 2, clientX: 500, clientY: 400, bubbles: true, cancelable: true })), ['.c-menu button', 'Milestone'], ['.c-picker [role=option]', 'Doors open'], ['.pj-display button'], ['.pj-display-body [data-choice=Group]'], ['.c-picker [role=option]', 'Milestone'], ['.pj-display button'])", "=document.querySelector('.pj-project-issues .pj-group')?.textContent.startsWith('Doors open') && [...document.querySelectorAll('.pj-mile')].some((x) => x.textContent.startsWith('Doors open') && x.querySelector('.pj-progress').title === '0 of 1 done')"),
        // a template saved in Settings, then a new issue filled from it
        s("ProjectsTemplate", "__w.chain(['.pj-nav-item', 'Settings'], ['.pj-seg button', 'Eng'], ['.pj-addline button', 'New template'], () => { __w.type('.pj-create c-field input', 'Fault'); __w.type('.pj-in-title', 'Broken: '); document.querySelector('.pj-create [data-prop=Labels]').click(); }, ['.c-picker [role=option]', 'Bug'], () => __w.click('.c-popup-foot button', 'Save'))", "=!document.querySelector('.c-veil') && [...document.querySelectorAll('.pj-settings .pj-item .title')].some((x) => x.textContent === 'Fault')"),
        s("ProjectsFromTemplate", "__w.chain(['.pj-nav-item', 'Issues'], 'c', () => document.querySelector('.pj-create [data-prop=Template]').click(), ['.c-picker [role=option]', 'Fault'])", "=document.querySelector('.pj-in-title')?.value === 'Broken:' && document.querySelector('.pj-create [data-prop=Labels]').ariaLabel === 'Labels: Bug'"),
        s("ProjectsFromTemplateBack", "__w.chain(['.pj-nav-item', 'Projects'], ['.pj-project-row', 'Gate service'])", "=document.querySelector('.pj-project-issues .pj-row')"),
        // the project a favourite: in the sidebar, and out of it again
        s("ProjectsFavourite", "__w.click('.pj-star')", "=document.querySelector('.pj-star button').ariaPressed === 'true' && [...document.querySelectorAll('.pj-team')].some((t) => t.textContent === 'Favourites' && t.nextElementSibling.textContent === 'Gate service')"),
        s("ProjectsFavouriteOff", "__w.click('.pj-star')", "=document.querySelector('.pj-star button').ariaPressed === 'false' && ![...document.querySelectorAll('.pj-team')].some((t) => t.textContent === 'Favourites')"),
        // an initiative made, a project put in it, and the way to it and back
        s("ProjectsInitiative", "__w.chain(['.pj-nav-item', 'Initiatives'], ['.pj-bar c-button button', 'New initiative'], () => { __w.type('.c-popup input', 'Doors that open'); __w.click('.c-popup-foot button', 'Create'); }, ['.pj-initiative .pj-addline button', 'Projects'], ['.pj-opt', 'Gate service'], () => document.querySelector('.c-veil .c-popup-x').click())", "=!document.querySelector('.c-veil') && document.querySelector('.pj-initiative h2')?.textContent === 'Doors that open' && document.querySelector('.pj-initiative .pj-project-row')?.textContent.startsWith('Gate service')"),
        s("ProjectsFromInitiative", "__w.click('.pj-initiative .pj-project-row')", "=document.querySelector('.pj-title')?.textContent === 'Gate service' && document.querySelector('.pj-bar .back-link')?.textContent === 'Initiatives' && document.querySelector('.pj-project-issues .pj-row')"),
        // C on a project's page: the project is chosen already; another team
        // offers its own projects, statuses and labels, and the way back too
        s("ProjectsNewInProject", "window.__new = []; { const said = () => window.__new.push(document.querySelector('.pj-create [data-prop=Project]').ariaLabel), of = (n) => () => document.querySelector(`.pj-create [data-prop=\"${n}\"]`).click(), all = () => { window.__new.push([...document.querySelectorAll('.c-picker [role=option] .pick-words')].map((o) => o.textContent).join()); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); }; __w.chain('c', said, of('Project'), all, of('Team'), ['.c-picker [role=option]', 'Home'], said, of('Project'), all, of('Team'), ['.c-picker [role=option]', 'Eng'], said, of('Project'), all); }", "=window.__new?.join('|') === 'Project: Gate service|No project,Gate service|Project: none|No project,House move|Project: none|No project,Gate service'"),
        s("ProjectsMadeInProject", "__w.chain('c', () => document.querySelector('.pj-create [data-prop=Labels]').click(), ['.c-picker [role=option]', 'Bug'], () => document.querySelector('.pj-create [data-prop=Estimate]').click(), ['.c-picker [role=option]', '3'], () => document.querySelector('.pj-create [data-prop=\"Due date\"]').click(), ['.c-picker [role=option]', 'Another day'], () => { const d = [...document.querySelectorAll('.c-popup input[type=date]')].pop(); d.value = '2027-01-15'; d.dispatchEvent(new Event('input', { bubbles: true })); [...document.querySelectorAll('.c-popup-foot button')].pop().click(); }, () => { __w.type('.pj-in-title', 'Oil the hinge'); __w.click('.c-veil c-button button', 'Create'); })", "=(() => { const r = [...document.querySelectorAll('.pj-project-issues .pj-row')].find((x) => x.textContent.includes('Oil the hinge')); return r && r.querySelector('.key').textContent.startsWith('ENG-') && r.textContent.includes('Bug') && r.textContent.includes('15 Jan'); })()"),
        // and with a cycle open, or a list narrowed to a project and a label
        s("ProjectsNewInCycle", "__w.chain(['.pj-nav-item', 'Cycles'], ['.pj-cycle.now'], 'c')", "=__w.popped('New issue') && document.querySelector('.pj-create [data-prop=Cycle]').ariaLabel.startsWith('Cycle: Cycle ') && document.querySelector('.pj-create [data-prop=Project]').ariaLabel === 'Project: none'"),
        s("ProjectsNewInView", "__w.chain(['.pj-nav-item', 'Issues'], () => __w.filter('project:\"Gate service\" label:bug'), 'c')", "=__w.popped('New issue') && document.querySelector('.pj-create [data-prop=Project]').ariaLabel === 'Project: Gate service' && document.querySelector('.pj-create [data-prop=Labels]').ariaLabel === 'Labels: Bug'"),
        // a project's icon, lead, members and description
        s("ProjectsProjectIcon", "__w.chain(['.pj-nav-item', 'Projects'], ['.pj-project-row', 'Gate service'], ['.pj-project-icon'])", "=__w.popped('Icon') && document.querySelectorAll('.pj-icons button').length > 20"),
        s("ProjectsProjectPeople", "document.querySelector('.pj-icons [aria-label=box]').click(); setTimeout(() => { document.querySelector('.pj-doc-syms [data-prop=Members]').click(); setTimeout(() => { const o = document.querySelector('.c-picker [role=option][aria-selected=false]'); __w.member = o.querySelector('.pick-words').textContent; o.click(); document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); __w.write('.pj-project-desc', 'Lets the right people in'); document.activeElement.blur(); }, 400); }, 300)", "=document.querySelector('.pj-project-icon .i-box') && document.querySelector('.pj-doc-syms [data-prop=Members]').ariaLabel.includes(__w.member) && __w.words('.pj-project-desc') === 'Lets the right people in'"),
        // the page as a document: named and summed up where it stands, and a
        // web page kept with it by its title
        s("ProjectsProjectWords", "(() => { const say = (q, t) => { const e = document.querySelector(q); e.focus(); e.textContent = t; e.blur(); }; say('.pj-summary', 'Tickets checked at the gate'); __w.chain(['.pj-resources .pj-addline button', 'Link'], ['.pj-opt', 'Web page'], () => { const [u, t] = document.querySelectorAll('.c-popup input'); u.value = 'example.com/plan'; t.value = 'The plan'; [...document.querySelectorAll('.c-popup-foot button')].pop().click(); }); })()", "=document.querySelector('.pj-summary').textContent === 'Tickets checked at the gate' && [...document.querySelectorAll('.pj-linkchip[data-kind=web] .title')].some((x) => x.textContent === 'The plan' && x.closest('button')) && document.querySelector('.pj-linkchip[data-kind=web]').title === 'https://example.com/plan' && !document.querySelector('.c-veil')"),
        s("ProjectsProjectName", "(() => { const say = (t) => { const e = document.querySelector('.pj-doc h1'); e.focus(); e.textContent = t; e.blur(); }; const now = () => document.querySelector('.pj-doc h1').textContent; __w.names = [now()]; say('Gate service 2'); setTimeout(() => { __w.names.push(now()); say('Gate service'); }, 400); })()", "=__w.names.length === 2 && __w.names[0] === 'Gate service' && __w.names[1] === 'Gate service 2' && document.querySelector('.pj-doc h1').textContent === 'Gate service'"),
        s("ProjectsProjectDeleted", "(() => { __w.name = document.querySelector('.pj-title').textContent; __w.chain(['.pj-project-more button'], ['.c-menu button', 'Delete project']); })()", "=!document.querySelector('.pj-project') && document.querySelector('.pj-title')?.textContent.includes('Projects') && ![...document.querySelectorAll('.pj-project-row')].some((r) => r.textContent.includes(__w.name)) && document.querySelector('.c-toast:last-child')?.textContent.startsWith(`${__w.name} deleted`)"),
        s("ProjectsProjectBack", "document.querySelector('.c-toast:last-child button').click()", "=[...document.querySelectorAll('.pj-project-row')].some((r) => r.textContent.includes(__w.name))"),
        // read on from a row far down the list, and back to where it was
        s("ProjectsNextIssue", "__w.chain(['.pj-nav-item', 'Issues'], () => __w.filter(''), ['.pj-seg button', 'List'], async () => { for (let i = 0; i < 500 && document.querySelectorAll('.pj-list:not(.away) .pj-row').length <= 60; i++) await new Promise((done) => setTimeout(done, 20)); __w.rows = [...new Set([...document.querySelectorAll('.pj-list:not(.away) .pj-row')].map((r) => r.dataset.id))]; const r = document.querySelector(`.pj-list:not(.away) .pj-row[data-id=\"${__w.rows[60]}\"]`); r.scrollIntoView({ block: 'center' }); __w.top = document.querySelector('.pj-main').scrollTop; r.click(); setTimeout(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'j', bubbles: true })), 400); })", "=document.querySelector('.pj-walk .n')?.textContent === `62 of ${__w.rows.length}` && document.querySelector('.pj-issue-title').value.length > 0"),
        s("ProjectsBackToRow", "__w.chain('Escape')", "=(() => { const r = document.querySelector('.pj-row.cursor'); const b = r?.getBoundingClientRect(); return r?.dataset.id === __w.rows[61] && __w.top > 500 && b.top > 0 && b.bottom <= innerHeight; })()"),
        // filtered by menu: two statuses and a label picked, the label turned
        // round to is not, all of it cleared
        s("ProjectsFilterMenu", "__w.chain(['.pj-nav-item', 'Issues'], () => __w.filter(''), ['.pj-seg button', 'List'], 'f')", "=document.querySelector('.c-picker')?.ariaLabel === 'Filter by' && !document.querySelector('.c-veil') && [...document.querySelectorAll('.c-picker .pick-words')].map((o) => o.textContent).join().startsWith('Status,Assignee,Priority,Label,Project,')"),
        s("ProjectsFilterValues", "__w.chain('f', ['.c-picker [role=option]', 'Status'], ['.c-picker [role=option]', 'Todo'], ['.c-picker [role=option]', 'Done'])", "=document.querySelector('.c-picker')?.ariaLabel === 'Status' && document.querySelectorAll('.c-picker [aria-selected=true]').length === 2 && document.querySelector('.pj-by').textContent === 'StatusisTodo or Done' && new Set([...document.querySelectorAll('.pj-row .pj-dot')].map((d) => d.closest('[title]').title)).size === 2"),
        s("ProjectsFilterNot", "__w.chain('f', ['.c-picker [role=option]', 'Label'], ['.c-picker [role=option]', 'Bug'], () => { document.querySelector('.c-picker input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); document.querySelectorAll('.pj-by .is')[1].click(); })", "=[...document.querySelectorAll('.pj-by')].map((c) => c.textContent).join() === 'StatusisTodo or Done,Labelis notBug' && document.querySelector('.pj-row') && [...document.querySelectorAll('.pj-row')].every((r) => !r.querySelector('.labels')?.ariaLabel.includes('Bug'))"),
        s("ProjectsFilterCleared", "document.querySelector('.pj-chips-clear button').click()", "=!document.querySelector('.pj-chips') && document.querySelectorAll('.pj-row').length > 150"),
        // an issue deleted, brought back by Undo, deleted again and restored
        // from the team's deleted ones; a label removed in Settings, and back
        s("ProjectsDeleted", "__w.chain(['.pj-nav-item', 'Issues'], 'j', () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true })), ['.pj-opt', 'Delete'])", "=!document.querySelector('.c-toast:last-child').hidden && /^ENG-[0-9]+ deleted$/.test(document.querySelector('.c-toast:last-child .words').textContent) && document.querySelector('.c-toast:last-child button')?.textContent === 'Undo'"),
        s("ProjectsUndone", "document.querySelector('.c-toast:last-child button').click()", "=/^Undone: ENG-[0-9]+$/.test(document.querySelector('.c-toast:last-child').textContent)"),
        s("ProjectsDeletedList", "__w.chain(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, shiftKey: true, bubbles: true })), () => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'k', ctrlKey: true, bubbles: true })), ['.pj-opt', 'Go to Eng deleted issues'])", "=document.querySelector('.pj-title')?.textContent === 'Eng · Deleted issues' && [...document.querySelectorAll('.pj-row')].some((r) => r.textContent.includes('Restore')) && !document.querySelector('.pj-add')"),
        s("ProjectsRestored", "(() => { __w.gone = document.querySelectorAll('.pj-row').length; __w.click('.pj-row c-button button', 'Restore'); })()", "=document.querySelector('.c-toast:last-child').textContent === 'Restored' && document.querySelectorAll('.pj-row').length === __w.gone - 1"),
        // all of it kept on this device from Settings, and let go of
        s("ProjectsKeep", "__w.chain(['.pj-nav-item', 'Settings'], ['.pj-seg button', 'For me'], () => document.querySelector('.pj-here c-keep button').click())", "=document.querySelector('.pj-here c-keep.kept')?.textContent.startsWith('Downloaded')"),
        s("ProjectsLetGo", "document.querySelector('.pj-here c-keep button').click()", "=document.querySelector('.pj-here c-keep')?.textContent.startsWith('Download') && !document.querySelector('.pj-here c-keep.kept')"),
        s("ProjectsLabelRemoved", "__w.chain(['.pj-nav-item', 'Settings'], ['.pj-seg button', 'Eng'], () => { const r = () => [...document.querySelectorAll('.pj-settings .pj-item')].find((x) => x.querySelector('.title')?.textContent === 'Feature'); r().querySelector('button').click(); }, ['.c-popup-foot button', 'Remove'])", "=document.querySelector('.pj-settings .pj-item') && !document.querySelector('.c-popup') && ![...document.querySelectorAll('.pj-settings .pj-item .title')].some((x) => x.textContent === 'Feature')"),
        s("ProjectsLabelBack", "__w.chain(() => document.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true })))", "=[...document.querySelectorAll('.pj-settings .pj-item .title')].some((x) => x.textContent === 'Feature') && document.querySelector('.c-toast:last-child').textContent === 'Undone'"),
        // three issues of one project picked with their boxes, all changed from the panel; the
        // right click acts on the picked ones, or on the one pressed
        s("ProjectsPicked", "__w.chain(['.pj-nav-item', 'Issues'], () => __w.filtered('project:\"Gate service\"', () => { const b = document.querySelectorAll('.pj-pick-box'); b[1].click(); document.querySelectorAll('.pj-pick-box')[3].dispatchEvent(new MouseEvent('click', { shiftKey: true, bubbles: true })); }))", "=document.querySelector('.pj-picked strong')?.textContent === '3 issues' && document.querySelectorAll('.pj-row.picked').length === 3 && ['Status', 'Priority', 'Assignee', 'Labels', 'Estimate', 'Cycle', 'Project', 'Milestone', 'Due date'].every((n) => document.querySelectorAll(`.pj-picked button[data-prop=\"${n}\"]`).length === 1) && document.querySelector('.pj-picked [data-prop=Project]').ariaLabel === 'Project: Gate service' && document.querySelector('.pj-picked .pj-delete')"),
        s("ProjectsPickedSet", "__w.click('.pj-picked [data-prop=Priority]'); setTimeout(() => __w.click('.c-picker [role=option]', 'Urgent'), 300)", "=!document.querySelector('.c-picker') && document.querySelectorAll('.pj-row.picked').length === 3 && [...document.querySelectorAll('.pj-row.picked .prio')].every((p) => p.querySelector('.p1')) && document.querySelector('.pj-picked [data-prop=Priority]').ariaLabel === 'Priority: Urgent'"),
        s("ProjectsRightClick", "document.querySelector('.pj-row.picked').dispatchEvent(new MouseEvent('contextmenu', { button: 2, clientX: 700, clientY: 300, bubbles: true, cancelable: true }))", "=document.querySelector('.c-menu') && !document.querySelector('.c-menu').textContent.includes('Open') && document.activeElement?.textContent.startsWith('Status')"),
        s("ProjectsRightClickOne", "(() => { const r = [...document.querySelectorAll('.pj-row:not(.picked)')][5]; __w.one = r.dataset.id; r.dispatchEvent(new PointerEvent('pointerdown', { button: 2, bubbles: true })); r.dispatchEvent(new MouseEvent('contextmenu', { button: 2, clientX: 700, clientY: 300, bubbles: true, cancelable: true })); __w.click('.c-menu button', 'Delete'); })()", "=!document.querySelector('.c-menu') && !document.querySelector(`.pj-row[data-id=\"${__w.one}\"]`) && document.querySelector('.c-toast:last-child button')?.textContent === 'Undo' && !document.querySelector('.pj-picked')"),
        s("ProjectsRightClickBack", "document.querySelector('.c-toast:last-child button').click()", "=Boolean(document.querySelector(`.pj-row[data-id=\"${__w.one}\"]`))"),
        // a person's first look: no team yet, one made, its first issue
        s("ProjectsEmpty", "__w.world({ projectsEmpty: true }).then(() => import('./app.js')).then((m) => m.go('projects', { place: { kind: 'mine' } }))", "=document.querySelector('.pj-first h2')?.textContent === 'Start a team' && !document.querySelector('.pj-row')"),
        s("ProjectsFirstTeam", "__w.click('.pj-first c-button button', 'New team'); setTimeout(() => { __w.type('.c-veil .pj-form input', 'House'); __w.click('.c-veil c-button button', 'Create team'); }, 400)", "=document.querySelector('.pj-title')?.textContent === 'House · Issues' && !document.querySelector('.c-veil')"),
        s("ProjectsFirstIssue", "document.querySelector('.pj-new').click(); setTimeout(() => { __w.type('.pj-in-title', 'Bleed the radiators'); __w.click('.c-veil c-button button', 'Create'); }, 400)", "=document.querySelector('.c-toast:last-child')?.textContent === 'HOU-1 made' && [...document.querySelectorAll('.pj-row')].some((r) => r.textContent.includes('Bleed the radiators')) && !document.querySelector('.c-veil')"),
        s("ProjectsLeft", "__w.world({ projectsEmpty: false }).then(() => import('./app.js')).then((m) => m.go('home'))", "=document.querySelector('.home-page')"),
        // the team last looked at is no more: one's own issues, and no error
        s("ProjectsTeamGone", "document.querySelectorAll('.c-toast').forEach((t) => t.remove()); import('./app.js').then((m) => m.go('projects'))", "=document.querySelector('.pj-row') && !document.querySelector('.pj-title').textContent.includes('House') && !document.querySelector('.c-toast') && !document.querySelector('.pj-broken')"),
        s("ProjectsTeamGoneLeft", "__w.click('c-header .home')", ".home-page .apps"),
        // Computers (docs/design/compute.md): the cards with what each is
        // doing now and Trash, never a game server; New computer in a popup
        // over the blurred page with the header still working, the room of
        // each choice; a new one with its Connect, Now and Activity, up a
        // moment after; reset, stopped, to Trash, purged
        // the app just started, every ask 800 ms away: the last numbers at
        // once with their age, and the box's own after one ask, never
        // behind the controller's list
        s("ComputersFirstNumber", "__w.world({ netSlow: 800 }).then(async () => { const m = await import('./app.js'); const f = window.__cpFirst = { any: -1, fresh: -1 }; const t = performance.now(); m.go('computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); const said = c?.querySelector('.cp-bar-head .mono')?.textContent; const ms = performance.now() - t; if (f.any < 0 && /\\d%/.test(said ?? '')) { f.any = ms; f.age = c.querySelector('.cp-spec').textContent; } if (f.fresh < 0 && /^2\\d%/.test(said ?? '')) { f.fresh = ms; f.after = c.querySelector('.cp-spec').textContent; } if (f.fresh < 0 && ms < 6000) requestAnimationFrame(look); }; look(); })", "=(window.__note = `first number ${Math.round(window.__cpFirst?.any)} ms, fresh ${Math.round(window.__cpFirst?.fresh)} ms`) && window.__cpFirst.any >= 0 && window.__cpFirst.any < 300 && window.__cpFirst.age.endsWith('3 min ago') && window.__cpFirst.fresh < 1500 && !window.__cpFirst.after.includes('ago')"),
        // an idle machine is under 1%, never 0; a number its box did not
        // give is unknown, never 0
        s("ComputersIdle", "__w.world({ netSlow: 0, computersCpu: 0.003 }).then(() => import('./app.js')).then((m) => m.go('computer', { id: '0123456789abcdef' }))", "=document.querySelector('.cp-now .cp-bar-head .mono')?.textContent === 'under 1%' && document.querySelector('.cp-now .cp-track').ariaValueText === 'under 1%'"),
        s("ComputersUnknown", "__w.world({ computersCpu: 'unknown' }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-bar-head .mono')?.textContent === 'unknown' && !document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-track').hasAttribute('aria-valuenow')"),
        s("ComputersKnownAgain", "__w.world({ computersCpu: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=(() => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'), now = c?.querySelector('.cp-bar-head .mono').textContent; return /^\\d+%$/.test(now) && Number(c.querySelector('.cp-track').ariaValueNow) > 0; })()"),
        // the app just started and dev's box a second and a half from an answer,
        // dev working at 30%, then idle: every word its CPU says on the way,
        // with its age, is the last known one, 30%, then a little; never a 0
        // nor nothing while the box is waited for
        s("ComputersSlowBox", "__w.world({ computersBoxSlow: 1500, computersCpu: 0.3 }).then(async () => { const m = await import('./app.js'); (await import('./screens/computers/computers.js')).forgetSession(); const f = window.__cpSlow = { said: [] }; const t = performance.now(); m.go('computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); if (c) { const now = `${c.querySelector('.cp-bar-head .mono').textContent}${c.querySelector('.cp-spec').textContent.endsWith(' ago') ? ', ' + c.querySelector('.cp-spec').textContent.split(' · ').pop() : ''}`; if (f.said.at(-1)?.now !== now) f.said.push({ now, ms: Math.round(performance.now() - t) }); if (now === '30%' && !f.idle) { f.idle = true; __w.world({ computersCpu: 0.004 }); } } if (!f.over && performance.now() - t < 20000) requestAnimationFrame(look); }; look(); })", "=(() => { const f = window.__cpSlow, [a, b, c, more] = f?.said ?? []; window.__note = (f?.said ?? []).map((x) => `${x.now} at ${x.ms} ms`).join(', then '); if (!c) return false; f.over = true; return a.now === '61%, 3 min ago' && a.ms < 300 && b.now === '30%' && b.ms >= 1500 && b.ms < 2000 && c.now === 'under 1%' && !more; })()"),
        // the way a person does it: the app just started, Computers clicked at
        // home half a second before the app is connected, its box 700 ms from
        // an answer. The last numbers at once with their age, the first new
        // ones within two seconds, a second look soon after
        s("ComputersJustStarted", "__w.world({ computersBoxSlow: 700, computersCpu: 0.3 }).then(async () => { const m = await import('./app.js'); m.go('home'); (await import('./screens/computers/computers.js')).forgetSession(); await new Promise((r) => setTimeout(r, 400)); await __w.world({ computersConnect: 500 }); const f = window.__cpStart = { said: [] }; const t = performance.now(); __w.click('.home-page .app', 'Computers'); const look = () => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'); if (c) { const old = c.querySelector('.cp-spec').textContent, now = `${c.querySelector('.cp-bar-head .mono').textContent}${old.endsWith(' ago') ? ', ' + old.split(' · ').pop() : ''}`; if (f.said.at(-1)?.now !== now) f.said.push({ now, ms: Math.round(performance.now() - t) }); if (now === '30%' && !f.next) { f.next = true; __w.world({ computersCpu: 0.42 }); } } if (!f.over && performance.now() - t < 20000) requestAnimationFrame(look); }; look(); })", "=(() => { const f = window.__cpStart, [a, b, c, more] = f?.said ?? []; window.__note = (f?.said ?? []).map((x) => `${x.now} at ${x.ms} ms`).join(', then '); if (!c) return false; f.over = true; return a.now === '61%, 3 min ago' && a.ms < 300 && b.now === '30%' && b.ms < 2000 && c.now === '42%' && c.ms - b.ms < 4500 && !more; })()"),
        // the box's own number again, not the 42% made up for the step before
        s("ComputersQuickBox", "__w.world({ computersBoxSlow: 0, computersCpu: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=(() => { const c = document.querySelector('.cp-card[data-id=\"0123456789abcdef\"]'), now = c?.querySelector('.cp-bar-head .mono').textContent; return /^\\d+%$/.test(now) && now !== '42%' && Number(c.querySelector('.cp-track').ariaValueNow) > 0; })()"),
        // the app just started, the controller not answering: the cards
        // from the list kept on this device, at once; then its failure said
        // on the page with the cards kept
        s("ComputersFromKept", "__w.world({ computersHang: true }).then(async () => { const m = await import('./app.js'); window.__cpAt = -1; const t = performance.now(); m.go('computers'); const look = () => { if (document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2) window.__cpAt = performance.now() - t; else if (performance.now() - t < 3000) requestAnimationFrame(look); }; look(); })", "=window.__cpAt >= 0 && window.__cpAt < 300"),
        s("ComputersFailed", "__w.world({ computersFail: 'the controller did not answer', computersHang: false })", "=document.querySelector('.cp-page .cp-error')?.textContent.includes('the controller did not answer') && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("ComputersAnswered", "__w.world({ computersFail: null }).then(() => import('./app.js')).then((m) => m.go('computers'))", "=!document.querySelector('.cp-page .cp-error:not([hidden])') && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("Computers", "", "=document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2 && ![...document.querySelectorAll('.cp-name')].some((n) => n.textContent === 'mc') && document.querySelectorAll('.cp-trash c-row').length === 1 && document.querySelector('.cp-sum')?.textContent === '1 running · 4 cores · 8 GB in use' && Number(document.querySelector('.cp-card[data-id=\"0123456789abcdef\"] .cp-track')?.ariaValueNow) > 0 && document.querySelector('.cp-card .cp-ssh code')?.textContent === 'commonty computer ssh dev'"),
        // drawn from what is kept, then the controller's answer a moment
        // later: the card in focus and a Purge asked about are as they were
        s("ComputersStay", "__w.world({ netSlow: 800 }).then(() => import('./app.js')).then((m) => { m.go('computers'); const c = window.__card = document.querySelector('.cp-card:not(.cp-add)'); c.focus(); document.querySelector('.cp-trash').open = true; __w.click('.cp-trash c-row .act', 'Purge'); window.__stay = null; setTimeout(() => { window.__stay = [c.isConnected, document.activeElement === c, [...document.querySelectorAll('.cp-trash c-row .act')].some((b) => b.textContent === 'Keep')].join(); }, 1500); })", "=window.__stay === 'true,true,true'"),
        // the same of a computer's page and its open menu; the terminal of one
        // that does not run is not offered
        s("ComputerMenuStays", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); const more = document.querySelector('.cp-more'); setTimeout(() => __w.click('.cp-more button'), 200); window.__stay = null; setTimeout(() => { window.__stay = Boolean(document.querySelector('.c-menu')) && more.isConnected; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true })); }, 2000); })", "=window.__stay === true && [...document.querySelectorAll('.cp-connect button')].some((b) => b.textContent === 'Open terminal' && !b.disabled)"),
        s("ComputerStopped", "__w.world({ netSlow: 0 }).then(() => import('./app.js')).then((m) => { m.go('computers'); setTimeout(() => __w.click('.cp-card .cp-name', 'ci'), 300); })", "=document.querySelector('.cp-one h1')?.textContent === 'ci' && [...document.querySelectorAll('.cp-connect button')].some((b) => b.textContent === 'Open terminal' && b.disabled)"),
        s("ComputersAgain", "import('./app.js').then((m) => m.go('computers'))", ".cp-page .cp-new-btn"),
        s("ComputerNewPopup", "__w.click('.cp-page .cp-new-btn')", "=(() => { const h = document.querySelector('c-header').getBoundingClientRect(); const top = document.elementFromPoint(h.left + h.width / 2, h.top + h.height / 2); return document.querySelector('.c-veil .c-popup h2')?.textContent === 'New computer' && document.querySelector('.cp-limit')?.textContent === 'up to 28 cores · 120 GB on home2' && !document.querySelector('.cp-new .cp-warn').hidden && document.querySelector('c-header').contains(top) && getComputedStyle(document.querySelector('.c-veil')).backdropFilter.includes('blur'); })()"),
        s("ComputerNewMine", "__w.click('.cp-new c-choice .opt', 'My hardware only')", "=document.querySelector('.cp-limit')?.textContent === 'up to 6 cores · 24 GB on home3' && document.querySelector('.cp-new .cp-warn').hidden && document.querySelector('.cp-foot-sum')?.textContent === 'NixOS · 2 cores · 4 GB · 32 GB disk'"),
        s("ComputerNewClosed", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=!document.querySelector('.c-veil')"),
        s("ComputerNew", "__w.click('.cp-page .cp-add'); setTimeout(() => { __w.type('.cp-newname input', 'build'); const n = document.querySelectorAll('.cp-amount input[type=number]'); n[0].value = '3.5'; n[0].dispatchEvent(new Event('change', { bubbles: true })); n[2].value = '64'; n[2].dispatchEvent(new Event('change', { bubbles: true })); __w.click('.c-popup-foot button', 'Create'); }, 200)", "=document.querySelector('.cp-one h1')?.textContent === 'build' && document.querySelector('.cp-one .cp-spec')?.textContent === 'NixOS · 3.5 cores · 4 GB · on home2' && document.querySelector('.cp-cmd code')?.textContent === '$ commonty computer ssh build' && document.querySelector('.cp-addr')?.textContent === 'build.david.internal' && document.querySelector('.cp-one .cp-warn') && !document.querySelector('.c-veil')"),
        s("ComputerRunning", "setTimeout(() => { __w.click('.cp-one .cp-back button'); setTimeout(() => __w.click('.cp-card .cp-name', 'build'), 300); }, 1600)", "=document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running · ') && [...document.querySelectorAll('.cp-now .cp-bar-head .mono')].some((m) => m.textContent === '6 of 16 GB') && document.querySelectorAll('.cp-activity li').length === 5 && document.querySelector('.cp-activity li .what')?.textContent === 'Connected from this device'"),
        s("ComputerTerminal", "__w.click('.cp-connect button', 'Open terminal'); window.__busy = document.querySelector('.cp-connect button[aria-busy=true]')?.textContent", "=window.__busy === 'Open terminal' && !document.querySelector('.cp-connect button').disabled && !document.querySelector('.c-toast.error')"),
        // no terminal opened: said, never nothing
        s("ComputerTerminalFails", "__w.world({ computerRefuses: true }).then(() => __w.click('.cp-connect button', 'Open terminal'))", "=document.querySelector('.c-toast.error:last-child') && document.querySelector('.c-toast:last-child').textContent.startsWith('Could not open a terminal: No terminal opened') && !document.querySelector('.cp-connect button').disabled"),
        // no terminal program here: in the app, whatever the setting says
        s("ComputerTerminalNone", "__w.world({ noTerminal: true }).then(() => { window.__cpTerm = document.querySelector('.cp-one h1').textContent; __w.click('.cp-connect button', 'Open terminal'); })", "=document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$')"),
        s("ComputerTerminalNoneOver", "__w.world({ noTerminal: false }).then(() => __w.click('.cp-term-head c-button button', 'Close terminal'))", "=document.querySelector('.cp-one h1')?.textContent === window.__cpTerm"),
        // Computers' own settings, over the window's width: what a new computer
        // starts with, kept and in the form; the terminal, a window on the
        // desktop until changed, and this device's key; the allowance and what
        // takes of it, a game server and a chip-in too
        s("ComputersSettings", "import('./app.js').then((m) => { m.go('computers'); __w.click('.cp-top c-button button', 'Computers settings'); })", "=document.querySelector('.cp-start')?.textContent === 'NixOS · 2 cores · 4 GB · 32 GB disk' && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersStartsKept", "(() => { const n = document.querySelectorAll('.cp-sects .cp-amount input[type=number]'); n[0].value = '3.5'; n[0].dispatchEvent(new Event('change', { bubbles: true })); __w.click('.cp-sects c-choice .opt', 'My hardware only'); setTimeout(() => import('./app.js').then((m) => { m.go('computers'); m.go('computersSettings'); __w.click('.cp-starts c-button button', 'New computer'); }), 900); })()", "=document.querySelector('.cp-start')?.textContent === 'NixOS · 3.5 cores · 4 GB · 32 GB disk' && document.querySelector('.c-popup .cp-foot-sum')?.textContent === 'NixOS · 3.5 cores · 4 GB · 32 GB disk' && document.querySelector('.c-popup .cp-limit').textContent.endsWith('on home3')"),
        s("ComputersAllowance", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); __w.click('.cp-set c-sidenav button', 'Allowance')", "=[...document.querySelectorAll('.cp-meters .cp-bar-head .mono')].map((m) => m.textContent).join() === '9 cores used · 0.5 cores free,15 GB used · 1 GB free' && [...document.querySelectorAll('.cp-takes .title .text')].map((x) => x.textContent).join() === 'dev,build,valley,craft' && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersAccess", "__w.click('.cp-set c-sidenav button', 'Access')", "=document.querySelector('.cp-set c-select')?.value === 'own' && document.querySelector('.cp-copied .meta')?.textContent.startsWith('SHA256:') && document.querySelectorAll('.cp-set .cp-wide c-row').length >= 2 && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputersSettingsHere", "(() => { const c = document.querySelector('.cp-set c-select'), i = c.querySelector('select') ?? c; i.value = 'here'; i.dispatchEvent(new Event('change', { bubbles: true })); })()", "=document.querySelector('.cp-set c-select')?.value === 'here'"),
        // one computer's: its size as its box says, in full; where it runs; how
        // to reach it, and the way back to its page
        s("ComputerSettings", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); setTimeout(() => __w.click('.cp-acts c-button button', 'Settings'), 300); })", "=[...document.querySelectorAll('.cp-part > b')].map((b) => b.textContent).join() === '4 cores,8 GB,16 GB,48 GB' && document.querySelector('.cp-parts').textContent.includes('6 GB used') && document.querySelector('.cp-set').textContent.includes('home2') && (() => { const p = document.querySelector('.cp-set > .page').getBoundingClientRect(), r = [...document.querySelectorAll('.cp-sects .card')].map((c) => c.getBoundingClientRect()); return Math.max(...r.map((x) => x.right)) > p.right - 80 && Math.min(...r.map((x) => x.left)) < p.left + 80; })()"),
        s("ComputerSettingsSame", "__w.click('.cp-made c-button button', 'New computer this size')", "=document.querySelector('.c-popup .cp-foot-sum')?.textContent === 'NixOS · 4 cores · 8 GB · 64 GB disk'"),
        s("ComputerSettingsAccess", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); __w.click('.cp-set c-sidenav button', 'Access')", "=[...document.querySelectorAll('.cp-copied .meta')].map((m) => m.textContent).slice(0, 3).join() === 'commonty computer ssh dev,dev.david.internal,david' && document.querySelectorAll('.cp-copied').length === 4"),
        // in the app's own terminal, a real shell behind it: said at a
        // terminal of the size drawn, letters in their columns, markup as
        // letters; 5 MB printed with the page alive; another page and back; a
        // lock; and its end
        s("ComputerTerminalHere", "import('./app.js').then((m) => { m.go('computer', { id: '0123456789abcdef' }); setTimeout(() => __w.click('.cp-connect button', 'Open terminal'), 300); })", "=document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$')"),
        s("ComputerTerminalTyped", "(() => { const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = \"stty size; echo '<b>中文</b>' $((6*7))\\n\"; i.dispatchEvent(new Event('input')); })()", "=(() => { const l = [...document.querySelector('.cp-terminal .c-term').querySelectorAll('.line')].map((x) => x.textContent); return l.includes('<b>中文</b> 42') && l.some((x) => /^\\d\\d \\d\\d+$/.test(x)) && !document.querySelector('.cp-terminal .c-term').querySelector('b'); })()"),
        // the way to it, as the shell there knows it: over ssh with WALK_SSHD
        s("ComputerTerminalWay", "(() => { const t = document.querySelector('.cp-terminal .c-term'); window.__t = { lines: () => [...t.querySelectorAll('.line')].map((x) => x.textContent), say: (what) => { const i = t.querySelector('textarea'); i.value = what; i.dispatchEvent(new Event('input')); } }; __t.say('echo way: ${SSH_CONNECTION:+ssh} on $(tty)\\n'); })()", "=(() => { const way = __t.lines().find((x) => /^way: (ssh )?on \\/dev\\/pts\\/\\d+$/.test(x)); window.__note = way; return Boolean(way); })()"),
        // the window narrower: the program there is told the size drawn, and
        // told again when it is back
        s("ComputerTerminalSized", "(() => { const t = document.querySelector('.cp-terminal .c-term'), fits = () => Math.floor(t.querySelector('.view').clientWidth / (t.querySelector('.size').getBoundingClientRect().width / 100)); const r = window.__sized = { wide: fits() }; t.style.width = '420px'; setTimeout(() => { r.narrow = fits(); __t.say('echo narrow $(stty size)\\n'); setTimeout(() => { t.style.width = ''; setTimeout(() => __t.say('echo wide $(stty size)\\n'), 600); }, 900); }, 600); })()", "=(() => { const of = (w) => Number(__t.lines().map((x) => x.match(new RegExp(`^${w} \\\\d+ (\\\\d+)$`))?.[1]).find(Boolean)), r = window.__sized; window.__note = `${of('narrow')} columns, then ${of('wide')}`; return r.narrow < r.wide && Math.abs(of('narrow') - r.narrow) <= 1 && Math.abs(of('wide') - r.wide) <= 1; })()"),
        s("ComputerTerminalColours", "__t.say(\"printf '\\\\033[1;31mred\\\\033[0m \\\\033[38;5;46mgreen\\\\033[0m \\\\033[4;48;2;1;2;3mpaper\\\\033[0m\\\\n'\\n\")", "=(() => { const l = [...document.querySelectorAll('.cp-terminal .c-term .line')].find((x) => x.textContent === 'red green paper'); const of = (w) => getComputedStyle([...l.querySelectorAll('span')].find((x) => x.textContent === w)); return Boolean(l) && of('red').color === 'rgb(240, 113, 103)' && Number(of('red').fontWeight) >= 600 && of('green').color === 'rgb(0, 255, 0)' && of('paper').backgroundColor === 'rgb(1, 2, 3)' && of('paper').textDecorationLine === 'underline'; })()"),
        // a word marked by two presses and copied; pasted at the shell there,
        // two lines and wide letters whole. Over when the shell asks
        // again: what is typed before that goes to the `cat` it was pasted at
        s("ComputerTerminalCopied", "(() => { __t.say(\"clear; echo 'mark-me/中文.txt beside'\\n\"); setTimeout(() => { const v = document.querySelector('.cp-terminal .c-term .view'), l = [...v.querySelectorAll('.line')].find((x) => x.textContent === 'mark-me/中文.txt beside').getBoundingClientRect(); const at = { button: 0, pointerId: 1, clientX: l.left + 20, clientY: l.top + 5, bubbles: true, cancelable: true }; v.setPointerCapture = () => {}; for (const what of ['pointerdown', 'pointerup', 'pointerdown', 'pointerup']) v.dispatchEvent(new PointerEvent(what, at)); delete v.setPointerCapture; const i = document.querySelector('.cp-terminal .c-term textarea'); const held = new DataTransfer(); i.dispatchEvent(new ClipboardEvent('copy', { clipboardData: held, bubbles: true, cancelable: true })); window.__copied = held.getData('text/plain'); __t.say('cat\\n'); setTimeout(() => { const from = new DataTransfer(); from.setData('text/plain', `one ${window.__copied}\\ntwo\\n`); i.dispatchEvent(new ClipboardEvent('paste', { clipboardData: from, bubbles: true, cancelable: true })); setTimeout(() => __t.say('\\u0004'), 500); }, 400); }, 1200); })()", "=(window.__note = JSON.stringify([window.__copied, __t.lines().filter(Boolean)])) && __t.lines().filter(Boolean).at(-1) !== 'two' && window.__copied === 'mark-me/中文.txt' && __t.lines().filter((x) => x === 'one mark-me/中文.txt').length === 2 && __t.lines().filter((x) => x === 'two').length === 2"),
        s("ComputerTerminalFlood", "(() => { const f = window.__flood = { most: 0, frames: 0, from: performance.now() }; let last = f.from; const look = (t) => { f.most = Math.max(f.most, t - last); last = t; f.frames++; if (!f.done) requestAnimationFrame(look); }; requestAnimationFrame(look); const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = \"yes 'a line of a log that a program prints and prints, 80 letters or so of it' | head -c 5000000; echo; echo flood is over\\n\"; i.dispatchEvent(new Event('input')); })()", "=(() => { const f = window.__flood, l = __t.lines(), over = l.includes('flood is over'); if (over) f.done ??= performance.now(); window.__note = `${over ? '5 MB in' : 'not over after'} ${Math.round((f.done ?? performance.now()) - f.from)} ms, ${f.frames} frames, the longest ${Math.round(f.most)} ms${over ? '' : `; at the end: ${JSON.stringify(l.filter(Boolean).slice(-4))}`}`; return over && l.length < 120; })()"),
        s("ComputerTerminalBack", "import('./app.js').then((m) => { window.__left = false; m.go('computers'); setTimeout(() => { window.__left = !document.querySelector('.cp-terminal .c-term'); m.go('computerTerminal', { id: '0123456789abcdef', name: 'dev' }); }, 300); })", "=window.__left && [...document.querySelectorAll('.cp-terminal .c-term .line')].some((x) => x.textContent === 'flood is over')"),
        // a lock: what was on it is gone, and opened again it is a new one
        s("ComputerTerminalLocked", "(() => { window.dispatchEvent(new CustomEvent('commonty-locked')); window.__termGone = !document.querySelector('.cp-term').childElementCount; import('./app.js').then((m) => m.go('computerTerminal', { id: '0123456789abcdef', name: 'dev' })); })()", "=window.__termGone && document.querySelector('.cp-terminal .c-term')?.textContent.includes('david@dev:~$') && !document.querySelector('.cp-terminal .c-term').textContent.includes('flood is over')"),
        s("ComputerTerminalOver", "(() => { const i = document.querySelector('.cp-terminal .c-term').querySelector('textarea'); i.value = 'exit\\n'; i.dispatchEvent(new Event('input')); })()", "=document.querySelector('.cp-term-over:not([hidden])')?.textContent === 'The connection was closed'"),
        s("ComputerTerminalOwn", "import('./app.js').then(async (m) => { await m.invoke('set_setting', { name: 'terminalHere', value: false }); await m.refresh(); m.go('computers'); setTimeout(() => __w.click('.cp-card .cp-name', 'build'), 300); })", "=document.querySelector('.cp-one h1')?.textContent === 'build'"),
        s("ComputerReset", "window.__asked = ''; __w.click('.cp-more button'); setTimeout(() => { __w.click('.c-menu button', 'Reset system, keep my files'); setTimeout(() => { window.__asked = document.querySelector('.c-veil .c-popup h2')?.textContent; __w.click('.c-popup-foot button', 'Reset system'); }, 200); }, 200)", "=window.__asked === 'Reset system?' && !document.querySelector('.c-veil') && !document.querySelector('.c-menu')"),
        // a restart shows at once, and as one thing (the controller's stop,
        // then start) until it runs again; the pill's every word is kept
        s("ComputerRestarting", COMPUTER_RESTART, "=window.__cp?.clicked === 'Restarting…' && window.__cp.busy === 'Restart' && document.querySelector('.cp-one .cp-pill .c-spin') && [...document.querySelectorAll('.cp-acts > button')].every((b) => b.disabled)"),
        s("ComputerRestarted", "", "=(window.__note = window.__cp.said.join(' > ')) && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running · ') && window.__cp.said[0].startsWith('Running') && window.__cp.said[1] === 'Restarting…' && window.__cp.said.slice(2).every((w) => w.startsWith('Running')) && ![...document.querySelectorAll('.cp-acts > button')].some((b) => b.disabled || b.ariaBusy)"),
        s("ComputerRestartRefused", "__w.world({ computerRefuses: true }).then(() => __w.click('.cp-acts button', 'Restart'))", "=document.querySelector('.cp-one .cp-why')?.textContent === 'Could not restart build: that box has as many orders waiting as it takes; try again later' && document.querySelector('.c-toast.error:last-child')?.textContent.startsWith('Could not restart build') && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running') && ![...document.querySelectorAll('.cp-acts > button')].some((b) => b.disabled)"),
        s("ComputerStop", "__w.click('.cp-acts button', 'Stop'); window.__cp.stopping = document.querySelector('.cp-one .cp-pill')?.textContent", "=window.__cp.stopping === 'Stopping…' && document.querySelector('.cp-one .cp-pill')?.textContent === 'Stopped' && !document.querySelector('.cp-one .cp-why') && [...document.querySelectorAll('.cp-acts button')].every((b) => b.textContent !== 'Stop')"),
        s("ComputerStart", "__w.click('.cp-acts button', 'Start'); window.__cp.starting = document.querySelector('.cp-one .cp-pill')?.textContent", "=window.__cp.starting === 'Starting…' && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running') && [...document.querySelectorAll('.cp-acts > button')].some((b) => b.textContent === 'Stop' && !b.disabled)"),
        s("ComputerTrash", "__w.click('.cp-more button'); setTimeout(() => { __w.click('.c-menu button', 'Delete'); setTimeout(() => __w.click('.c-popup-foot button.danger', 'Delete'), 200); }, 200)", "=document.querySelectorAll('.cp-trash c-row').length === 2 && document.querySelectorAll('.cp-page .cp-card:not(.cp-add)').length === 2"),
        s("ComputerPurge", "document.querySelector('.cp-trash').open = true; __w.click('.cp-trash c-row .act', 'Purge'); setTimeout(() => __w.click('.cp-trash c-row .act.danger', 'Purge'), 200)", "=document.querySelectorAll('.cp-trash c-row').length === 1"),
        // Pages (docs/design/pages.md): what two Playwright scripts checked under a browser that
        // nothing ran (and CI has none): the page tree, typing and its Markdown shortcuts, the slash
        // menu, the Enter key, bold on a selection, edits that name their page, a database in its views,
        // comments, history, embeds, search, Settings, a shared space showing only its own pages, and
        // what could not be taken said. The pages command's rules are the app's (walk_pages.rs)
        still("PagesOn", "__w.world({ pages: true }).then(() => import('./app.js')).then((m) => m.refresh().then(() => m.go('home')))", ".apps .app[data-key=pages]", "Pages is on Home before it is used, as every app is"),
        s("PagesOpen", "__w.click('.apps .app[data-key=pages]')", "=[...document.querySelectorAll('.pages-side .leaf .label')].map((l) => l.textContent).join() === 'Welcome,Costs,Family trip' && [...document.querySelectorAll('.pages-side .pghead > span:first-child')].map((h) => h.textContent).join() === 'Private,ourfamily'"),
        s("PagesBlocks", "window.__n = document.querySelectorAll('.pages-screen .blk').length", "=window.__n === 5 && document.querySelector('.pages-screen .pline .pinside')?.textContent === 'Reno plan' && document.querySelector('.pages-screen .ptitle')?.textContent === 'Welcome' && document.querySelector('.pages-screen .blk.todo .tick') && document.querySelector('.pages-screen .blk .txt.h2')?.textContent === 'Hello'"),
        // another device goes on in the open page: without the cursor in it, with it, at a key, and with a block of its own
        s("PagesCame", "document.activeElement?.blur(); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'set_text', block: 'w2', text: 'First line, on the phone' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=[...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'First line, on the phone')"),
        s("PagesCameCursor", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent.startsWith('First line')); t.focus(); getSelection().collapse(t.firstChild, 10); })(); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'set_text', block: 'w2', text: 'The First line, on the phone' }, { do: 'set_text', block: 'w2', text: 'The First line here, on the phone' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=[...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'The First line here, on the phone') && document.activeElement.textContent.startsWith('The First') && getSelection().anchorOffset === 14 && getSelection().isCollapsed"),
        s("PagesCameKey", "(() => { const t = document.activeElement; t.textContent = t.textContent.slice(0, 14) + 's' + t.textContent.slice(14); t.dispatchEvent(new Event('input', { bubbles: true })); })(); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'add_block', after: 'w2', new: 'o1', type: 'text' }, { do: 'set_text', block: 'o1', text: 'A block from the phone' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=[...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'The First lines here, on the phone') && [...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'A block from the phone') && document.activeElement?.textContent === 'The First lines here, on the phone'"),
        s("PagesCameWord", "(() => { const t = document.activeElement; t.dispatchEvent(new CompositionEvent('compositionstart', { bubbles: true })); window.__word = null; setTimeout(() => { window.__word = document.activeElement?.textContent; }, 1200); })(); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'set_text', block: 'w2', text: 'First line' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=window.__word === 'The First lines here, on the phone'"),
        s("PagesCameWordDone", "document.activeElement.dispatchEvent(new CompositionEvent('compositionend', { bubbles: true }))", "=[...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'First line')"),
        s("PagesCameGone", "window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'delete_block', block: 'o1' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=[...document.querySelectorAll('.pages-screen .blk .txt')].length === 4 && document.activeElement?.textContent === 'First line'"),
        // a Markdown shortcut typed at the start of a block makes it a list item
        s("PagesShortcut", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'Scratch'); t.focus(); t.textContent = '- item'; t.dispatchEvent(new Event('input', { bubbles: true })); })()", "=!!document.querySelector('.pages-screen .blk.bullet') && document.querySelector('.pages-screen .blk.bullet .txt')?.textContent === 'item'"),
        // the hint stands in the one empty line the cursor is in, and goes with it
        s("PagesHint", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')]; window.__hint = t.at(-1); const shows = (x) => getComputedStyle(x, '::before').content; window.__h1 = shows(window.__hint); window.__others = t.slice(0, -1).filter((x) => shows(x).includes('/')).length; t[0].focus(); window.__h2 = shows(window.__hint); })()", "=window.__h1.includes('Type / for commands') && !window.__h2.includes('/') && window.__others === 0"),
        s("PagesHintGone", "(() => { window.__hint.focus(); window.__hint.dispatchEvent(new KeyboardEvent('keydown', { key: 'Backspace', bubbles: true, cancelable: true })); })()", "=!window.__hint.isConnected"),
        // "/" opens the block menu, narrowed by what follows; Enter takes the first
        s("PagesSlash", "(() => { const t = document.querySelector('.pages-screen .blk.bullet .txt'); t.focus(); t.textContent = '/head'; t.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pages-screen .slash button')?.textContent.startsWith('Heading 1') && document.querySelectorAll('.pages-screen .slash button').length === 3"),
        s("PagesSlashPick", "document.querySelector('.pages-screen .blk.bullet .txt').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelectorAll('.pages-screen .blk.h1').length === 1 && !document.querySelector('.pages-screen .slash')"),
        // Ctrl+Z takes back what was typed for the menu and the choice at once, with the cursor there; Ctrl+Shift+Z makes it again
        s("PagesUndo", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true }))", "=document.querySelector('.pages-screen .blk.bullet .txt')?.textContent === 'item' && !document.querySelector('.pages-screen .blk.h1') && document.activeElement === document.querySelector('.pages-screen .blk.bullet .txt')"),
        s("PagesRedo", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Z', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true }))", "=document.querySelectorAll('.pages-screen .blk.h1').length === 1 && !document.querySelector('.pages-screen .blk.bullet')"),
        // and by another word for it: a checkbox is the line "[]" makes
        s("PagesSlashWord", "(() => { __w.click('.pages-screen .tail'); const t = window.__box = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/checkbox'; t.dispatchEvent(new Event('input', { bubbles: true })); window.__ticks = document.querySelectorAll('.pages-screen .blk .tick').length; })()", "=document.querySelector('.pages-screen .slash button span')?.textContent === 'Checkbox'"),
        s("PagesSlashWordPick", "window.__box.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelectorAll('.pages-screen .blk .tick').length === window.__ticks + 1 && !document.querySelector('.pages-screen .slash')"),
        // Enter in the middle of a block splits it
        s("PagesEnter", "(() => { window.__n = document.querySelectorAll('.pages-screen .blk').length; const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'Hello'); t.focus(); getSelection().collapse(t.firstChild, 2); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.querySelectorAll('.pages-screen .blk').length === window.__n + 1 && [...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'He') && [...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'llo')"),
        // Ctrl+B on a selection marks it bold, the same again takes it off
        s("PagesBold", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line'); t.focus(); const r = document.createRange(); r.selectNodeContents(t); const g = getSelection(); g.removeAllRanges(); g.addRange(r); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })); })()", "=document.querySelector('.pages-screen .blk .txt b')?.textContent === 'First line'"),
        s("PagesBoldOff", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line'); t.focus(); const r = document.createRange(); r.selectNodeContents(t); const g = getSelection(); g.removeAllRanges(); g.addRange(r); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'b', ctrlKey: true, bubbles: true, cancelable: true })); })()", "=!document.querySelector('.pages-screen .blk .txt b') && [...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'First line')"),
        // with nothing chosen it is what is typed next that is bold, and only that; seen in the same moment
        s("PagesBoldNext", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line'); t.focus(); const g = getSelection(); g.selectAllChildren(t); g.collapseToEnd(); const key = (k) => t.dispatchEvent(new KeyboardEvent('keydown', { key: k, ctrlKey: true, bubbles: true, cancelable: true })); key('b'); document.execCommand('insertText', false, ' and'); window.__next = t.querySelector('b')?.textContent; key('b'); document.execCommand('insertText', false, ' more'); window.__next += '|' + t.textContent; })()", "=window.__next === ' and|First line and more' && [...document.querySelectorAll('.pages-screen .blk .txt b')].map((x) => x.textContent).join() === ' and'"),
        // the app has it so too: what it reads out is what is seen
        s("PagesBoldKept", "setTimeout(() => window.__TAURI__.core.invoke('pages', { action: { do: 'open' } }).then((o) => window.__TAURI__.core.invoke('pages', { action: { do: 'read', page: o.last } })).then((r) => { window.__spans = r.blocks.find((b) => b.text === 'First line and more')?.spans; }), 300)", "=JSON.stringify(window.__spans?.map((x) => [x.text, x.marks.join()])) === JSON.stringify([['First line', ''], [' and', 'bold'], [' more', '']])"),
        // the bar over chosen words, whole on the screen: a mark, a colour and a link by pressing
        s("PagesBar", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line and more'); t.focus(); const g = getSelection(); g.selectAllChildren(t); })()", "=(() => { const b = document.querySelector('.editor-bar'); if (!b) return false; const r = b.getBoundingClientRect(); return r.left >= 0 && r.top >= 0 && r.right <= document.documentElement.clientWidth && r.bottom <= innerHeight && [...b.querySelectorAll('c-iconbutton button')].map((x) => x.ariaLabel.split(' (')[0]).join() === 'Bold,Italic,Underline,Strike through,Code,Link,Colour'; })()"),
        s("PagesBarMark", "setTimeout(() => { document.querySelectorAll('.editor-bar c-iconbutton button')[1].click(); }, 400)", "=document.querySelector('.pages-screen .blk .txt i')?.textContent === 'First line' && document.querySelectorAll('.editor-bar c-iconbutton button')[1].ariaPressed === 'true' && getSelection().toString() === 'First line and more'"),
        s("PagesBarTone", "setTimeout(() => { document.querySelectorAll('.editor-bar c-iconbutton button')[6].click(); setTimeout(() => document.querySelector('.c-popover c-tones .words .t-red').click(), 200); }, 400)", "=!document.querySelector('.c-popover') && document.querySelectorAll('.pages-screen .blk .txt .t-red').length === 3"),
        s("PagesBarLink", "setTimeout(() => { document.querySelectorAll('.editor-bar c-iconbutton button')[5].click(); setTimeout(() => { const f = document.querySelector('.editor-link c-field'); f.value = 'javascript:alert(1)'; __w.click('.editor-link c-button button', 'Link'); window.__refused = !document.querySelector('.editor-link c-notice').hidden; f.value = 'example.com'; __w.click('.editor-link c-button button', 'Link'); }, 200); }, 400)", "=window.__refused && !document.querySelector('.editor-link') && document.querySelector('.pages-screen .blk .txt a')?.dataset.to === 'https://example.com' && !document.querySelector('.pages-screen .blk .txt a').hasAttribute('href')"),
        // what the line is, from the bar; then all of it as it was
        s("PagesBarTurn", "setTimeout(() => { __w.click('.editor-bar c-button button'); setTimeout(() => { window.__turns = [...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join(); __w.click('.c-menu button', 'Heading 3'); }, 200); }, 400)", "=window.__turns === 'Text,Heading 1,Heading 2,Heading 3,Checkbox,Bulleted list,Numbered list,Toggle,Quote,Callout,Code' && [...document.querySelectorAll('.pages-screen .blk .txt.h3')].some((x) => x.textContent === 'First line and more')"),
        s("PagesBarGone", "(() => { const t = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line and more'); t.focus(); getSelection().selectAllChildren(t); window.__bar = false; const go = () => { if (!document.querySelector('.editor-bar')) return setTimeout(go, 20); window.__bar = true; document.execCommand('insertText', false, 'First line'); getSelection().collapseToEnd(); }; go(); })()", "=window.__bar && !document.querySelector('.editor-bar')"),
        // a tick is whole inside its box, which is as large as it says
        s("PagesTick", "document.querySelector('.pages-screen .blk.todo .tick input').click()", "=(() => { const i = document.querySelector('.pages-screen .blk.todo .tick input'), r = i.getBoundingClientRect(), m = getComputedStyle(i, '::after'); return i.checked && r.width === 18 && r.height === 18 && m.opacity === '1' && parseFloat(m.left) + parseFloat(m.width) + 6 <= 18 && getComputedStyle(i).webkitAppearance === 'none' && getComputedStyle(document.querySelector('.pages-screen .blk.todo .txt')).textDecorationLine === 'line-through'; })()"),
        // a click on the box leaves the cursor in its line, wherever it was: Enter makes the next one
        s("PagesTickEnter", "(() => { const other = [...document.querySelectorAll('.pages-screen .blk .txt')].find((x) => x.textContent === 'First line'); other.focus(); getSelection().selectAllChildren(other); const line = window.__line = document.querySelector('.pages-screen .blk.todo'), i = line.querySelector('.tick input'); window.__boxes = document.querySelectorAll('.pages-screen .blk.todo').length; for (const n of [1, 2]) { i.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'mouse' })); i.click(); } window.__in = document.activeElement === line.querySelector('.txt') && getSelection().isCollapsed; document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=window.__in && document.querySelectorAll('.pages-screen .blk.todo').length === window.__boxes + 1 && document.activeElement.closest('.blk.todo') && document.activeElement.textContent === '' && [...document.querySelectorAll('.pages-screen .blk .txt')].some((x) => x.textContent === 'First line')"),
        s("PagesTickBack", "__w.click('.pages-screen .pmenu button', 'Undo')", "=document.querySelectorAll('.pages-screen .blk.todo').length === window.__boxes"),
        // what the window sent: every batch of edits names its page
        s("PagesSent", "setTimeout(() => window.__TAURI__.core.invoke('pages', { action: { do: 'walk_sent' } }).then((r) => { window.__sent = r; }), 300)", "=window.__sent?.length > 0 && window.__sent.every((b) => b.page && b.edits > 0) && window.__sent.some((b) => b.kinds.includes('mark')) && window.__sent.some((b) => b.kinds.includes('split'))"),
        // the page's menu opens from its corner at every size, whole on the screen, with the keys, and holds all its actions
        s("PagesMenu", "document.querySelector('.pages-screen .pmenu-open').click()", "=(() => { const m = document.querySelector('.pages-screen .pmenu'), r = m.getBoundingClientRect(); return !m.hidden && r.width > 0 && r.left >= 0 && r.right <= document.documentElement.clientWidth && m.querySelector('.pmenu-note').textContent === 'Private' && [...m.querySelectorAll('button')].map((b) => b.textContent).join() === 'Undo,Redo,Comments,History,Duplicate,Move to,Copy link,Export,Keep on this device,Import,Delete' && document.activeElement?.textContent === 'Undo'; })()"),
        s("PagesMenuKeys", "for (const key of ['ArrowDown', 'End', 'ArrowDown', 'ArrowUp']) document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true, cancelable: true })); window.__at = document.activeElement.textContent; document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))", "=window.__at === 'Delete' && document.querySelector('.pages-screen .pmenu').hidden && document.activeElement?.className === 'pmenu-open'"),
        // kept on this device, said by the menu as it opens, and let go of
        s("PagesKeep", "document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Keep on this device'); setTimeout(() => document.querySelector('.pages-screen .pmenu-open').click(), 300)", "=[...document.querySelectorAll('.pages-screen .pmenu:not([hidden]) button')].some((b) => b.textContent === 'Stop keeping on this device')"),
        s("PagesLetGo", "__w.click('.pmenu button', 'Stop keeping on this device'); setTimeout(() => document.querySelector('.pages-screen .pmenu-open').click(), 300)", "=[...document.querySelectorAll('.pages-screen .pmenu:not([hidden]) button')].some((b) => b.textContent === 'Keep on this device')"),
        s("PagesLetGoShut", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))", "=document.querySelector('.pages-screen .pmenu').hidden"),
        // Export is one entry: a window asks for the format, and whether the pages inside go along
        s("PagesExport", "document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Export')", "=[...document.querySelectorAll('.pexport c-choice .label')].map((x) => x.textContent).join() === 'PDF,HTML,Markdown' && document.querySelector('.pexport c-row')?.textContent.includes('1 page') && [...document.querySelectorAll('.c-popup-foot button')].map((b) => b.textContent).join() === 'Cancel,Export'"),
        // each goes where the person says in the system's own dialog (walk_dialog.rs is the
        // hand in it), is on the disk there, and says so. PDF is chosen when the window opens
        s("PagesExported", "__w.exported('Welcome.pdf', 'Open'); __w.click('.c-popup-foot button', 'Export')", "=!document.querySelector('.c-popup') && window.__acts.includes('OpenShow in folder') === !/Android/.test(navigator.userAgent) && window.__saved?.text.startsWith('%PDF-') && window.__saved.size > 500 && window.__opened?.how === 'export_open' && window.__opened.name === 'Welcome.pdf'"),
        // a PDF has the emoji and the letters its font lacks, drawn: its pictures are in the file
        s("PagesExportEmoji", "document.querySelectorAll('.c-toast [aria-label=Dismiss]').forEach((b) => b.click()); document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, 'Tiles \u{1F9F1}\u{1F389} Привет 日本'); __w.exported('Welcome.pdf', 'Open', 'pdf'); __w.click('.c-popup-foot button', 'Export')", "=!document.querySelector('.c-popup') && (window.__saved?.text.match(/\\/Subtype \\/Image/g) ?? []).length >= 4 && window.__saved.text.includes('<FEFFD83EDDF1>')"),
        s("PagesExportEmojiGone", "(() => { const x = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); x.focus(); getSelection().selectAllChildren(x); document.execCommand('delete'); })()", "=[...document.querySelectorAll('.pages-screen .blk .txt')].at(-1).textContent === ''"),
        s("PagesExportHtml", "__w.exported('Welcome.html', 'Show in folder', 'html'); __w.click('.c-popup-foot button', 'Export')", "=!document.querySelector('.c-popup') && window.__toasts === 1 && window.__acts.includes('OpenShow in folder') === !/Android/.test(navigator.userAgent) && /^<!doctype html>/i.test(window.__saved?.text) && window.__saved.text.includes('First line') && (/Android/.test(navigator.userAgent) || window.__opened?.how === 'export_show' && window.__opened.name === 'Welcome.html')"),
        s("PagesExportMarkdown", "__w.exported('Welcome.md', 'Open', 'markdown'); document.querySelector('.pexport c-toggle button').click(); __w.click('.c-popup-foot button', 'Export')", "=!document.querySelector('.c-popup') && window.__toasts === 1 && window.__acts.includes('OpenShow in folder') === !/Android/.test(navigator.userAgent) && window.__saved?.text.includes('# Reno plan') && window.__opened?.name === 'Welcome.md'"),
        // the dialog closed: nothing is said and the choice is still there. Then one that takes a while, and one that fails
        s("PagesExportNowhere", "document.querySelectorAll('.c-toast [aria-label=Dismiss]').forEach((b) => b.click()); document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Export'); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_export', to: 'cancel' } }).then(() => __w.click('.c-popup-foot button', 'Export'))", "=!!document.querySelector('.pexport') && document.querySelector('.c-popup-foot c-button:last-child').disabled === false && !document.querySelector('.c-toast') && document.querySelector('.pexport c-notice').hidden"),
        s("PagesExportFails", "window.__busy = false; window.__seen = setInterval(() => { if (document.querySelector('.c-popup-foot .c-spin')) { window.__busy = true; clearInterval(window.__seen); } }, 50); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_export', to: 'gone', wait: 1500 } }).then(() => __w.click('.c-popup-foot button', 'Export'))", "=window.__busy && document.querySelector('.pexport c-notice')?.textContent.trim() === 'Welcome.pdf was not saved: the folder is not there any more' && !document.querySelector('.c-popup-foot .c-spin') && !document.querySelector('.c-toast')"),
        s("PagesExportAgain", "__w.exported('Welcome.pdf', 'Open'); window.__TAURI__.core.invoke('pages', { action: { do: 'walk_export' } }).then(() => __w.click('.c-popup-foot button', 'Export'))", "=!document.querySelector('.c-popup') && window.__acts.includes('OpenShow in folder') === !/Android/.test(navigator.userAgent) && window.__saved?.text.startsWith('%PDF-')"),
        // the page's icon: the picker opens whole on the screen, finds by a word, sets the icon and takes it away
        s("PagesIcon", "document.querySelector('.pages-screen .picon').click()", "=(() => { const p = document.querySelector('.pages-screen .icopick'); if (!p) return false; const r = p.getBoundingClientRect(); return r.left >= 0 && r.right <= document.documentElement.clientWidth && p.querySelectorAll('.icotabs button').length === 9 && p.querySelectorAll('.ico').length > 1000 && p.querySelector('h3').textContent === 'Suggested' && p.querySelector('.icotabs').getBoundingClientRect().top >= p.querySelector('.icolist').getBoundingClientRect().bottom - 1 && getComputedStyle(p.querySelector('.icotabs button')).filter.includes('grayscale'); })()"),
        s("PagesIconFind", "(() => { const i = document.querySelector('.pages-screen .icofind'); i.focus(); i.value = 'rocket'; i.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pages-screen .ico')?.textContent === '\u{1F680}'"),
        s("PagesIconPick", "document.querySelector('.pages-screen .icofind').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=!document.querySelector('.pages-screen .icopick') && document.querySelector('.pages-screen .picon').textContent === '\u{1F680}' && document.querySelector('.pages-side .leaf.on .mark')?.textContent === '\u{1F680}'"),
        // what was chosen stands first the next time
        s("PagesIconRecent", "document.querySelector('.pages-screen .picon').click()", "=document.querySelector('.icopick h3')?.textContent === 'Recent' && document.querySelector('.icopick .ico')?.textContent === '\u{1F680}'"),
        s("PagesIconShut", "document.querySelector('.pages-screen .picon').click()", "=!document.querySelector('.icopick')"),
        s("PagesIconGone", "(() => { document.querySelector('.pages-screen .picon').click(); setTimeout(() => __w.click('.pages-screen .icohead button', 'Remove'), 300); })()", "=!document.querySelector('.pages-screen .icopick') && document.querySelector('.pages-screen .picon.none') && !document.querySelector('.pages-side .leaf.on .mark')"),
        // a callout with its icon, and the page's contents, which follow its headings
        s("PagesCallout", "document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, '/callout'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); document.execCommand('insertText', false, 'Mind the step')", "=document.querySelector('.blk.callout.bg-grey .txt')?.textContent === 'Mind the step' && document.querySelector('.blk.callout .picon').textContent === '\u{1F4A1}'"),
        s("PagesCalloutTone", "document.querySelector('.blk.callout > c-iconbutton button').click(); setTimeout(() => document.querySelector('.c-popover c-tones .behind .bg-blue').click(), 200)", "=!document.querySelector('.c-popover') && !!document.querySelector('.blk.callout.bg-blue')"),
        s("PagesContents", "document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, '/contents'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=[...document.querySelectorAll('.pages-screen .blk .txt:is(.h1, .h2, .h3)')].map((x) => x.textContent).filter(Boolean).join() === [...document.querySelectorAll('.ptoc button')].map((x) => x.textContent).join() && document.querySelectorAll('.ptoc button').length > 0"),
        s("PagesContentsGone", "document.querySelector('.ptoccard > c-iconbutton button').click()", "=!document.querySelector('.ptoc')"),
        // a toggle: what is typed behind it stands inside, and is out of sight when it is shut
        s("PagesToggle", "document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, '/toggle'); const key = (k) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); key('Enter'); document.execCommand('insertText', false, 'More'); key('Enter'); document.execCommand('insertText', false, 'Inside it')", "=[...document.querySelectorAll('.blk.in1 .txt')].some((x) => x.textContent === 'Inside it')"),
        s("PagesToggleShut", "document.querySelector('.blk.toggle .fold button').click()", "=document.querySelector('.blk.toggle').classList.contains('shut') && getComputedStyle(document.querySelector('.blk.toggle .fold .icon')).transform !== 'none' && document.querySelector('.blk.in1').getBoundingClientRect().height === 0 && document.querySelector('.blk.toggle .fold button').ariaLabel === 'Open'"),
        s("PagesToggleOpen", "document.querySelector('.blk.toggle .fold button').click()", "=document.querySelector('.blk.in1').getBoundingClientRect().height > 0"),
        // a heading folds what stands below it, up to the next one as big; shut, it moves with it
        s("PagesHeadingFold", "(() => { const key = (k, more) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); document.querySelector('.pages-screen .tail').click(); for (const [n, w] of [['h2', 'Walls'], ['', 'Paint them'], ['h2', 'Floors'], ['', 'Sand them']]) { if (n) { document.execCommand('insertText', false, '/' + n); key('Enter'); } document.execCommand('insertText', false, w); if (w !== 'Sand them') key('Enter'); } const h = [...document.querySelectorAll('.blk.h2')].find((r) => r.textContent.includes('Walls')); h.querySelector('.fold button').click(); })()", "=(() => { const row = (w) => [...document.querySelectorAll('.blk')].find((r) => r.querySelector('.txt')?.textContent === w); return row('Walls').classList.contains('shut') && row('Paint them').hidden && !row('Floors').hidden && !row('Sand them').hidden && row('Walls').querySelector('.fold button').ariaLabel === 'Open' && getComputedStyle(row('Walls').querySelector('.fold')).opacity === '1' && getComputedStyle(row('Walls').querySelector('.fold .icon')).transform !== 'none' && row('Walls').querySelector('.fold').getBoundingClientRect().left - row('Walls').querySelector('.txt').getBoundingClientRect().right < 12; })()"),
        s("PagesHeadingMoved", "(() => { const key = (k, more) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); [...document.querySelectorAll('.blk.h2 .txt')].find((t) => t.textContent === 'Walls').focus(); key('ArrowDown', { ctrlKey: true, shiftKey: true }); })()", "=(() => { const w = [...document.querySelectorAll('.blocks > .blk .txt')].map((t) => t.textContent); const i = w.indexOf('Floors'); return w.slice(i, i + 4).join() === 'Floors,Walls,Paint them,Sand them'; })()"),
        s("PagesHeadingOpen", "[...document.querySelectorAll('.blk.h2')].find((r) => r.textContent.includes('Walls')).querySelector('.fold button').click()", "=![...document.querySelectorAll('.blk')].find((r) => r.querySelector('.txt')?.textContent === 'Paint them').hidden"),
        // a line to another page, with its own words, and back where it stood
        s("PagesLineOut", "(() => { [...document.querySelectorAll('.blocks > .blk .txt')].find((t) => t.textContent === 'Paint them').focus(); setTimeout(() => document.querySelector('.pages-screen .pgrip button').click(), 60); setTimeout(() => __w.click('.c-menu button', 'Move to'), 350); })()", "=!!document.querySelector('.pages-pop .fcard .fname') && ![...document.querySelectorAll('.pages-pop .fname')].some((n) => ['Welcome', 'Costs'].includes(n.textContent))"),
        s("PagesLineThere", "document.querySelector('.pages-pop .fcard').click()", "=!document.querySelector('.c-popup') && ![...document.querySelectorAll('.blk .txt')].some((t) => t.textContent === 'Paint them') && [...document.querySelectorAll('.c-toast .words')].some((t) => t.textContent.startsWith('Moved to '))"),
        s("PagesLineBack", "__w.click('.c-toast:last-child button', 'Undo')", "=(() => { const w = [...document.querySelectorAll('.blocks > .blk .txt')].map((t) => t.textContent), i = w.indexOf('Walls'); return i >= 0 && w[i + 1] === 'Paint them'; })()"),
        s("PagesHeadingGone", "(async () => { const wait = (n) => new Promise((r) => setTimeout(r, n)); for (const w of ['Walls', 'Paint them', 'Floors', 'Sand them']) { [...document.querySelectorAll('.blocks > .blk .txt')].find((t) => t.textContent === w).focus(); await wait(60); document.querySelector('.pages-screen .pgrip button').click(); await wait(250); __w.click('.c-menu button', 'Delete'); await wait(100); } })()", "=![...document.querySelectorAll('.blk .txt')].some((t) => /Walls|Floors|them/.test(t.textContent))"),
        // columns side by side: made, written in, and lines taken from one to another and to one of their own
        s("PagesColumns", "(() => { const key = (k, more) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, '/columns'); key('Enter'); document.execCommand('insertText', false, 'Left'); key('ArrowDown'); document.execCommand('insertText', false, 'Right'); key('Enter'); document.execCommand('insertText', false, 'Under it'); })()", "=(() => { const c = [...document.querySelectorAll('.pages-screen .col')].map((x) => x.getBoundingClientRect()); return [...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';') === 'Left|Right+Under it' && c[0].top === c[1].top && c[0].right < c[1].left && Math.abs(c[0].width - c[1].width) < 2; })()"),
        s("PagesColumnsKept", "setTimeout(() => window.__TAURI__.core.invoke('pages', { action: { do: 'open' } }).then((o) => window.__TAURI__.core.invoke('pages', { action: { do: 'read', page: o.last } })).then((r) => { window.__cols = r.blocks.filter((b) => b.column).map((b) => b.text + b.column).join(); }), 900)", "=window.__cols === 'Left1,Right2,Under it2'"),
        s("PagesColumnKeys", "(() => { const key = (k, more) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); const line = (w) => [...document.querySelectorAll('.pages-screen .blk')].find((r) => r.querySelector('.txt')?.textContent === w); line('Right').querySelector('.txt').focus(); key('ArrowUp', { ctrlKey: true, shiftKey: true }); })()", "=[...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';') === 'Left+Right|Under it' && document.activeElement.textContent === 'Right'"),
        s("PagesColumnDrawn", "(async () => { const line = (w) => [...document.querySelectorAll('.pages-screen .blk')].find((r) => r.querySelector('.txt')?.textContent === w); const drag = (w, x, y) => { line(w).querySelector('.txt').focus(); return new Promise((r) => setTimeout(() => { const p = line(w).getBoundingClientRect(); line(w).dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: p.left + 9, clientY: p.top + 9 })); const g = document.querySelector('.pages-screen .pgrip'), b = g.getBoundingClientRect(), at = [b.left + 16, b.top + 16]; g.setPointerCapture = () => {}; const [cx, cy] = [x(at[0]), y()]; for (const [what, px, py] of [['pointerdown', ...at], ['pointermove', cx, cy], ['pointerup', cx, cy]]) g.dispatchEvent(new PointerEvent(what, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: 'mouse', clientX: px, clientY: py })); r(); }, 80)); }; await drag('Right', (x) => x, () => { const r = line('Under it').getBoundingClientRect(); return r.bottom - 2; }); window.__first = [...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';'); await drag('Right', () => line('Under it').getBoundingClientRect().left, () => line('Under it').getBoundingClientRect().bottom - 2); })()", "=window.__first === 'Left+Right|Under it' && [...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';') === 'Left|Under it+Right' && document.querySelector('.pdrop').hidden"),
        s("PagesColumnBeside", "(async () => { const line = (w) => [...document.querySelectorAll('.pages-screen .blk')].find((r) => r.querySelector('.txt')?.textContent === w); const drag = (w, x, y) => { line(w).querySelector('.txt').focus(); return new Promise((r) => setTimeout(() => { const p = line(w).getBoundingClientRect(); line(w).dispatchEvent(new PointerEvent('pointermove', { bubbles: true, pointerType: 'mouse', clientX: p.left + 9, clientY: p.top + 9 })); const g = document.querySelector('.pages-screen .pgrip'), b = g.getBoundingClientRect(), at = [b.left + 16, b.top + 16]; g.setPointerCapture = () => {}; const [cx, cy] = [x(at[0]), y()]; for (const [what, px, py] of [['pointerdown', ...at], ['pointermove', cx, cy], ['pointerup', cx, cy]]) g.dispatchEvent(new PointerEvent(what, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: 'mouse', clientX: px, clientY: py })); r(); }, 80)); }; await drag('Right', () => line('Left').getBoundingClientRect().right - 4, () => line('Left').getBoundingClientRect().top + 8); })()", "=[...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';') === 'Left|Right|Under it'"),
        s("PagesColumnUndo", "(() => { const key = (k, more) => document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true, ...more })); key('z', { ctrlKey: true }); })()", "=[...document.querySelectorAll('.pages-screen .cols')].map((g) => [...g.children].map((c) => [...c.querySelectorAll('.txt')].map((t) => t.textContent).join('+')).join('|')).join(';') === 'Left|Under it+Right'"),
        s("PagesColumnsGone", "(async () => { const wait = (n) => new Promise((r) => setTimeout(r, n)); for (const w of ['Right', 'Under it', 'Left']) { [...document.querySelectorAll('.pages-screen .blk .txt')].find((t) => t.textContent === w).focus(); await wait(60); document.querySelector('.pages-screen .pgrip button').click(); await wait(250); __w.click('.c-menu button', 'Delete'); await wait(100); } })()", "=!document.querySelector('.pages-screen .cols') && ![...document.querySelectorAll('.pages-screen .blk .txt')].some((t) => ['Left', 'Right', 'Under it'].includes(t.textContent))"),
        // "/table" on a line of its own: a plain table, the cursor in its first cell; the keys go cell by cell
        s("PagesTable", "document.querySelector('.pages-screen .tail').click(); document.execCommand('insertText', false, '/table'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelectorAll('.ptable tr').length === 3 && document.activeElement?.ariaLabel === 'Row 1, column 1'"),
        s("PagesTableKeys", "document.execCommand('insertText', false, 'Item'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true })); document.execCommand('insertText', false, 'Cost')", "=[...document.querySelectorAll('.ptable tr:first-child td')].map((x) => x.textContent).join() === 'Item,Cost,' && document.activeElement?.ariaLabel === 'Row 1, column 2'"),
        // the phone writes in another cell: it is there, and the cursor stays
        s("PagesTableCame", "window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'set_text', block: document.querySelector('.ptable tr:nth-child(2) td').dataset.id, text: 'Tiles' }] } }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['pages'] } })))", "=document.querySelector('.ptable tr:nth-child(2) td').textContent === 'Tiles' && document.activeElement?.textContent === 'Cost' && getSelection().anchorOffset === 4"),
        s("PagesTableRow", "document.querySelector('.ptplus.row button').click()", "=document.querySelectorAll('.ptable tr').length === 4 && document.activeElement?.ariaLabel === 'Row 4, column 1' && document.querySelector('.ptable tr:nth-child(2) td').textContent === 'Tiles'"),
        // (the kit closes a menu when the window is left, as between two steps here)
        s("PagesTableMenu", "document.querySelector('.ptable tr:nth-child(2) td .txt').focus(); document.querySelector('.ptgrip.row button').click()", "=(() => { const m = document.querySelector('.c-menu'), r = m?.getBoundingClientRect(); return m?.querySelectorAll('button').length === 8 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()"),
        // pressed as a hand does it: a click alone leaves the row's menu open
        s("PagesTableColMenu", "(async () => { document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true })); document.querySelector('.ptable td .txt').focus(); document.querySelector('.ptgrip.col button').click(); })()", "=(() => { const m = document.querySelector('.c-menu'), r = m?.getBoundingClientRect(); return m?.querySelectorAll('button').length === 7 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })() && document.querySelector('.c-menu').textContent.includes('Move right')"),
        s("PagesTableRowMoved", "(() => { const drag = (g, x, y) => { const b = g.getBoundingClientRect(), at = [b.left + b.width / 2, b.top + b.height / 2]; g.setPointerCapture = () => {}; for (const [what, cx, cy] of [['pointerdown', ...at], ['pointermove', x ?? at[0], y ?? at[1]], ['pointerup', x ?? at[0], y ?? at[1]]]) g.dispatchEvent(new PointerEvent(what, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: 'mouse', clientX: cx, clientY: cy })); }; document.querySelector('.ptable td .txt').focus(); setTimeout(() => drag(document.querySelector('.ptgrip.row'), null, document.querySelector('.ptable tr:nth-child(2)').getBoundingClientRect().bottom - 2), 300); })()", "=[...document.querySelectorAll('.ptable tr')].map((r) => [...r.children].map((c) => c.textContent).join()).join(';').startsWith('Tiles,,;Item,Cost,;') && document.activeElement?.ariaLabel === 'Row 2, column 1' && document.querySelector('.ptdrop').hidden"),
        s("PagesTableColMoved", "(() => { const drag = (g, x, y) => { const b = g.getBoundingClientRect(), at = [b.left + b.width / 2, b.top + b.height / 2]; g.setPointerCapture = () => {}; for (const [what, cx, cy] of [['pointerdown', ...at], ['pointermove', x ?? at[0], y ?? at[1]], ['pointerup', x ?? at[0], y ?? at[1]]]) g.dispatchEvent(new PointerEvent(what, { bubbles: true, cancelable: true, button: 0, pointerId: 1, pointerType: 'mouse', clientX: cx, clientY: cy })); }; document.querySelector('.ptable tr:nth-child(2) td .txt').focus(); setTimeout(() => drag(document.querySelector('.ptgrip.col'), document.querySelector('.ptable td:nth-child(2)').getBoundingClientRect().right - 2, null), 300); })()", "=[...document.querySelectorAll('.ptable tr')].map((r) => [...r.children].map((c) => c.textContent).join()).join(';').startsWith(',Tiles,;Cost,Item,;') && document.activeElement?.ariaLabel === 'Row 2, column 2'"),
        s("PagesTablePaste", "(() => { const paste = (el, plain, html) => { const d = new DataTransfer(); d.setData('text/plain', plain); if (html) d.setData('text/html', html); el.dispatchEvent(new ClipboardEvent('paste', { bubbles: true, cancelable: true, clipboardData: d })); }; const c = document.querySelector('.ptable tr:nth-child(4) td:nth-child(2) .txt'); c.focus(); paste(c, 'Paint\\t40\\tMay\\nBrush\\t5\\tJune\\n', '<table><tr><td>Paint</td></tr></table>'); })()", "=[...document.querySelectorAll('.ptable tr')].map((r) => [...r.children].map((c) => c.textContent).join()).join(';').endsWith(';,Paint,40,May;,Brush,5,June') && document.activeElement?.ariaLabel === 'Row 5, column 4'"),
        s("PagesTableHead", "(() => { document.querySelector('.ptable td .txt').focus(); document.querySelector('.ptgrip.row button').click(); setTimeout(() => __w.click('.c-menu button', 'Header row'), 300); })()", "=document.querySelectorAll('.ptable tr:first-child th').length === 4 && document.querySelectorAll('.ptable th').length === 4"),
        // the table made narrow: no handle stands outside it
        s("PagesTableNarrow", "document.querySelector('.ptable tr:last-child td:last-child .txt').focus(); document.querySelector('.ptscroll').scrollLeft = 0; document.querySelector('.ptable').style.maxWidth = '260px'", "=(() => { const t = document.querySelector('.ptable').getBoundingClientRect(), all = [...document.querySelectorAll('.ptgrip')].filter((g) => g.offsetWidth).map((g) => g.getBoundingClientRect()); return t.width <= 260 && all.length > 0 && all.every((g) => g.left >= t.left - 20 && g.right <= t.right); })()"),
        // it becomes a database where it stands, with its head and rows; undone, the table is there too
        s("PagesTableBecomes", "(() => { document.querySelector('.ptable .txt').focus(); window.__was = document.querySelectorAll('.ptable tr').length; document.querySelector('.ptgrip.row button').click(); setTimeout(() => __w.click('.c-menu button', 'Turn into a database'), 300); })()", "=!document.querySelector('.ptable') && document.querySelectorAll('.pinset .dbtable tbody tr').length === window.__was - 1 && [...document.querySelectorAll('.pinset th .dbsort')].map((b) => b.textContent).join() === 'Name,Tiles,Column 3,Column 4' && [...document.querySelectorAll('.pinset tbody tr')].some((r) => [...r.querySelectorAll('input')].map((i) => i.value).join() === ',Paint,40,May')"),
        s("PagesTableBecameBack", "(() => { const t = document.querySelector('.pages-screen .blk .txt'); t.focus(); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true })); })()", "=document.querySelectorAll('.ptable tr').length === window.__was && !!document.querySelector('.pinset')"),
        s("PagesTableBecameGone", "(() => { document.querySelector('.pihead c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Delete'), 300); })()", "=!document.querySelector('.pinset') && !!document.querySelector('.ptable') && ![...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Untitled')"),
        s("PagesTableGone", "(() => { document.querySelector('.ptable .txt').focus(); if (!document.querySelector('.c-menu')) document.querySelector('.ptgrip.row button').click(); setTimeout(() => __w.click('.c-menu button', 'Delete table'), 300); })()", "=!document.querySelector('.ptable') && !document.querySelector('.c-menu')"),
        // a database: a table, a cell edit, and its other views
        s("PagesDatabase", "__w.click('.pages-side .leaf .label', 'Costs')", "=document.querySelectorAll('.dbtable tbody tr').length === 2 && [...document.querySelectorAll('.dbtable th .dbsort')].map((b) => b.textContent.replace(/[↑↓]/g, '')).join() === 'Name,Cost,Double,Due,Status'"),
        s("PagesCellEdit", "(() => { const i = document.querySelector('.dbtable tbody tr input[aria-label=Cost]'); i.value = '350'; i.dispatchEvent(new Event('change', { bubbles: true })); setTimeout(() => window.__TAURI__.core.invoke('pages', { action: { do: 'walk_sent' } }).then((r) => { window.__sent2 = r; }), 400); })()", "=window.__sent2?.some((b) => b.kinds.includes('set_cell'))"),
        // the name's column stays where it is while the others scroll
        s("PagesTableSide", "document.querySelector('.dbscroll').style.maxWidth = '260px'; document.querySelector('.dbscroll').scrollLeft = 200", "=(() => { const b = document.querySelector('.dbscroll'), l = b.getBoundingClientRect().left; return b.scrollLeft > 100 && [...b.querySelectorAll('tr > :first-child')].every((c) => Math.abs(c.getBoundingClientRect().left - l) < 2); })()"),
        s("PagesBoard", "(() => { document.querySelector('.dbmodes c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Board'), 400); })()", "=document.querySelectorAll('.lane').length === 3 && document.querySelectorAll('.card-b').length === 2"),
        s("PagesList", "(() => { document.querySelector('.dbmodes c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'List'), 400); })()", "=document.querySelectorAll('.dbrow').length === 2"),
        s("PagesGallery", "(() => { document.querySelector('.dbmodes c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Gallery'), 400); })()", "=document.querySelectorAll('.gcard').length === 2"),
        s("PagesCalendar", "(() => { document.querySelector('.dbmodes c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Calendar'), 400); })()", "=!!document.querySelector('.calgrid') && [...document.querySelectorAll('.calrow')].some((r) => r.textContent === 'Tiles')"),
        s("PagesTimeline", "(() => { document.querySelector('.dbmodes c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Timeline'), 400); })()", "=[...document.querySelectorAll('.tlbar')].some((b) => b.textContent === 'Tiles')"),
        // each stands as a tab, in the order they were made in
        s("PagesViews", "", "=[...document.querySelectorAll('.dbmodes button[aria-pressed]')].map((b) => b.textContent.trim()).join() === 'Table,Board,List,Gallery,Calendar,Timeline'"),
        // the open one is in sight, also where they are wider than there is room
        s("PagesViewsNarrow", "document.querySelector('.dbmodes').style.maxWidth = '200px'", "=(() => { const box = document.querySelector('.dbmodes'), b = box.getBoundingClientRect(), t = box.querySelector('[aria-pressed=true]').getBoundingClientRect(); return box.scrollWidth > box.clientWidth && t.left >= b.left - 1 && t.right <= b.right + 1; })()"),
        s("PagesViewsWide", "document.querySelector('.dbmodes').style.maxWidth = ''", "=document.querySelector('.dbmodes').clientWidth > 250"),
        // a short bar's name is beside it, whole
        s("PagesTimelineNames", "", "=[...document.querySelectorAll('.tlbar.short')].some((b) => { const n = b.querySelector('span'), r = n.getBoundingClientRect(); return n.textContent === 'Tiles' && r.left >= b.getBoundingClientRect().right && n.scrollWidth <= n.clientWidth; })"),
        // only the rows asked for, in every view; one made meanwhile stays, and all are back without it
        s("PagesFilter", "(() => { __w.click('.dbmodes button', 'Table'); setTimeout(() => { document.querySelector('.dbfilterbtn button').click(); setTimeout(() => { const i = document.activeElement; if (!i.matches('.c-popover .dbfilter input')) return; i.value = 'til'; i.dispatchEvent(new Event('input', { bubbles: true })); }, 400); }, 400); })()", "=document.querySelectorAll('.dbtable tbody tr').length === 1 && document.querySelector('.dbname input').value === 'Tiles' && document.querySelector('.dbfilterbtn').textContent.trim() === 'Filter: 1'"),
        s("PagesFilterNew", "(() => { __w.click('.dbnext button', 'New row'); })()", "=document.querySelectorAll('.dbtable tbody tr').length === 2 && [...document.querySelectorAll('.dbname input')].at(-1).value === ''"),
        // a date that is not set shows none, not today
        s("PagesNoDate", "", "=(() => { const seen = [...document.querySelectorAll('.dbtable tbody input[type=date]')].map((i) => [!!i.value, getComputedStyle(i).color !== 'rgba(0, 0, 0, 0)']); return seen.length === 2 && seen.some(([v]) => v) && seen.some(([v]) => !v) && seen.every(([v, shown]) => v === shown); })()"),
        s("PagesFilterGone", "(() => { [...document.querySelectorAll('.dbtable tbody .dbx')].at(-1).click(); setTimeout(() => { if (!document.querySelector('.c-popover')) document.querySelector('.dbfilterbtn button').click(); setTimeout(() => document.querySelector('.c-popover .dbfilter c-iconbutton button').click(), 400); }, 600); })()", "=document.querySelectorAll('.dbtable tbody tr').length === 2 && [...document.querySelectorAll('.dbname input')].every((i) => i.value) && document.querySelector('.dbfilterbtn').textContent.trim() === 'Filter'"),
        // what is chosen for a view stays with it: another page and back, and every tab is as it was left
        s("PagesViewSort", "(() => { document.querySelectorAll('.dbtable th .dbsort')[0].click(); setTimeout(() => __w.click('.c-menu button', 'Sort up'), 400); })()", "=[...document.querySelectorAll('.dbname input')].map((i) => i.value).join() === 'Paint,Tiles'"),
        s("PagesViewBack", "(() => { __w.click('.pages-side .leaf .label', 'Welcome'); setTimeout(() => __w.click('.pages-side .leaf .label', 'Costs'), 1200); })()", "=document.querySelectorAll('.dbmodes button[aria-pressed]').length === 6 && [...document.querySelectorAll('.dbname input')].map((i) => i.value).join() === 'Paint,Tiles'"),
        s("PagesViewUnsort", "(() => { document.querySelectorAll('.dbtable th .dbsort')[0].click(); setTimeout(() => __w.click('.c-menu button', 'Sort up'), 400); })()", "=[...document.querySelectorAll('.dbname input')].map((i) => i.value).join() === 'Tiles,Paint'"),
        // a view's own menu: shown as something else, deleted, and put back
        s("PagesViewMenu", "(() => { __w.click('.dbmodes button', 'Gallery'); setTimeout(() => { __w.click('.dbmodes button', 'Gallery'); setTimeout(() => { window.__menu = [...document.querySelectorAll('.c-menu button .words')].map((b) => b.textContent).join(); __w.click('.c-menu button', 'Delete'); }, 400); }, 800); })()", "=window.__menu?.startsWith('Rename,Duplicate,Move left,Move right,Delete,Table,Board') && ![...document.querySelectorAll('.dbmodes button')].some((b) => b.textContent.trim() === 'Gallery') && [...document.querySelectorAll('.c-toast .words')].some((t) => t.textContent === 'Gallery is deleted')"),
        s("PagesViewUndo", "__w.click('.c-toast:last-child button', 'Undo')", "=document.querySelectorAll('.gcard').length === 2 && document.querySelectorAll('.dbmodes button[aria-pressed]').length === 6"),
        // a row opens as a page beside its table, which stays: its fields, words of its own, and its name in the table at once
        s("PagesRow", "(() => { __w.click('.dbmodes button', 'Table'); setTimeout(() => document.querySelector('.dbname c-iconbutton button').click(), 600); })()", "=(() => { const b = document.querySelector('.pages-screen > .pbeside'), t = document.querySelector('.pmain .dbtable'); if (!b || !t) return false; const r = b.getBoundingClientRect(); return b.querySelector('.ptitle').textContent === 'Tiles' && document.querySelector('.pmain .ptitle').textContent === 'Costs' && [...b.querySelectorAll('.prow .rowfield > span:first-child')].map((l) => l.textContent).join() === 'Cost,Double,Due,Status' && b.querySelectorAll('.blocks .txt').length === 1 && document.querySelector('.pcol').getBoundingClientRect().right <= r.left + 1 && r.right <= innerWidth && r.width > 400 && ![...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Tiles'); })()"),
        s("PagesRowField", "(() => { const i = document.querySelector('.pbeside .prow input[aria-label=Cost]'); i.value = '20'; i.dispatchEvent(new Event('change', { bubbles: true })); })()", "=document.querySelector('.pbeside .prow [data-column=dbl] .dbval')?.textContent === '40' && document.querySelector('.pmain .dbtable input[aria-label=Cost]').value === '20'"),
        s("PagesRowNamed", "(() => { const t = document.querySelector('.pbeside .ptitle'); t.textContent = 'Red tiles'; t.dispatchEvent(new Event('input', { bubbles: true })); const w = document.querySelector('.pbeside .blocks .txt'); w.textContent = 'Two boxes'; w.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pmain .dbname input')?.value === 'Red tiles' && document.querySelectorAll('.dbtable tbody tr').length === 2 && !!document.querySelector('.pbeside')"),
        // Escape closes it, back at the row; as a full page it is whole, with the way up to its table
        s("PagesRowShut", "(() => { const w = document.querySelector('.pbeside .blocks .txt'); w.focus(); w.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true })); })()", "=!document.querySelector('.pbeside') && !!document.activeElement?.closest('.dbname')"),
        s("PagesRowFull", "(() => { document.querySelector('.dbname c-iconbutton button').click(); setTimeout(() => document.querySelector('.pbeside c-iconbutton button[aria-label=\"Open as full page\"]').click(), 900); })()", "=!document.querySelector('.pbeside') && document.querySelector('.pmain .ptitle')?.textContent === 'Red tiles' && document.querySelector('.pmain .blocks .txt')?.textContent === 'Two boxes' && document.querySelector('.ppath')?.textContent === 'Costs/'"),
        s("PagesRowUp", "document.querySelector('.ppath button').click()", "=document.querySelector('.dbname input')?.value === 'Red tiles' && document.querySelectorAll('.dbtable tbody tr').length === 2"),
        // a page again: comments, history, search, an embed, the buttons
        s("PagesBack", "__w.click('.pages-side .leaf .label', 'Welcome')", "=document.querySelector('.pages-screen .ptitle')?.textContent === 'Welcome'"),
        // a page made inside this one: its line, the way up, and back to the same line
        s("PagesInside", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/page'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.activeElement?.matches('.ptitle') && document.activeElement.textContent === '' && document.querySelector('.ppath')?.textContent === 'Welcome/'"),
        s("PagesInsideNamed", "(() => { const t = document.querySelector('.ptitle'); t.textContent = 'Tiles to order'; t.dispatchEvent(new Event('input', { bubbles: true })); setTimeout(() => window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', altKey: true, cancelable: true })), 300); })()", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && [...document.querySelectorAll('.pline .pinside')].map((l) => l.textContent).join() === 'Reno plan,Tiles to order' && !document.querySelector('.ppath')"),
        s("PagesInsideOpen", "__w.click('.pline .pinside', 'Tiles to order')", "=document.querySelector('.ptitle')?.textContent === 'Tiles to order'"),
        s("PagesInsideUp", "document.querySelector('.ppath button').click()", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && !!document.querySelector('.pline')"),
        // one with another inside it: what is said names both
        s("PagesInsideMore", "[...document.querySelectorAll('.pages-side .leaf')].find((r) => r.textContent === 'Tiles to order').querySelector('.ptadd').click()", "=document.querySelector('.ptitle')?.textContent === '' && document.querySelector('.ppath')?.textContent === 'Welcome/Tiles to order/'"),
        s("PagesInsideMoreUp", "__w.click('.pages-side .leaf .label', 'Welcome')", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && document.querySelectorAll('.pline').length === 2"),
        s("PagesInsideGone", "[...document.querySelectorAll('.pline .dbx')].at(-1).click()", "=[...document.querySelectorAll('.pline .pinside')].map((l) => l.textContent).join() === 'Reno plan' && ![...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Tiles to order') && [...document.querySelectorAll('.pages-side button')].some((b) => b.textContent.trim() === 'Deleted') && document.querySelector('.c-toasts')?.textContent.includes('Tiles to order and the page inside it are in Deleted')"),
        // a page to another place: from its menu, and drawn in the list with the mouse
        s("PagesMoveAsk", "__w.click('.pages-side .leaf .label', 'Costs'); setTimeout(() => { document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Move to'); }, 600)", "=[...document.querySelectorAll('.pages-pop .fcard .fname')].map((l) => l.textContent).join() === 'Welcome,Reno plan'"),
        s("PagesMoveTo", "__w.click('.pages-pop .fcard .fname', 'Welcome')", "=!document.querySelector('.c-popup') && document.querySelector('.ppath')?.textContent === 'Welcome/' && [...document.querySelectorAll('.pages-side .leaf')].find((r) => r.textContent === 'Costs')?.ariaLevel === '2'"),
        s("PagesMoveDrawn", "(() => { const on = (e, type) => { const r = e.getBoundingClientRect(); e.dispatchEvent(new PointerEvent(type, { bubbles: true, cancelable: true, pointerType: 'mouse', button: 0, clientX: r.left + 40, clientY: r.top + r.height / 2 })); }; const from = [...document.querySelectorAll('.pages-side .leaf')].find((r) => r.textContent === 'Costs'), to = document.querySelector('.pages-side .pghead'); on(from, 'pointerdown'); on(to, 'pointermove'); window.__over = to.classList.contains('over'); on(to, 'pointerup'); })()", "=window.__over && !document.querySelector('.ppath') && [...document.querySelectorAll('.pages-side .leaf')].find((r) => r.textContent === 'Costs')?.ariaLevel === '1'"),
        s("PagesMoveBack", "__w.click('.pages-side .leaf .label', 'Welcome')", "=document.querySelector('.ptitle')?.textContent === 'Welcome'"),
        // "/" within a line: what it writes goes there, what it makes goes below
        // the whole menu: its groups, symbols and shortcuts, and what is chosen with the keys in sight
        s("PagesSlashAll", "(() => { __w.click('.pages-screen .tail'); document.execCommand('insertText', false, '/'); for (let i = 0; i < 20; i++) document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true, cancelable: true })); })()", "=(() => { const m = document.querySelector('.pages-screen .slash'), on = m?.querySelector('[aria-selected=true]')?.getBoundingClientRect(), r = m?.getBoundingClientRect(); return m && [...m.querySelectorAll('.group')].map((g) => g.textContent).join() === 'Text,Tables,Pages and links,Photos and files,In the text,This line' && m.querySelectorAll('button').length > 30 && [...m.querySelectorAll('button')].every((b) => b.querySelector('.icon, i')) && on.top >= r.top && on.bottom <= r.bottom && r.top >= 0 && r.bottom <= innerHeight; })()"),
        // before words that stand there, a command is about their line
        s("PagesSlashBefore", "(() => { document.execCommand('selectAll'); const t = window.__cmd = document.activeElement; t.textContent = '/h2Tiles to buy'; getSelection().collapse(t.firstChild, 3); t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=[...document.querySelectorAll('.pages-screen .blk.h2 .txt')].at(-1)?.textContent === 'Tiles to buy' && !document.querySelector('.pages-screen .slash')"),
        s("PagesSlashColour", "(() => { const t = window.__cmd = [...document.querySelectorAll('.pages-screen .blk.h2 .txt')].at(-1); t.focus(); getSelection().selectAllChildren(t); getSelection().collapseToEnd(); document.execCommand('insertText', false, ' /colour'); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.querySelectorAll('.pages-screen .slash button').length === 20 && window.__cmd.textContent === 'Tiles to buy '"),
        s("PagesSlashRed", "(() => { const t = window.__cmd; t.focus(); document.execCommand('insertText', false, '/red'); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=window.__cmd.querySelector('.t-red')?.textContent === 'Tiles to buy ' && !document.querySelector('.pages-screen .slash')"),
        s("PagesSlashTurn", "(() => { const t = window.__cmd; document.execCommand('insertText', false, '/turn into quote'); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=[...document.querySelectorAll('.pages-screen .blk.quote .txt')].at(-1)?.textContent === 'Tiles to buy ' && document.activeElement.textContent === 'Tiles to buy '"),
        // (in one step: what floats is closed when the window loses the focus, as it does between two)
        s("PagesSlashWeb", "(() => { document.execCommand('insertText', false, '/bookmark'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); const p = setInterval(() => { if (!document.querySelector('.editor-link c-field input')) return; clearInterval(p); document.querySelector('.editor-link c-field').value = 'example.com/tiles'; document.querySelector('.editor-link form').requestSubmit(); }, 50); })()", "=(() => { const t = [...document.querySelectorAll('.pages-screen .blk.quote .txt')].at(-1); return t?.textContent === 'Tiles to buy example.com/tiles' && document.activeElement === t && !document.querySelector('.editor-link'); })()"),
        s("PagesSlashDelete", "document.execCommand('insertText', false, ' /delete'); document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=![...document.querySelectorAll('.pages-screen .blk .txt')].some((t) => t.textContent.startsWith('Tiles to buy'))"),
        s("PagesSlashWithin", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = 'Buy /check'; getSelection().collapse(t.firstChild, 10); t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=(() => { const t = document.activeElement, r = t?.closest('.blk'); return r?.matches('.todo') && t.textContent === '' && r.previousElementSibling.textContent === 'Buy '; })()"),
        // the handle beside a line: its menu, a copy, a place up by the keyboard, and gone
        s("PagesHandle", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = 'Carry me'; t.dispatchEvent(new Event('input', { bubbles: true })); document.querySelector('.pgrip button').click(); })()", "=(() => { const g = document.querySelector('.pgrip.on').getBoundingClientRect(), m = document.querySelector('.c-menu'), r = m?.getBoundingClientRect(); return m?.querySelector('button').textContent.startsWith('Duplicate') && g.left >= 0 && r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()"),
        s("PagesHandleCopy", "(() => { if (!document.querySelector('.c-menu')) document.querySelector('.pgrip button').click(); setTimeout(() => __w.click('.c-menu button', 'Duplicate'), 300); })()", "=[...document.querySelectorAll('.pages-screen .blk .txt')].slice(-2).map((t) => t.textContent).join() === 'Carry me,Carry me' && document.activeElement?.textContent === 'Carry me'"),
        s("PagesHandleUp", "(() => { const t = document.activeElement; t.textContent = 'Carried'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', ctrlKey: true, shiftKey: true, bubbles: true, cancelable: true })); })()", "=[...document.querySelectorAll('.pages-screen .blk .txt')].slice(-2).map((t) => t.textContent).join() === 'Carried,Carry me' && document.activeElement?.textContent === 'Carried'"),
        s("PagesHandleAgain", "document.querySelector('.pgrip button').click()", "=!!document.querySelector('.c-menu') && document.querySelector('.pgrip.on') && Math.abs(document.querySelector('.pgrip').getBoundingClientRect().top - [...document.querySelectorAll('.pages-screen .blk .txt')].at(-2).getBoundingClientRect().top) < 16"),
        s("PagesHandleGone", "(() => { if (!document.querySelector('.c-menu')) document.querySelector('.pgrip button').click(); setTimeout(() => __w.click('.c-menu button', 'Delete'), 300); })()", "=![...document.querySelectorAll('.pages-screen .blk .txt')].some((t) => t.textContent === 'Carried') && !document.querySelector('.c-menu')"),
        // an emoji by its name behind ":", and from the picker "/emoji" opens
        s("PagesEmojiAsk", "(() => { __w.click('.pages-screen .tail'); const t = window.__em = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = 'to the :rocke'; getSelection().collapse(t.firstChild, 13); t.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pages-screen .slash button span')?.textContent === '🚀 rocket'"),
        s("PagesEmoji", "window.__em.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=window.__em.textContent === 'to the 🚀' && getSelection().anchorOffset === 9 && !document.querySelector('.pages-screen .slash')"),
        s("PagesEmojiPicker", "(window.__pick = () => { const t = window.__em; t.textContent = '/emoji'; getSelection().collapse(t.firstChild, 6); t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=(() => { const m = document.querySelector('.icopick.c-layer'), r = m?.getBoundingClientRect(); return m?.querySelector('.ico')?.textContent === '🚀' && r.left >= 0 && r.top >= 0 && r.right <= innerWidth && r.bottom <= innerHeight; })()"),
        s("PagesEmojiPicked", "(() => { if (!document.querySelector('.icopick')) window.__pick(); setTimeout(() => document.querySelector('.icopick .ico').click(), 400); })()", "=!document.querySelector('.icopick') && document.activeElement?.textContent === '🚀'"),
        // one of the person's own: made from a picture in the window the picker opens, then put in a line and seen
        s("PagesOwnEmoji", "(async () => { const f = (q) => new Promise((o, no) => { const t = Date.now(), i = setInterval(() => { const e = document.querySelector(q); if (e) { clearInterval(i); o(e); } else if (Date.now() - t > 4000) { clearInterval(i); no(new Error(q)); } }, 40); }); window.__pick(); (await f('.icopick section[aria-label=Yours] c-button button')).click(); const c = document.createElement('canvas'); c.width = 300; c.height = 200; c.getContext('2d').fillRect(20, 20, 200, 100); const blob = await new Promise((o) => c.toBlob(o)), d = new DataTransfer(), i = await f('.emonew input[type=file]'); d.items.add(new File([blob], 'Party Cat.png', { type: 'image/png' })); i.files = d.files; i.dispatchEvent(new Event('change', { bubbles: true })); await f('.emonew img'); __w.click('.emonew c-button button', 'Add'); })()", "=document.querySelector('.emorow img')?.naturalWidth === 128 && document.querySelector('.emorow input').value === 'party_cat'"),
        s("PagesOwnEmojiUsed", "(() => { document.querySelector('.c-popup-x').click(); const go = (n) => { const b = document.querySelector('.icopick section[aria-label=Yours] .ico'); if (b) b.click(); else if (n) setTimeout(() => go(n - 1), 60); }; if (!document.querySelector('.icopick')) setTimeout(() => { if (!document.querySelector('.icopick')) window.__pick(); go(60); }, 600); else go(60); })()", "=(() => { const e = document.querySelector('.pages-screen .pemo.seen'), r = e?.getBoundingClientRect(); return e?.textContent === ':party_cat:' && r.width > 14 && Math.abs(r.width - r.height) < 1; })()"),
        // "/database": its table stands in the page, with a title and a cell to write in; then as a line, and gone
        s("PagesTableHere", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/database'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && document.querySelectorAll('.pinset .dbtable').length === 1 && document.activeElement?.matches('.pititle') && document.querySelectorAll('.pghead .ptadd[aria-label^=\"New \"]').length === document.querySelectorAll('.pghead .pgacts').length"),
        s("PagesTableHereNamed", "(() => { const t = document.querySelector('.pititle'); t.textContent = 'Budget'; t.dispatchEvent(new Event('input', { bubbles: true })); __w.click('.pinset button', 'New row'); })()", "=document.querySelectorAll('.pinset .dbtable tbody tr').length === 4 && [...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Budget')"),
        // a row beside a page with words of its own: each keeps its own, and undo is of the one the person is in
        s("PagesRowHere", "document.querySelector('.pinset .dbname c-iconbutton button').click()", "=document.activeElement?.matches('.pbeside .ptitle') && document.querySelector('.pmain .ptitle')?.textContent === 'Welcome'"),
        s("PagesRowHereTyped", "(() => { const say = (t, words) => { t.focus(); t.textContent = words; t.dispatchEvent(new Event('input', { bubbles: true })); }; say(document.querySelector('.pbeside .ptitle'), 'Paint'); say(document.querySelector('.pbeside .blocks .txt'), 'Two coats'); setTimeout(() => { const t = document.querySelector('.pmain .blk .txt'); window.__first = t.textContent; say(t, 'Not this'); setTimeout(() => { window.__typed = document.querySelector('.pmain .blk .txt').textContent; t.dispatchEvent(new KeyboardEvent('keydown', { key: 'z', ctrlKey: true, bubbles: true, cancelable: true })); }, 600); }, 700); })()", "=window.__typed === 'Not this' && document.querySelector('.pmain .blk .txt').textContent === window.__first && document.querySelector('.pbeside .blocks .txt')?.textContent === 'Two coats' && document.querySelector('.pinset .dbname input').value === 'Paint'"),
        s("PagesRowHereShut", "document.querySelector('.pbeside .pbhead c-iconbutton button').click()", "=!document.querySelector('.pbeside') && document.querySelectorAll('.pinset .dbtable tbody tr').length === 4"),
        // a column is made where it is asked for: its kind from a menu, its name in a small panel, no window
        // (the kit closes a menu or a panel when the window is left, as between two steps here)
        s("PagesColumnKinds", "document.querySelector('.pinset th[data-column=\"\"] button').click()", "=document.querySelectorAll('.c-menu button').length === 8 && !document.querySelector('.c-popup')"),
        s("PagesColumnPanel", "(() => { if (!document.querySelector('.c-menu')) document.querySelector('.pinset th[data-column=\"\"] button').click(); setTimeout(() => __w.click('.c-menu button', 'Formula'), 300); })()", "=!!document.querySelector('.c-popover .dbfield textarea') && document.activeElement?.closest('.dbfield') && !document.querySelector('.c-popup')"),
        s("PagesColumnMade", "(() => { const fill = () => { const f = document.querySelectorAll('.dbfield c-field'); f[0].value = 'Long'; f[1].value = 'length(prop(\"Name\"))'; __w.click('.dbfield c-button button', 'Add'); }; if (document.querySelector('.dbfield')) { fill(); return; } document.querySelector('.pinset th[data-column=\"\"] button').click(); setTimeout(() => { __w.click('.c-menu button', 'Formula'); setTimeout(fill, 300); }, 300); })()", "=!document.querySelector('.c-popover') && [...document.querySelectorAll('.pinset .dbsort')].map((b) => b.textContent).join() === 'Name,Long' && document.querySelectorAll('.pinset .dbval').length === 4"),
        s("PagesColumnMenu", "[...document.querySelectorAll('.pinset .dbsort')].at(-1).click()", "=[...document.querySelectorAll('.c-menu button .words')].map((b) => b.textContent).join() === 'Change,Sort up,Sort down,Delete'"),
        s("PagesColumnGone", "(() => { if (!document.querySelector('.c-menu')) [...document.querySelectorAll('.pinset .dbsort')].at(-1).click(); setTimeout(() => __w.click('.c-menu button', 'Delete'), 300); })()", "=[...document.querySelectorAll('.pinset .dbsort')].map((b) => b.textContent).join() === 'Name' && [...document.querySelectorAll('.c-toast .words')].some((t) => t.textContent === 'Long is in Deleted')"),
        s("PagesTableHereMenu", "document.querySelector('.pihead c-iconbutton button').click()", "=(() => { const m = document.querySelector('.c-menu'), r = m?.getBoundingClientRect(); return m?.querySelectorAll('button').length === 3 && r.right <= innerWidth && r.bottom <= innerHeight; })()"),
        s("PagesTableHereLine", "(() => { if (!document.querySelector('.c-menu')) document.querySelector('.pihead c-iconbutton button').click(); setTimeout(() => __w.click('.c-menu button', 'Show as a line'), 300); })()", "=!document.querySelector('.pinset') && [...document.querySelectorAll('.pline .pinside')].some((l) => l.textContent === 'Budget')"),
        s("PagesTableHereGone", "[...document.querySelectorAll('.pline')].find((l) => l.textContent === 'Budget').querySelector('.dbx').click()", "=![...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Budget') && !document.querySelector('.pinset')"),
        // "/board": the same in one more form, with the column its lanes stand on; shown so again when the page is opened again
        s("PagesBoardHere", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/board'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && [...document.querySelectorAll('.pinset .lane h3')].map((h) => h.textContent).join() === 'To do,Doing,Done,No value' && document.querySelectorAll('.pinset .lane:first-child .card-b').length === 3"),
        s("PagesCalendarHere", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/calendar'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()", "=document.querySelectorAll('.pinset').length === 2 && !!document.querySelector('.pinset .calgrid')"),
        s("PagesCalendarHereGone", "(() => { [...document.querySelectorAll('.pihead c-iconbutton button')].at(-1).click(); setTimeout(() => { __w.click('.c-menu button', 'Show as a line'); setTimeout(() => [...document.querySelectorAll('.pline')].at(-1).querySelector('.dbx').click(), 800); }, 400); })()", "=document.querySelectorAll('.pinset').length === 1 && !document.querySelector('.calgrid')"),
        s("PagesBoardHereAgain", "(() => { __w.click('.pages-side .leaf .label', 'Costs'); setTimeout(() => __w.click('.pages-side .leaf .label', 'Welcome'), 1200); })()", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && document.querySelectorAll('.pinset .lane').length === 4"),
        s("PagesBoardHereGone", "(() => { document.querySelector('.pihead c-iconbutton button').click(); setTimeout(() => { __w.click('.c-menu button', 'Show as a line'); setTimeout(() => [...document.querySelectorAll('.pline')].at(-1).querySelector('.dbx').click(), 800); }, 400); })()", "=!document.querySelector('.pinset') && ![...document.querySelectorAll('.pline')].some((l) => l.textContent.includes('Untitled'))"),
        // a file pasted into the page has its card
        s("PagesOwnFile", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); const e = new Event('paste', { bubbles: true, cancelable: true }); Object.defineProperty(e, 'clipboardData', { value: { files: [new File(['abc'], 'plan.pdf')], getData: () => '' } }); t.dispatchEvent(e); })()", "=document.querySelector('.pages-screen .filecard[data-own] .fname')?.textContent === 'plan.pdf' && document.querySelector('.pages-screen .filecard .fmore').textContent === '3 B'"),
        // it opens in the same viewer, only to read, and Back is the page
        s("PagesOwnPdf", "document.querySelector('.pages-screen .filecard[data-own] .fcard').click()", "=document.querySelector('.fv-bar .name')?.textContent === 'plan.pdf' && document.querySelector('.pdfv-tile')?.naturalWidth > 0 && document.querySelector('.pdfv-text')?.textContent === 'Page 1' && ![...document.querySelectorAll('.pdfv-tools button')].some((b) => ['Highlight', 'Mark up', 'Pages', 'Arrange'].includes(b.ariaLabel))"),
        s("PagesOwnPdfBack", "document.querySelector('.fv-act button[aria-label=Back]').click()", "=!document.querySelector('.pdfv') && document.querySelector('.pages-screen .filecard[data-own] .fname')?.textContent === 'plan.pdf'"),
        s("PagesOwnFileOut", "document.querySelector('.pages-screen .filecard[data-own] .dbx').click()", "=!document.querySelector('.pages-screen .filecard[data-own]')"),
        // a picture is seen in the page itself, and a film has a way to play it
        s("PagesOwnPicture", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); const e = new Event('paste', { bubbles: true, cancelable: true }); Object.defineProperty(e, 'clipboardData', { value: { files: [new File(['abc'], 'beach.png'), new File(['abc'], 'waves.mp4')], getData: () => '' } }); t.dispatchEvent(e); })()", "=document.querySelector('.pages-screen .filecard.seen .fshow img')?.naturalWidth === 1 && !document.querySelector('.pages-screen .filecard.seen .fcard').checkVisibility() && [...document.querySelectorAll('.pages-screen .filecard c-iconbutton')].some((b) => b.label === 'Play')"),
        s("PagesOwnPictureOut", "(() => { const out = () => { const b = document.querySelector('.pages-screen .filecard[data-own] .dbx'); if (b) { b.click(); setTimeout(out, 60); } }; out(); })()", "=!document.querySelector('.pages-screen .filecard[data-own]')"),
        // "@" and a page's name make a link, which leads there, and that page says who links to it
        s("PagesLinkAsk", "(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = 'see @cos'; getSelection().collapse(t.firstChild, 8); t.dispatchEvent(new Event('input', { bubbles: true })); })()", "=document.querySelector('.pages-screen .slash button span')?.textContent === 'Costs'"),
        s("PagesLink", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true }))", "=document.querySelector('.pages-screen .plink')?.dataset.now === 'Costs' && document.querySelector('.pages-screen .plink').closest('.txt').textContent === 'see Costs '"),
        s("PagesLinkGo", "document.querySelector('.pages-screen .plink').click()", "=document.querySelector('.ptitle')?.textContent === 'Costs' && document.querySelector('.pbody .pfrom .phit')?.textContent.includes('see Costs')"),
        s("PagesLinkBack", "window.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowLeft', altKey: true, cancelable: true }))", "=document.querySelector('.ptitle')?.textContent === 'Welcome'"),
        // every word a person tries for it leads there: chosen by "/link", found by its name; "[[" as "@"
        s("PagesLinkWords", "(async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)); const say = (w) => { document.execCommand('selectAll'); document.execCommand('delete'); document.execCommand('insertText', false, w); }; __w.click('.pages-screen .tail'); window.__words = []; for (const w of ['/insert', '/mention', '/link page', '/link']) { say(w); await wait(200); if ([...document.querySelectorAll('.pages-screen .slash button')].some((b) => b.textContent.includes('Link to a page'))) window.__words.push(w); } const on = [...document.querySelectorAll('.pages-screen .slash button')].find((b) => b.textContent.includes('Link to a page')); on.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, cancelable: true })); on.dispatchEvent(new MouseEvent('mousedown', { bubbles: true, cancelable: true })); on.click(); await wait(300); document.execCommand('insertText', false, 'cos'); })()", "=window.__words.join() === '/insert,/mention,/link page,/link' && document.querySelector('.pages-screen .slash button span')?.textContent === 'Costs'"),
        s("PagesLinkWordsPick", "document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); setTimeout(() => document.execCommand('insertText', false, 'and [[cos'), 300)", "=[...document.querySelectorAll('.pages-screen .plink')].filter((l) => l.dataset.now === 'Costs').length === 2 && document.querySelector('.pages-screen .slash button span')?.textContent === 'Costs'"),
        s("PagesLinkWordsGone", "document.execCommand('selectAll'); document.execCommand('delete')", "=document.querySelectorAll('.pages-screen .plink').length === 1 && !document.querySelector('.pages-screen .slash')"),
        s("PagesCommentsOpen", "document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Comments')", ".cpanel textarea[aria-label='New comment']"),
        s("PagesCommentAdd", "(() => { document.querySelector(\".cpanel textarea[aria-label='New comment']\").value = 'Looks good'; __w.click('.cpanel .cnew button'); })()", "=document.querySelector('.cthread .ctext')?.textContent === 'Looks good' && document.querySelector('.cthread .cmsg b')?.textContent === 'You'"),
        // in a window too narrow for both it lies over the page, which keeps its width
        s("PagesCommentsOver", "", "=(() => { const c = document.querySelector('.cpanel').getBoundingClientRect(), m = document.querySelector('.pmain').getBoundingClientRect(); return innerWidth > 1100 ? m.right <= c.left + 1 : c.right <= innerWidth + 1 && m.right >= innerWidth - 20; })()"),
        s("PagesCommentsClose", "__w.click('.cpanel .dbx')", "=!document.querySelector('.cpanel')"),
        // the bar beside the page: today's page stays until a time is chosen, which is then the whole page
        s("PagesHistory", "(async () => { await window.__TAURI__.core.invoke('pages', { action: { do: 'walk_other', edits: [{ do: 'add_block', after: null, new: 'far', type: 'text' }, { do: 'set_text', block: 'far', text: 'Call the shop' }] } }); const v = document.getElementById('view'); v.scrollTop = 40; window.__top = v.scrollTop; window.__live = document.querySelector('.pages-screen .pbody'); document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'History'); })()", "=(() => { const l = [...document.querySelectorAll('.phist .hitem')]; return l.length >= 3 && l[0].textContent === 'The page now' && l[0].ariaPressed === 'true' && document.querySelector('.phist h3')?.textContent === 'Today' && l[1].querySelector('.hwho').textContent === 'Another device' && l[1].querySelector('.hwhat').textContent === 'New: Call the shop' && l[2].querySelector('.hwho').textContent === 'This device' && !document.querySelector('.c-popup, .pthen') && !window.__live.hidden; })()"),
        s("PagesHistoryView", "document.querySelectorAll('.phist .hitem')[1].click()", "=(() => { const t = document.querySelector('.pages-screen .pthen'); return t && window.__live.hidden && [...t.querySelectorAll('.hnew .txt')].map((x) => x.textContent).join() === 'Call the shop' && t.querySelectorAll('.blk').length > 2 && !t.querySelector('[contenteditable=plaintext-only]') && !document.querySelector('.phist .hfoot').hidden; })()"),
        s("PagesHistoryPlain", "document.querySelector('.phist c-toggle button').click()", "=!!document.querySelector('.pages-screen .pthen') && !document.querySelector('.pthen :is(.hnew, .hchanged, .hgone)')"),
        s("PagesHistoryClose", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true, cancelable: true }))", "=!document.querySelector('.phist, .pthen') && !window.__live.hidden && window.__live.isConnected && document.getElementById('view').scrollTop === window.__top"),
        // put back to before that, and undone
        s("PagesHistoryRestore", "(() => { document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'History'); const p = setInterval(() => { const l = document.querySelectorAll('.phist .hitem'); if (l.length < 3) return; clearInterval(p); l[2].click(); setTimeout(() => __w.click('.phist .hfoot button', 'Restore'), 600); }, 100); })()", "=!document.querySelector('.phist, .pthen') && [...document.querySelectorAll('.c-toast')].at(-1)?.textContent.includes('The page is as it was: Today') && document.querySelectorAll('.pages-screen .blk').length > 1 && ![...document.querySelectorAll('.pages-screen .blk .txt')].some((t) => t.textContent === 'Call the shop')"),
        s("PagesHistoryUndone", "[...document.querySelectorAll('.c-toast')].at(-1).querySelector('button').click()", "=[...document.querySelectorAll('.pages-screen .blk .txt')].some((t) => t.textContent === 'Call the shop')"),
        s("PagesSearch", "import('./app.js').then((m) => m.go('pages', { query: 'Welcome' }))", "=[...document.querySelectorAll('.psearch .phit b')].some((b) => b.textContent === 'Welcome')"),
        // a file of the account's, embedded from the slash menu
        s("PagesFile", "import('./app.js').then((m) => m.go('pages', {})).then(() => setTimeout(() => { __w.click('.pages-screen .tail'); const t = [...document.querySelectorAll('.pages-screen .blk .txt')].at(-1); t.focus(); t.textContent = '/file from files'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); }, 400))", "=document.querySelectorAll('.pages-pop .fcard').length >= 1"),
        // (its panel closes like a menu when the window is left)
        s("PagesFilePicked", "(() => { if (!document.querySelector('.pages-pop')) __w.click('.filecard .plain-btn', 'Choose file'); setTimeout(() => { window.__picked = document.querySelector('.pages-pop .fname').textContent; __w.click('.pages-pop .fcard'); }, 500); })()", "=!document.querySelector('.pages-pop') && !!window.__picked && [...document.querySelectorAll('.pages-screen .filecard .fcard:not(:disabled) .fname')].some((f) => f.title === window.__picked)"),
        // Delete asks nothing, and says how to put it back
        s("PagesDelete", "document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Delete')", "=!document.querySelector('.c-popup') && document.querySelector('.c-toast .words')?.textContent === 'Welcome is in Deleted' && ![...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Welcome')"),
        s("PagesDeleteBack", "__w.click('.c-toast:last-child button', 'Undo')", "=!document.querySelector('.c-toast') && [...document.querySelectorAll('.pages-side .leaf .label')].some((l) => l.textContent === 'Welcome') && document.querySelector('.pages-screen .ptitle')?.textContent === 'Welcome'"),
        // Settings, Pages: one column, and the way back
        s("PagesSettings", "__w.menu('Pages settings')", "=document.querySelector('.aset[data-app=pages] .aset-head h1')?.textContent === 'Pages settings' && document.querySelector('.aset-head c-button button')?.textContent.trim() === '← Pages' && document.querySelectorAll('.aset c-toggle').length === 2"),
        s("PagesSettingsBack", "__w.click('.aset-head c-button button')", ".pages-screen .pages-side"),
        // in a shared space only that space's pages, never the person's own
        s("PagesSpace", "__w.click('c-header .space'); [...document.querySelectorAll('c-header .spaces [role=menuitemradio]')].find((b) => b.querySelector('.sname').textContent === 'ourfamily').click()", "=document.querySelector('c-header .space .sname')?.textContent === 'ourfamily' && document.querySelectorAll('.home-page .app[data-key=pages]').length === 0"),
        s("PagesSpaceOpen", "import('./app.js').then((m) => m.go('pages', {}))", "=(() => { const side = document.querySelector('.pages-side')?.textContent.toLowerCase() ?? ''; return side.includes('ourfamily') && side.includes('family trip') && !side.includes('private') && !side.includes('welcome') && !side.includes('costs') && !side.includes('import'); })()"),
        s("PagesSpaceSearch", "import('./app.js').then((m) => m.go('pages', { query: 'trip' }))", "=[...document.querySelectorAll('.psearch .phit b')].map((b) => b.textContent).join() === 'Family trip'"),
        s("PagesSpaceBack", "__w.click('c-header .space'); [...document.querySelectorAll('c-header .spaces [role=menuitemradio]')].find((b) => b.querySelector('.sname').textContent === 'david').click()", "=document.querySelector('c-header .space .sname')?.textContent === 'david'"),
        // what the app could not take from another device is said under the tree
        s("PagesProblems", "__w.world({ pagesProblems: true }).then(() => import('./app.js')).then((m) => m.go('pages', {}))", "=document.querySelector('.psaid summary')?.textContent === '1 change from another device could not be taken'"),
        // the world's Pages set back; Pages stays on Home, as every app does
        s("PagesOff", "__w.world({ pages: false, pagesProblems: false }).then(() => import('./app.js')).then((m) => m.refresh().then(() => m.go('home')))", "=document.querySelectorAll('.apps .app').length > 0 && Boolean(document.querySelector('.apps .app[data-key=pages]'))"),
        // Passwords (docs/design/passwords.md): on Home from the start, before it is turned on; its first
        // use sets it up in the app (the PIN, then the list, with a one-time code read off the page); its
        // settings are its own page (no tab in Settings, the old link opens it); turning it off here
        // leaves the tile and the next use is a first one again
        still("PasswordsOff", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.apps .app[data-key=passwords]')", "the section starts from Home, where Passwords is"),
        s("PasswordsFirstUse", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords') && !!document.querySelector('.locked.over form c-button')"),
        // the first use holds nothing: the first screen with its three actions, the sidebar with All picked and no
        // Items, Sends or Emergency; a login is added from it, the list and its detail follow, search that
        // finds nothing says so, "/" goes to the search, and the settings page holds Emergency access
        s("PasswordsStarted", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=document.querySelector('.pw-first h1')?.textContent === 'Your passwords start here' && document.querySelectorAll('.pw-act').length === 3 && new Set([...document.querySelectorAll('.pw-act')].map((c) => Math.round(c.getBoundingClientRect().top))).size === 1 && getComputedStyle(document.querySelector('.pw-listcol')).display === 'none' && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !/\\b(Items|Sends|Emergency)\\b/.test(document.querySelector('.pw').innerText) && !document.querySelector('.locked.over')"),
        // each section with nothing in it says so with its one action, and stands out as the one chosen
        s("PasswordsEmptySections", "window.__empty = []; (async () => { for (const [name, words, act] of [['Logins', 'No logins yet', 'Add a login'], ['Passkeys', 'No passkeys yet', 'Add a login'], ['Cards', 'No cards yet', 'Add a card'], ['Notes', 'No notes yet', 'Add a note'], ['Identities', 'No identities yet', 'Add an identity'], ['Shared links', 'No shared links yet', 'Share a secret']]) { __w.click('.pw-side c-sidenav button', name); await new Promise((r) => setTimeout(r, 250)); const e = document.querySelector('#pw-list c-empty'); if (!e?.checkVisibility() || !e.textContent.includes(words) || e.querySelector('c-button')?.textContent.trim() !== act || !document.querySelector('.pw-side [aria-selected=true]')?.textContent.includes(name)) window.__empty.push(name); } window.__empty.push('done'); })()", "=window.__empty.join() === 'done' && !/\\b(Items?|Sends?|Emergency)\\b/.test(document.querySelector('.pw').innerText)"),
        s("PasswordsEmptyCards", "__w.click('.pw-side c-sidenav button', 'Cards')", "=document.querySelector('#pw-list c-empty b')?.textContent === 'No cards yet'"),
        s("PasswordsEmptyLink", "__w.click('.pw-side c-sidenav button', 'Shared links'); setTimeout(() => __w.click('#pw-list c-empty c-button', 'Share a secret'), 300)", "=document.querySelectorAll('.pw-form c-field').length === 3 && !!document.querySelector('.pw-form c-select') && !document.querySelector('.pw input:not(c-field input, c-search input), .pw select:not(c-select select)')"),
        s("PasswordsEmptyLinkCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-form') && !!document.querySelector('#pw-list c-empty')"),
        s("PasswordsEmptyAll", "__w.click('.pw-side c-sidenav button', 'All')", "=document.querySelectorAll('.pw-act').length === 3"),
        s("PasswordsAddLogin", "__w.click('.pw-act c-button', 'Add a login')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSaved", "__w.type('.pw-name-input', 'Bank'); __w.click('.pw-ihead c-button', 'Save')", "=/^\\d{3} \\d{3}$/.test(document.querySelector('.pw-totp')?.textContent ?? '') && document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && document.querySelector('c-sidenav [aria-selected=true] .count')?.textContent === '1'"),
        s("PasswordsSearchNone", "__w.type('#pw-search input', 'zzzz')", "=document.querySelector('c-empty b')?.textContent === 'Nothing matches “zzzz”' && !!document.querySelector('c-empty c-button')"),
        s("PasswordsSearchClear", "__w.click('c-empty c-button')", "=!!document.querySelector('c-listitem') && !document.querySelector('c-empty')"),
        // edit in place, the generator beside the password: its panel holds a generated password, Use this
        // puts it in the field (20 characters), and Cancel leaves the item as it was
        still("PasswordsPick", "__w.click('c-listitem')", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && !!document.querySelector('.pw-ihead c-button')", "Passwords opens with its first item picked: a click on it keeps it"),
        s("PasswordsEdit", "__w.click('.pw-ihead c-button', 'Edit')", "=document.querySelectorAll('.pw-form c-field').length >= 5 && !!document.querySelector('.pw-pwrow c-button') && !document.querySelector('.pw-genpanel')"),
        s("PasswordsGenerate", "__w.click('.pw-pwrow c-button')", "=document.querySelector('.pw-genpanel .pw-gen')?.textContent.length === 20 && !!document.querySelector('.pw-genpanel c-slider') && !!document.querySelector('.pw-genpanel c-meter')"),
        s("PasswordsUse", "__w.click('.pw-genpanel c-button', 'Use this')", "=!document.querySelector('.pw-genpanel') && document.querySelector('.pw-pwrow c-field').value.length === 20 && !document.querySelector('.pw-unsaved').hidden"),
        // the password was changed by Use this, so Cancel asks; Discard leaves the item as it was
        s("PasswordsCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsCancelDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-form') && document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'"),
        // the keys: n starts a new item (its name field is there), the arrows and Enter move along the list
        // saving an edit: Edit, Save puts the item back to its detail with a "Saved" said
        s("PasswordsEditSave", "__w.click('.pw-ihead c-button', 'Edit')", "=!!document.querySelector('.pw-form')"),
        s("PasswordsSaveDone", "__w.click('.pw-ihead c-button', 'Save')", "=!document.querySelector('.pw-form') && !!document.querySelector('c-copyfield') && /Saved/.test(document.body.innerText)"),
        s("PasswordsKeyN", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'n', bubbles: true }))", "=!!document.querySelector('.pw-name-input') && !document.querySelector('c-listitem[aria-selected=true]')"),
        s("PasswordsKeyNCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-form')"),
        still("PasswordsKeyEnter", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'", "Cancel picked the item again: Enter must leave it picked"),
        // c copies the picked item's password, really, and it is gone after its time; one copied by another
        // program meanwhile stays
        s("PasswordsKeyC", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); window.__clip = (put) => import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'walk_clipboard', put } })); setTimeout(() => __clip().then((t) => { window.__had = t; }), 500)", "=/Password copied/.test(document.body.innerText) && typeof __had === 'string' && __had.length > 5"),
        s("PasswordsCopyGone", "window.__now = 1; setTimeout(() => __clip().then((t) => { window.__now = t; }), 2600)", "=__now === null"),
        s("PasswordsCopyOthers", "window.__now = 1; document.dispatchEvent(new KeyboardEvent('keydown', { key: 'c', bubbles: true })); setTimeout(() => __clip('from elsewhere'), 500); setTimeout(() => __clip().then((t) => { window.__now = t; }), 3200)", "=__now === 'from elsewhere'"),
        // u the username, by the page: the walk's page may refuse the clipboard, so either answer proves the key
        // reached copy(), and the toast names what was copied
        s("PasswordsKeyU", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'u', bubbles: true }))", "=/Username (copied|could not be copied)/.test(document.body.innerText)"),
        // the arrows: the walk's world holds one item, so ArrowDown and ArrowUp keep it picked (they stop at the ends)
        still("PasswordsArrows", "document.activeElement?.blur(); for (const k of ['ArrowDown', 'ArrowDown', 'ArrowUp']) document.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank' && document.querySelectorAll('c-listitem').length === 1", "one item: the arrows stop at the ends and keep it picked"),
        // two logins (Cafe is asked for): ArrowDown moves to the next, ArrowUp back, and they stop at the ends
        s("PasswordsMore", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'more' } }).then(() => m.go('home')))", "=!!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsTwoItems", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelectorAll('c-listitem').length === 2"),
        s("PasswordsArrowDown", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Cafe'"),
        s("PasswordsArrowUp", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowUp', bubbles: true }))", "=document.querySelector('c-listitem[aria-selected=true] .title')?.textContent === 'Bank'"),
        s("PasswordsSlash", "document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent('keydown', { key: '/', bubbles: true }))", "=!!document.activeElement?.closest('#pw-search')"),
        // an entry or a Send being typed and not saved: leaving it any way asks first (Save, Discard, Keep
        // editing); nothing changed asks nothing; another app and back keeps it, the Passwords closing drops it
        still("PasswordsPickBank", "__w.click('c-listitem', 'Bank')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank'", "ArrowUp picked it: a click on it keeps it"),
        // an item's file goes where the person says
        s("PasswordsAttachment", "__w.kept('key.txt'); [...document.querySelectorAll('.pw c-row')].find((r) => r.querySelector('.title').textContent === 'key.txt').querySelectorAll('.act').forEach((b) => { if (b.textContent === 'Save') b.click(); })", "=window.__kept?.text === 'the spare key'"),
        s("PasswordsCleanEdit", "__w.click('.pw-ihead c-button', 'Edit')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsCleanCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup')"),
        s("PasswordsTyped", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 2')", "=document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsCancelAsks", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && ['Save', 'Discard', 'Keep editing'].every((t) => [...document.querySelectorAll('.c-popup c-button')].some((b) => b.textContent.trim() === t)) && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsKeep", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsNewAsks", "__w.click('.pw-top c-button', 'New')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && document.querySelector('.pw-name-input')?.value === 'Bank 2'"),
        s("PasswordsKeepNew", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup')"),
        s("PasswordsTabAsks", "__w.click('c-sidenav button', 'Logins')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepTab", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All')"),
        s("PasswordsLockAsks", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepLock", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && !!document.querySelector('.pw-name-input')"),
        s("PasswordsCloseAsks", "window.dispatchEvent(new CustomEvent('commonty-leaving', { detail: 'close' }))", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsKeepClose", "__w.click('.c-popup c-button', 'Keep editing')", "=!document.querySelector('.c-popup') && !!document.querySelector('.pw-name-input')"),
        s("PasswordsAnotherApp", "import('./app.js').then((m) => m.go('home'))", "=!document.querySelector('.c-popup') && !!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 2' && !document.querySelector('.c-popup')"),
        s("PasswordsDiscardAsk", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && document.querySelector('.pw-it h1')?.textContent === 'Bank'"),
        s("PasswordsTypedAgain", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 3'); __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSaveIt", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && /Saved/.test(document.body.innerText)"),
        s("PasswordsSendTyped", "__w.click('c-sidenav button', 'Shared links')", "=!!document.querySelector('#pw-list c-empty c-button')"),
        s("PasswordsSendNew", "__w.click('#pw-list c-empty c-button')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSendTypedText", "__w.type('.pw-name-input', 'Note'); __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this shared link?' && !!document.querySelector('.pw-name-input')"),
        s("PasswordsSendDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsItemsTab", "__w.click('c-sidenav button', 'All')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !!document.querySelector('.pw-ihead c-button')"),
        // a save that worked counts as saved though the list cannot be read again; two questions are one; typed during
        // a slow save stays (a new entry's second save carries the id the first one got); Save pressed twice saves once
        s("PasswordsEditForFail", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 7'); import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'breakItems' } }))", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsTabAsksAgain", "__w.click('c-sidenav button', 'Logins')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSaveListFails", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input') && document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('Logins')"),
        s("PasswordsBackToItems", "__w.click('c-sidenav button', 'All')", "=document.querySelector('c-sidenav [aria-selected=true]')?.textContent.includes('All') && !!document.querySelector('.pw-ihead c-button')"),
        s("PasswordsOneQuestion", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 8'); for (let i = 0; i < 3; i++) window.dispatchEvent(new CustomEvent('commonty-leaving', { detail: 'lock' }))", "=document.querySelectorAll('.c-popup').length === 1 && document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsOneAnswer", "__w.click('.c-popup c-button', 'Keep editing')", "=document.querySelectorAll('.c-popup').length === 0 && document.querySelector('.pw-name-input')?.value === 'Bank 8'"),
        s("PasswordsDiscardEight", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsDiscardEightDone", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        still("PasswordsSlowOn", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'slow', on: true } }))", "=true", "only the walk's storage grows slow: nothing on the page says so"),
        s("PasswordsNewForSlow", "__w.click('.pw-top c-button', 'New')", "=!!document.querySelector('.pw-name-input')"),
        s("PasswordsSlowSave", "__w.type('.pw-name-input', 'N1'); __w.click('.pw-ihead c-button', 'Save'); __w.click('.pw-ihead c-button', 'Save'); __w.type('.pw-name-input', 'N1!')", "=/Saved/.test(document.body.innerText) && document.querySelector('.pw-name-input')?.value === 'N1!'"),
        s("PasswordsSlowCounts", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } }).then((c) => { document.body.dataset.saves = c.saves; document.body.dataset.lastId = c.lastId; }))", "=document.body.dataset.lastId === '' && Number(document.body.dataset.saves) >= 1"),
        s("PasswordsSlowStillDirty", "document.body.dataset.before = document.body.dataset.saves; __w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsSlowSaveAgain", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsSlowCountsAgain", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } }).then((c) => { document.body.dataset.saves = c.saves; document.body.dataset.lastId = c.lastId; }))", "=document.body.dataset.lastId === '44444444-4444-4444-8444-444444444444' && Number(document.body.dataset.saves) === Number(document.body.dataset.before) + 1"),
        s("PasswordsSlowOff", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'slow', on: false } })); __w.click('c-listitem', 'Bank')", "=!!document.querySelector('.pw-ihead c-button')"),
        // the lock pressed with another app on screen (here() is none): Save from the question really stores the
        // entry and the lock goes on; a save that fails leaves the app unlocked with the text still there
        s("PasswordsHomeTyped", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 6')", "=document.querySelector('.pw-name-input')?.value === 'Bank 6'"),
        s("PasswordsHomeGo", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.home-page .apps') && !document.querySelector('.pw')"),
        s("PasswordsHomeLock", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?' && !document.querySelector('.pw')"),
        s("PasswordsHomeSave", "__w.click('.c-popup c-button', 'Save')", ".locked c-pin#pin"),
        s("PasswordsHomeUnlock", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", ".home-page .apps"),
        s("PasswordsHomeStored", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'counts' } })).then((c) => { document.body.dataset.stored = c.lastName; })", "=document.body.dataset.stored === 'Bank 6'"),
        s("PasswordsFailOpen", "__w.click('.apps .app[data-key=passwords]')", "=!!document.querySelector('.locked.over c-pin input') || !!document.querySelector('.pw-ihead')"),
        still("PasswordsFailUnlock", "if (document.querySelector('.locked.over c-pin input')) { __w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button'); }", "=!!document.querySelector('.pw-ihead c-button') && !document.querySelector('.locked.over')", "the PIN is typed only where Passwords had locked itself"),
        s("PasswordsFailTyped", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'failSave', on: true } })).then(() => { __w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 7'); })", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsFailGo", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.home-page .apps') && !document.querySelector('.pw')"),
        s("PasswordsFailLock", "import('./app.js').then((m) => m.lock())", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsFailSave", "__w.click('.c-popup c-button', 'Save')", "=!document.querySelector('.c-popup') && !document.querySelector('.locked') && !!document.querySelector('.home-page .apps')"),
        s("PasswordsFailBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 7'"),
        s("PasswordsFailOff", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'failSave', on: false } })).then(() => __w.click('.pw-ihead c-button', 'Cancel'))", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsFailDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-name-input')"),
        s("PasswordsClosedDrops", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 4'); window.dispatchEvent(new CustomEvent('commonty-passwords-closed'))", "=!document.querySelector('.pw')"),
        // closed by itself while typing: what was typed is kept sealed, and the form opens again where it was
        s("PasswordsReopen", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Bank 4' && !document.querySelector('.pw-unsaved').hidden && !document.querySelector('.c-popup')"),
        s("PasswordsReopenCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsReopenDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup')"),
        // Close now (in Passwords' own settings, pressed by hand) asks too
        still("PasswordsPickAgain", "__w.click('c-listitem:not(.pw-unfinished)', 'Bank')", "=!!document.querySelector('.pw-ihead c-button')", "Discard went back to it: a click on it keeps it"),
        s("PasswordsTypedForClose", "__w.click('.pw-ihead c-button', 'Edit'); __w.type('.pw-name-input', 'Bank 5')", "=document.querySelector('.pw-name-input')?.value === 'Bank 5'"),
        s("PasswordsToSettings", "import('./app.js').then((m) => m.go('passwordsSettings'))", "=!!document.querySelector('.pw-set-head')"),
        s("PasswordsCloseNowAsks", "__w.click('.pw-set c-row .act', 'Close')", "=document.querySelector('.c-popup h2')?.textContent === 'Save this entry?'"),
        s("PasswordsCloseNowDiscard", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup')"),
        s("PasswordsHomeAgain", "import('./app.js').then((m) => m.go('home'))", "=!!document.querySelector('.apps .app[data-key=passwords]')"),
        s("PasswordsUnlockAgain", "__w.click('.apps .app[data-key=passwords]')", "=!!document.querySelector('.locked.over c-pin input')"),
        // what is kept on this device is under the PIN before: asked for, and the next step gives it
        s("PasswordsEarlierPin", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'earlierPin' } })).then(() => { __w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button'); })", "=(() => { const v = document.querySelector('.locked.over'), n = [...(v?.querySelectorAll('c-button') ?? [])].map((b) => b.textContent.trim()).join(); return !!v?.textContent.includes('Enter the PIN you had before to keep 2 unfinished entries') && n === 'Keep them,Open without them,Cancel'; })()"),
        s("PasswordsOpenedAgain", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=!!document.querySelector('.pw c-sidenav') && !document.querySelector('.locked.over')"),
        // the entry discarded at Close now is gone, not back as an unfinished one
        still("PasswordsDiscardedStaysGone", "new Promise((r) => setTimeout(r, 600))", "=document.querySelectorAll('.pw c-listitem').length > 0 && !document.querySelector('.pw-unfinished') && !document.querySelector('.pw-name-input')", "what must not come back"),
        // what is typed and not saved is kept as it is typed (draft.rs) and is there again after a lock: the form
        // opens where it was, "Not saved yet", nothing of it in the page's storage; Discard drops it
        s("PasswordsDraftNew", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftType", "__w.type('.pw-name-input', 'Half done')", "=document.querySelector('.pw-name-input')?.value === 'Half done' && document.querySelector('.pw-unsaved') && !document.querySelector('.pw-unsaved').hidden"),
        s("PasswordsDraftWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.name === 'Half done')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftLock", "import('./app.js').then(async (a) => { await a.invoke('lock'); await a.refresh(); })", ".locked c-pin#pin"),
        s("PasswordsDraftHome", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", ".home-page .apps"),
        s("PasswordsDraftBack", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.pw-name-input')?.value === 'Half done' && !document.querySelector('.pw-unsaved').hidden && ![...Object.values(localStorage), ...Object.values(sessionStorage)].some((v) => String(v).includes('Half done'))"),
        s("PasswordsDraftCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        // a draft is lost only by Save or Discard of that draft: Passwords closing by itself while a NEW entry is typed
        // opens it again by itself; New item and Cancel without typing leave an older draft alone
        s("PasswordsDraftSeed", "window.__seeded = false; import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'seedDraft', name: 'older-1', item: { type: 1, name: 'Older one', login: { username: 'x', password: 'seeded-pass' } } } })).then(() => { window.__seeded = true; })", "=window.__seeded"),
        s("PasswordsDraftNewer", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftNewerType", "__w.type('.pw-name-input', 'Newer one')", "=document.querySelector('.pw-name-input')?.value === 'Newer one'"),
        s("PasswordsDraftNewerWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.name === 'Newer one')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftClosedByItself", "window.dispatchEvent(new CustomEvent('commonty-passwords-closed'))", "=!document.querySelector('.pw')"),
        s("PasswordsDraftReopen", "__w.click('.apps .app[data-key=passwords]'); new Promise((r) => setTimeout(r, 600))", "=document.querySelector('.pw-name-input')?.value === 'Newer one' && !document.querySelector('.pw-unsaved').hidden && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftNewerCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftNewerDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftBlankNew", "__w.click('.pw-top c-button', 'New')", ".pw-name-input"),
        s("PasswordsDraftBlankCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.c-popup') && document.querySelector('.pw-unfinished .title')?.textContent === 'Older one'"),
        s("PasswordsDraftStillKept", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.kept = r.drafts.map((d) => d.name).join(','); })", "=document.body.dataset.kept === 'older-1'"),
        s("PasswordsDraftOpenOlder", "__w.click('.pw-unfinished')", "=document.querySelector('.pw-name-input')?.value === 'Older one'"),
        s("PasswordsDraftOlderCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftOlderDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        s("PasswordsDraftNoneLeft", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.kept = String(r.drafts.length); })", "=document.body.dataset.kept === '0'"),
        // another folder alone is a change like what is typed: marked, and kept
        still("PasswordsDraftFolderEdit", "__w.click('c-listitem', 'Bank')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank'", "Discard went back to it: a click on it keeps it"),
        s("PasswordsDraftFolder", "__w.click('.pw-ihead c-button', 'Edit'); { const f = document.querySelector('.pw-form c-select select'); f.value = 'f1'; f.dispatchEvent(new Event('change', { bubbles: true })); }", "=document.querySelector('.pw-unsaved') && !document.querySelector('.pw-unsaved').hidden"),
        s("PasswordsDraftFolderWait", "import('./app.js').then(async (m) => { window.__draft = false; for (;;) { const r = await m.invoke('passwords', { action: { do: 'draftRead' } }); if (r.drafts.some((d) => d.item.folderId === 'f1')) break; await new Promise((n) => setTimeout(n, 100)); } window.__draft = true; }); window.__draft = false", "=window.__draft && !!document.querySelector('.pw-name-input')"),
        s("PasswordsDraftFolderKept", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'draftRead' } })).then((r) => { document.body.dataset.folder = String(r.drafts[0]?.item.folderId); })", "=document.body.dataset.folder === 'f1'"),
        s("PasswordsDraftFolderCancel", "__w.click('.pw-ihead c-button', 'Cancel')", ".pw-ask"),
        s("PasswordsDraftFolderDiscard", "__w.click('.pw-ask c-button', 'Discard')", "=!document.querySelector('.pw-name-input') && !document.querySelector('.pw-unfinished')"),
        // a browser asks for a card, over whatever shows: what is given, and whose site gets it, however long its name
        s("PasswordsCardAsk", "__w.world({ agentAskCard: 'shop.example' })", "=document.querySelector('#agent-ask .words')?.textContent === 'Chromium wants to give shop.example your card \u{201c}Everyday\u{201d}: number, expiry date and security code' && document.querySelector('#agent-ask .ask-site b')?.textContent === 'shop.example' && document.querySelector('#agent-ask .path')?.textContent === '/usr/bin/chromium'"),
        s("PasswordsCardAllow", "setTimeout(() => __w.click('#agent-ask button', 'Allow'), 1200); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 1600)", "=!document.querySelector('#agent-ask')"),
        // a payment company's frame in a shop: the company is the one that gets it
        s("PasswordsCardFrame", "__w.world({ agentAskCard: 'js.pay.example', agentCardOn: 'www.shop.example' })", "=document.querySelector('#agent-ask .words')?.textContent === 'Chromium wants to give js.pay.example, shown on www.shop.example, your card \u{201c}Everyday\u{201d}: number, expiry date and security code' && document.querySelector('#agent-ask .ask-site b')?.textContent === 'pay.example'"),
        s("PasswordsCardFrameDeny", "__w.click('#agent-ask button', 'Deny'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 400)", "=!document.querySelector('#agent-ask')"),
        s("PasswordsCardLongName", "__w.world({ agentAskCard: 'www.known-shop.com.' + 'checkout-secure-pay.'.repeat(9) + 'xn--pypal-4ve.example' })", "=(() => { const b = document.querySelector('#agent-ask .ask-site b'), c = document.querySelector('#agent-ask .agent-card'); if (b?.textContent !== 'xn--pypal-4ve.example') return false; const r = b.getBoundingClientRect(), k = c.getBoundingClientRect(); return r.left >= k.left && r.right <= k.right && r.top >= k.top && r.bottom <= Math.min(k.bottom, innerHeight) && c.scrollWidth <= c.clientWidth && document.querySelector('#agent-ask .words').textContent.includes('www.known-shop.com.checkout-secure-pay.'); })()"),
        s("PasswordsCardDeny", "__w.click('#agent-ask button', 'Deny'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 400)", "=!document.querySelector('#agent-ask')"),
        // a passkey made for a site that wants its person proven: the PIN, here and nowhere else; a wrong one keeps nothing
        s("PasswordsPasskeyAsk", "__w.world({ agentAskPasskey: 'www.bank.example' })", "=document.querySelector('#agent-ask .words')?.textContent === 'Chromium wants to save a passkey for www.bank.example in \u{201c}Bank\u{201d}' && document.querySelector('#agent-ask .ask-site b')?.textContent === 'bank.example' && !!document.activeElement?.closest('#agent-ask c-pin')"),
        s("PasswordsPasskeyWrong", "setTimeout(() => { __w.type('#agent-ask c-pin input', '111111'); __w.click('#agent-ask button', 'Allow'); }, 1200)", "=document.querySelector('.c-toast')?.textContent.includes('wrong PIN') && document.querySelector('#agent-ask c-pin').value === ''"),
        s("PasswordsPasskeyRight", "__w.type('#agent-ask c-pin input', '123456'); __w.click('#agent-ask button', 'Allow'); setTimeout(() => window.dispatchEvent(new CustomEvent('commonty-agent')), 300)", "=!document.querySelector('#agent-ask')"),
        // fifty entries: the list stays where it was when one far down is picked, and the arrow keys stay in sight
        s("PasswordsFifty", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'fifty', on: true } }).then(() => m.go('home'))).then(() => setTimeout(() => __w.click('.apps .app[data-key=passwords]'), 400))", "=document.querySelectorAll('#pw-list c-listitem').length === 50 && document.querySelector('.pw-side [aria-selected=true]').textContent.includes('50') && !/\\b(Items?|Sends?|Emergency)\\b/.test(document.querySelector('.pw').innerText)"),
        s("PasswordsFiftyPick", "document.querySelectorAll('#pw-list c-listitem')[40].scrollIntoView(); window.__at = document.querySelector('#pw-list').scrollTop; document.querySelectorAll('#pw-list c-listitem')[40].click()", "=window.__at > 500 && Math.abs(document.querySelector('#pw-list').scrollTop - window.__at) < 2 && document.querySelectorAll('#pw-list c-listitem')[40].ariaSelected === 'true'"),
        s("PasswordsFiftyArrows", "document.activeElement?.blur(); (async () => { for (let i = 0; i < 8; i++) { document.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowDown', bubbles: true })); await new Promise((r) => setTimeout(r, 60)); } })()", "=document.querySelectorAll('#pw-list c-listitem')[48].ariaSelected === 'true' && (() => { const r = document.querySelector('#pw-list [aria-selected=true]')?.getBoundingClientRect(), l = document.querySelector('#pw-list').getBoundingClientRect(); return r && r.top >= l.top - 1 && r.bottom <= l.bottom + 1; })()"),
        s("PasswordsFiftyEdit", "__w.click('.pw-ihead c-button', 'Edit')", "=!!document.querySelector('.pw-form') && document.querySelectorAll('#pw-list c-listitem')[48].ariaSelected === 'true' && (() => { const r = document.querySelector('#pw-list [aria-selected=true]')?.getBoundingClientRect(), l = document.querySelector('#pw-list').getBoundingClientRect(); return r && r.top >= l.top - 1 && r.bottom <= l.bottom + 1; })()"),
        s("PasswordsFiftyEditCancel", "__w.click('.pw-ihead c-button', 'Cancel')", "=!document.querySelector('.pw-form') && document.querySelectorAll('#pw-list c-listitem')[48].ariaSelected === 'true'"),
        s("PasswordsFiftyCards", "__w.click('.pw-side c-sidenav button', 'Cards')", "=document.querySelector('.pw-side [aria-selected=true]').textContent.includes('Cards') && document.querySelectorAll('#pw-list c-listitem').length === 5 && document.querySelector('#pw-list').scrollTop === 0"),
        s("PasswordsFiftyTrash", "__w.click('.pw-side c-sidenav button', 'Trash')", "=document.querySelector('.pw-it h1')?.textContent === 'Old forum' && !document.querySelector('.pw-top c-button')"),
        s("PasswordsFiftyLink", "__w.click('.pw-side c-sidenav button', 'Shared links')", "=document.querySelector('.pw-it h1')?.textContent === 'Wifi for guests' && document.querySelectorAll('.pw-card c-copyfield').length === 4 && !/\\b(Items?|Sends?|Emergency)\\b/.test(document.querySelector('.pw').innerText)"),
        s("PasswordsFiftyLinkEdit", "__w.click('.pw-ihead c-button', 'Edit'); setTimeout(() => { __w.type('.pw-name-input', 'Wifi'); __w.click('.pw-ihead c-button', 'Cancel'); }, 300)", "=document.querySelector('.c-popup h2')?.textContent === 'Save this shared link?' && [...document.querySelectorAll('.c-popup c-button')].map((b) => b.textContent.trim()).join() === 'Keep editing,Discard,Save'"),
        s("PasswordsFiftyLinkGone", "__w.click('.c-popup c-button', 'Discard')", "=!document.querySelector('.c-popup') && !document.querySelector('.pw-form')"),
        s("PasswordsFiftyLinkSearch", "__w.type('#pw-search input', 'zzzz')", "=document.querySelector('#pw-list c-empty b')?.textContent === 'Nothing matches \u{201c}zzzz\u{201d}'"),
        // weak and reused passwords: a list of their own, and said on the entry with the others that have it
        s("PasswordsWeakList", "__w.click('.pw-side c-sidenav button', 'Weak or reused')", "=[...document.querySelectorAll('#pw-list c-listitem')].map((r) => r.querySelector('.title').textContent).join() === 'Bakery,Bank,Bike shop' && /Weak/.test(document.querySelector('#pw-list c-listitem').textContent)"),
        s("PasswordsReused", "__w.click('#pw-list c-listitem', 'Bank')", "=document.querySelector('.pw-item c-notice')?.textContent.includes('The same password is on Bike shop.') && !document.querySelector('.pw-item c-notice').textContent.includes('violet')"),
        s("PasswordsChecksLeft", "__w.click('.pw-side c-sidenav button', 'Logins')", "=[...document.querySelectorAll('#pw-list c-listitem .title')].some((r) => r.textContent === 'Airline')"),
        s("PasswordsStrongOne", "__w.click('#pw-list c-listitem', 'Dentist')", "=document.querySelector('.pw-it h1')?.textContent === 'Dentist' && !document.querySelector('.pw-item c-notice')"),
        // a folder shared in the family: made, an entry put into it, and who sees it
        s("PasswordsFiftySharedNew", "__w.click('.pw-side c-button', 'New shared folder')", "=document.querySelector('.c-popup h2')?.textContent === 'New shared folder' && document.querySelector('.c-popup').textContent.includes('Example family')"),
        s("PasswordsFiftySharedMade", "__w.type('.c-popup c-field input', 'Household'); __w.click('.c-popup c-button', 'Create')", "=!document.querySelector('.c-popup') && document.querySelector('.pw-side [aria-selected=true]')?.textContent.includes('Household') && document.querySelector('#pw-list c-empty b')?.textContent === 'Nothing in this folder yet'"),
        s("PasswordsFiftySharedPick", "__w.click('.pw-side c-sidenav button', 'Logins'); setTimeout(() => __w.click('#pw-list c-listitem', 'Bakery'), 400)", "=document.querySelector('.pw-it h1')?.textContent === 'Bakery' && [...document.querySelectorAll('.pw-ihead c-button')].some((b) => b.textContent.trim() === 'Share')"),
        s("PasswordsFiftySharedAsk", "__w.click('.pw-ihead c-button', 'Share')", "=document.querySelector('.c-popup')?.textContent.includes('Everyone in the folder sees it, with its password')"),
        s("PasswordsFiftySharedIn", "__w.click('.c-popup c-button', 'Move it there')", "=!document.querySelector('.c-popup') && document.querySelector('.pw-it h1')?.textContent === 'Bakery' && document.querySelector('.pw-sub')?.textContent.includes('Shared by Example family')"),
        s("PasswordsFiftySharedPeople", "__w.click('.pw-top c-button', 'People')", "=document.querySelectorAll('.c-popup c-row').length === 2 && document.querySelector('.c-popup').textContent.includes('Can view')"),
        // taken off: what ben could see, to be changed where it is used
        s("PasswordsFiftySharedOff", "document.querySelectorAll('.c-popup c-row')[1].querySelector('button').click(); setTimeout(() => { const f = document.getElementById('folder-pin-off'); if (f) f.value = '123456'; __w.click('.c-popup c-button', 'Remove ben'); }, 300)", "=/ben could see this entry.*Bakery/s.test(document.querySelector('.c-popup .pw-off')?.textContent)"),
        s("PasswordsFiftySharedPeopleShut", "__w.click('.c-popup-x')", "=!document.querySelector('.c-popup')"),
        // its Trash is everybody's: there it stays, and comes back
        s("PasswordsFiftySharedTrash", "__w.click('.pw-ihead c-button', 'Edit'); setTimeout(() => { const b = () => [...document.querySelectorAll('.pw c-row button')].find((x) => x.textContent.trim() === 'Move to Trash'); b()?.click(); setTimeout(() => b()?.click(), 300); }, 400)", "=document.querySelector('#pw-list c-empty b')?.textContent === 'Nothing in this folder yet' && [...document.querySelectorAll('.pw-side c-sidenav button')].some((b) => b.textContent.includes('Trash'))"),
        s("PasswordsFiftySharedInTrash", "__w.click('.pw-side c-sidenav button', 'Trash')", "=document.querySelector('.pw-it h1')?.textContent === 'Bakery' && document.querySelector('.pw-item').textContent.includes('In Trash · Household')"),
        s("PasswordsFiftySharedBack", "[...document.querySelectorAll('.pw-item c-row button')].find((x) => x.textContent.trim() === 'Restore').click()", "=[...document.querySelectorAll('#pw-list c-listitem .title')].map((x) => x.textContent).join() === 'Old forum' && [...document.querySelectorAll('.pw-side c-sidenav button')].some((b) => /Household\\s*1/.test(b.textContent))"),
        s("PasswordsFiftyOver", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'fifty', on: false } }).then(() => m.go('home'))).then(() => setTimeout(() => __w.click('.apps .app[data-key=passwords]'), 400))", "=[...document.querySelectorAll('#pw-list c-listitem')].some((r) => r.textContent.includes('Bank')) && document.querySelectorAll('#pw-list c-listitem').length < 5"),
        // two devices changed one entry: each part is chosen, and one entry is made of the two
        s("PasswordsTwo", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'two' } }).then(() => m.go('home'))).then(() => setTimeout(() => __w.click('.apps .app[data-key=passwords]'), 400))", "=[...document.querySelectorAll('#pw-list c-listitem')].some((r) => r.textContent.includes('conflict, phone'))"),
        s("PasswordsTwoPick", "[...document.querySelectorAll('#pw-list c-listitem')].find((r) => r.textContent.includes('conflict, phone')).click()", "=[...document.querySelectorAll('.pw-item c-row .title')].some((r) => r.textContent === 'Two devices changed this entry')"),
        s("PasswordsTwoChoose", "[...document.querySelectorAll('.pw-item c-row button')].find((b) => b.textContent.trim() === 'Choose').click()", "=(() => { const b = document.querySelector('.pw-choose'); return !!b && ['Which Bank?', 'ana@new.example', 'From phone', 'Kept from both', 'key.txt', 'As it is now', 'Only from phone'].every((w) => b.innerText.includes(w)) && !b.innerText.includes('made up on the phone'); })()"),
        s("PasswordsTwoCancel", "__w.click('.c-popup c-button', 'Cancel')", "=!document.querySelector('.pw-choose') && document.querySelector('.pw-it h1').textContent.includes('conflict')"),
        s("PasswordsTwoAgain", "[...document.querySelectorAll('.pw-item c-row button')].find((b) => b.textContent.trim() === 'Choose').click(); setTimeout(() => document.querySelector('.pw-choose section[aria-label=Username] input[value=other]').click(), 400)", "=document.querySelector('.pw-choose section[aria-label=Username] input[value=other]')?.checked === true && document.querySelector('.pw-choose section[aria-label=Password] input[value=now]')?.checked === true"),
        s("PasswordsTwoSaved", "__w.click('.c-popup c-button', 'Save this entry')", "=!document.querySelector('.pw-choose') && document.querySelector('.pw-it h1')?.textContent === 'Bank' && ![...document.querySelectorAll('#pw-list c-listitem')].some((r) => r.textContent.includes('conflict'))"),
        s("PasswordsSettings", "document.activeElement?.blur(); __w.menu('Passwords settings')", "=document.querySelector('.pw-set-head h1')?.textContent === 'Passwords settings' && ['Stay open after unlock', 'Website icons', 'Bitwarden apps', 'Import and export', 'Emergency access', 'Turn off on this device'].every((t) => [...document.querySelectorAll('.pw-set c-row .title')].some((r) => r.textContent === t))"),
        // looking for leaked passwords is off until somebody turns it on, and names who is asked
        s("PasswordsLeaksOff", "", "=(() => { const r = [...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title')?.textContent === 'Look for leaked passwords'); return !!r && r.textContent.includes('haveibeenpwned.com') && r.querySelector('c-toggle')?.checked === false; })()"),
        // all of it kept on this device, and let go of
        s("PasswordsKept", "document.querySelector('.pw-set c-keep button').click()", "=!!document.querySelector('.pw-set c-keep.kept')"),
        s("PasswordsLetGo", "document.querySelector('.pw-set c-keep button').click()", "=!!document.querySelector('.pw-set c-keep') && !document.querySelector('.pw-set c-keep.kept')"),
        // where Monty opens it: its links, and a page of its settings
        s("PasswordsPlaceLinks", "document.dispatchEvent(new CustomEvent('monty-go', { detail: { place: 'passwords.sends', item: null } }))", "=document.querySelector('.pw c-sidenav [aria-selected=true]')?.textContent.startsWith('Shared links')"),
        s("PasswordsPlaceEmergency", "document.dispatchEvent(new CustomEvent('monty-go', { detail: { place: 'passwords.emergency', item: null } }))", "=document.querySelector('.pw-set-head h1')?.textContent === 'Emergency access'"),
        s("PasswordsPlaceAll", "document.dispatchEvent(new CustomEvent('monty-go', { detail: { place: 'passwords.browse', item: null } }))", "=document.querySelector('.pw c-sidenav [aria-selected=true]')?.textContent.startsWith('All')"),
        s("PasswordsPlaceSettings", "document.dispatchEvent(new CustomEvent('monty-go', { detail: { place: 'passwords.settings', item: null } }))", "=document.querySelector('.pw-set-head h1')?.textContent === 'Passwords settings'"),
        // the Bitwarden apps' server and certificate: said first, and nothing done after a no
        s("PasswordsAppsAsk", "[...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Bitwarden apps').querySelector('.act').click()", "=__w.popped('Set up the Bitwarden apps?') && document.querySelector('.c-popup-text').textContent.includes('certificate')"),
        s("PasswordsAppsNo", "[...document.querySelectorAll('.c-popup-foot button')].find((b) => b.textContent === 'Cancel').click()", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Bitwarden apps')?.querySelector('.act').textContent === 'Set up'"),
        // an export asks where in the system's own dialog (walk_dialog.rs is the hand in it), is on the disk
        // there and says so; the dialog closed says nothing and keeps the password typed
        s("PasswordsExportPage", "[...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Import and export').querySelector('.act').click()", "=!!document.querySelector('#export-password input')"),
        s("PasswordsExportNowhere", "window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_save', cancel: true } }).then(() => { __w.type('#export-password input', 'open sesame'); __w.click('c-button', 'Export as JSON'); setTimeout(async () => { window.__asked = await window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_saved' } }); }, 4000); })", "=window.__asked?.dialogs === 1 && document.querySelector('#export-password').value === 'open sesame' && !document.querySelector('.c-toast')"),
        s("PasswordsExported", "window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_save' } }).then(() => { __w.kept('commonty-passwords.json'); __w.click('c-button', 'Export as JSON'); })", "=window.__kept?.text === '{\"protected\":true}' && document.querySelector('#export-password').value === ''"),
        s("PasswordsExportedZip", "__w.kept('commonty-passwords.zip'); __w.click('c-button', 'Export with attachments (zip)')", "=window.__kept?.text === 'PK zip'"),
        // somebody who switches: a 1Password export with every kind of entry, read by the app's own import, says
        // what it would add; then each entry stands in the list and opens with what was typed in it
        s("PasswordsImportShown", "window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_1pux' } }).then((r) => { const d = new DataTransfer(); d.items.add(new File([Uint8Array.from(atob(r.file), (c) => c.charCodeAt(0))], 'ana.1pux')); document.querySelector('#import-file').files = d.files; __w.click('c-button', 'Show what would be added'); })", "=document.querySelector('.import-result')?.innerText.includes('24 to add · 3 logins · 19 notes · 1 card · 1 identity · 3 attachments') && !document.querySelector('.import-result details')"),
        s("PasswordsImported", "__w.click('.import-result c-button', 'Add 24 items')", "=document.querySelector('.import-result')?.innerText.includes('Added 24 items') && document.querySelector('.import-result').innerText.includes('3 attachments')"),
        s("PasswordsImportList", "import('./app.js').then((m) => m.go('passwords')).then(() => __w.click('c-sidenav [role=tab]', 'All'))", "=document.querySelectorAll('.pw c-listitem').length === 26 && [...document.querySelectorAll('.pw c-listitem .title')].filter((t) => t.textContent === 'Flat contract').length === 2"),
        s("PasswordsImportEach", "(async () => { const want = { 'Corner shop': 'https://s24.shop.example', 'Blue card': 'Lake Bank', 'Alarm steps': 'The end of it.', 'Ana Moreno': '1 Lake Road', 'Old router page': 'http://router.example', 'Flat contract': 'contract.txt', 'Photo editor': 'MADE-UP-0001', 'Lake Bank': 'MADEUPXX', 'Stock database': 'db.example', 'Driving licence': '2031-07', 'Fishing licence': 'Perch', 'Library card': '2019-09', 'Passport': '1955-01-01', 'Bakery points': 'P-0000', 'Social insurance': 'Ana Moreno', 'Shop Wi-Fi': 'wpa3', 'Till server': 'till.example', 'Shop mail': 'imap.example', 'Parcel service': 'bearer', 'Checkup': 'Dr Example', 'Deploy key': 'ssh-ed25519 MADEUP', 'Savings wallet': 'made-up-address', 'Sign in with the shop': 'Corner shop' }; const bad = []; for (const [name, text] of Object.entries(want)) { __w.click('.pw c-listitem', name); await new Promise((r) => setTimeout(r, 60)); if (document.querySelector('.pw-it h1')?.textContent !== name || !document.querySelector('.pw-item').innerText.includes(text)) bad.push(name); } document.body.dataset.each = Object.keys(want).length + ' seen' + bad.map((b) => ', not ' + b).join(''); })()", "=document.body.dataset.each === '23 seen'"),
        s("PasswordsImportCard", "__w.click('.pw c-listitem', 'Blue card')", "=document.querySelector('.pw-it h1')?.textContent === 'Blue card'"),
        s("PasswordsImportIdentity", "__w.click('.pw c-listitem', 'Ana Moreno')", "=document.querySelector('.pw-it h1')?.textContent === 'Ana Moreno'"),
        s("PasswordsImportPassport", "__w.click('.pw c-listitem', 'Passport')", "=document.querySelector('.pw-it h1')?.textContent === 'Passport'"),
        s("PasswordsImportKey", "__w.click('.pw c-listitem', 'Deploy key')", "=document.querySelector('.pw-it h1')?.textContent === 'Deploy key'"),
        s("PasswordsImportFile", "__w.click('.pw c-listitem', 'Flat contract')", "=document.querySelector('.pw-it h1')?.textContent === 'Flat contract' && [...document.querySelectorAll('.pw c-row .title')].some((x) => x.textContent === 'contract.txt')"),
        s("PasswordsImportLogin", "__w.click('.pw c-listitem', 'Corner shop')", "=document.querySelector('.pw-it h1')?.textContent === 'Corner shop' && /1 older password kept/.test(document.querySelector('.pw-foot')?.textContent ?? '')"),
        // the same file again adds nothing twice
        s("PasswordsImportAgain", "import('./app.js').then((m) => m.go('passwordsSettings')).then(() => new Promise((r) => setTimeout(r, 400))).then(() => { [...document.querySelectorAll('.pw-set c-row')].find((r) => r.querySelector('.title').textContent === 'Import and export').querySelector('.act').click(); return window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_1pux' } }); }).then((r) => { const d = new DataTransfer(); d.items.add(new File([Uint8Array.from(atob(r.file), (c) => c.charCodeAt(0))], 'ana.1pux')); document.querySelector('#import-file').files = d.files; __w.click('c-button', 'Show what would be added'); })", "=document.querySelector('.import-result')?.innerText.includes('24 already here') && document.querySelector('.import-result').innerText.includes('Nothing to add')"),
        s("PasswordsOldLink", "window.__left = false; import('./app.js').then((m) => { m.go('home'); window.__left = !document.querySelector('.pw-set-head'); m.go('settings', { tab: 'passwords' }); })", "=window.__left && !!document.querySelector('.pw-set-head h1')"),
        s("PasswordsNoTab", "import('./app.js').then((m) => m.go('settings', { tab: 'device' }))", "=!!document.querySelector('c-sidenav') && !document.querySelector('c-sidenav').tabs.some((t) => t.label === 'Passwords')"),
        // the app's mark is the padlock where the apps are listed too, and the Lock action is not it
        s("PasswordsAppsRow", "import('./app.js').then((m) => m.go('settings', { tab: 'apps' }))", "=[...document.querySelectorAll('c-row')].find((r) => r.querySelector('.title')?.textContent === 'Passwords')?.querySelector('.icon')?.classList.contains('i-padlock')"),
        s("PasswordsTurnOff", "import('./app.js').then((m) => m.go('passwordsSettings')).then(() => new Promise((r) => setTimeout(r, 400))).then(() => __w.click('.pw-set c-row .act', 'Turn off'))", ".pw-set c-row .act.danger"),
        s("PasswordsOffAgain", "__w.click('.pw-set c-row .act.danger')", "=!!document.querySelector('.home-page .apps .app[data-key=passwords]')"),
        s("PasswordsFirstAgain", "__w.click('.apps .app[data-key=passwords]')", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords')"),
        s("PasswordsCancelled", "__w.click('.locked.over c-button button', 'Cancel')", "=!document.querySelector('.locked.over') && !!document.querySelector('.home-page .apps')"),
        // every app there is, the network gone: it opens, it shows what it has,
        // and no error stands in its place. The list is the window's own, so a
        // new app is in it (docs/design/storage.md, Kept on this device). After
        // every app's own steps: some of them want a page never opened before. That
        // no box answered may stand in the console: here it is so
        s("OfflineLast", "import('./app.js').then((m) => { m.go('home'); return __w.world({ offline: true }); })", "#offline:not([hidden]) c-button"),
        s("OfflineEveryApp", "(async () => { const [a, l] = await Promise.all([import('./app.js'), import('./apps.js')]); window.__off = null; const e0 = window.__errors.length; const bad = [], pause = (ms) => new Promise((r) => setTimeout(r, ms)); \
          for (const app of l.built()) { document.querySelectorAll('.c-toast').forEach((t) => t.remove()); a.go(app.screen); \
            const main = () => document.querySelector('main') ?? document.body, drawn = () => main().innerText.trim().length > 0; \
            for (let i = 0; i < 30 && !drawn(); i++) await pause(100); await pause(500); \
            const wrong = [...document.querySelectorAll('c-empty')].filter((e) => e._failure).map((e) => e.textContent).concat([...document.querySelectorAll('.c-toast')].filter((t) => t.matches('.error, [role=alert]')).map((t) => t.textContent)); \
            if (!drawn()) bad.push(app.key + ' shows nothing'); if (wrong.length) bad.push(app.key + ': ' + wrong.join(' | ')); } \
          a.go('home'); await pause(300); window.__errors.push(...window.__errors.splice(e0).filter((e) => e !== 'console.error: the boxes did not answer')); window.__off = bad; })()", "=window.__off && (window.__note = window.__off.join('; ') || 'every app opens') && !window.__off.length"),
        s("OfflineOver", "__w.click('#offline c-button button', 'Try now')", "#offline[hidden]"),
        s("Locked", "__w.menu('Lock')", ".locked c-pin#pin"),
        s("ForgotPin", "__w.click('.locked .link', 'Forgot PIN? Sign in another way')", "=document.querySelector('.gate h1')?.textContent === 'Sign in another way' && !document.querySelector('#left-behind')"),
        s("ForgotPinBack", "__w.click('.gate .link', 'Back')", ".locked c-pin#pin"),
        s("ForgotPinFiles", "__w.world({ filesAlone: 3 }).then(async () => { await (await import('./app.js')).refresh(); __w.click('.locked .link', 'Forgot PIN? Sign in another way'); })", "=document.querySelector('#left-behind')?.textContent.includes('3 files on this device are not in your storage yet. If you sign in another way they are lost. Unlock with your PIN to keep them.')"),
        s("ForgotPinFilesBack", "__w.click('.gate .link', 'Back'); __w.world({ filesAlone: 0, appsAlone: 2 }).then(async () => (await import('./app.js')).refresh())", ".locked c-pin#pin"),
        s("ForgotPinApps", "__w.click('.locked .link', 'Forgot PIN? Sign in another way')", "=document.querySelector('#left-behind')?.textContent.includes('2 changes in apps such as Passwords and Pages are not in your storage yet. If you sign in another way they are lost. Unlock with your PIN to keep them.')"),
        s("ForgotPinAppsBack", "__w.click('.gate .link', 'Back'); __w.world({ appsAlone: 0 }).then(async () => (await import('./app.js')).refresh())", ".locked c-pin#pin"),
        // unlocked on a slow network: Home within 300 ms of pressing Unlock,
        // nothing on the network waited for (device.rs, an_unlock_waits_on_no_box)
        still("UnlockSlowNetwork", "__w.world({ netSlow: 800 })", ".locked c-pin#pin", "only the walk's network changes: the page stays as it is"),
        s("UnlockToHome", "(() => { window.__homeMs = -1; const t = performance.now(); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); const look = () => { if (document.querySelector('.home-page .apps')) window.__homeMs = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; requestAnimationFrame(look); })()", "=window.__homeMs >= 0 && window.__homeMs < 300"),
        still("UnlockFastNetwork", "__w.world({ netSlow: 0 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        // storage.md, Reading on the device: with every box and service slow,
        // each screen that reads storage draws its content within 300 ms from
        // what the device holds (`from_device`), never waiting on the network
        still("DrawsFromDeviceSlow", "__w.world({ netSlow: 3000 })", ".home-page .apps", "only the walk's network changes: the page stays as it is"),
        s("DrawsFromDeviceFiles", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('files'); const look = () => { if (document.querySelector('.fs-body [data-id], .fs-body c-empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceMail", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('mail'); const look = () => { if (document.querySelector('.mail .items .msg, .mail .items .nothing')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        // and with the mail service dead: the same list, within the same time
        s("DrawsFromDeviceMailDead", "(async () => { window.__fp = -1; const m = await import('./app.js'); await __w.world({ offline: true }); m.go('home'); const t = performance.now(); m.go('mail'); const look = () => { if (document.querySelector('.mail .items .msg, .mail .items .nothing')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        still("DrawsFromDeviceMailBack", "__w.world({ offline: false })", ".mail .items", "only the walk's network changes: the page stays as it is"),
        s("DrawsFromDevicePhotos", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('photos'); const look = () => { if (document.querySelector('.ph-sizer .ph-row .ph-tile, .ph-sizer .empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceMovies", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('movies'); const look = () => { if (document.querySelector('.mv-main .mv-hero, .mv-main .mv-shelf, .mv-main c-empty')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        s("DrawsFromDeviceGit", "(async () => { window.__fp = -1; const m = await import('./app.js'); const t = performance.now(); m.go('git'); const look = () => { if (document.querySelector('.git-home .main-col') && !document.querySelector('.git-home .main-col').textContent.includes('Loading')) window.__fp = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(look); }; look(); })()", "=window.__fp >= 0 && window.__fp < 300"),
        still("DrawsFromDeviceFast", "__w.world({ netSlow: 0 })", ".git-home", "only the walk's network changes: the page stays as it is"),
        // an account learnt behind an unlock is drawn with no lock and unlock
        s("AccountUnknown", "__w.world({ noAccount: true }).then(() => import('./app.js')).then((m) => m.refresh()).then(() => __w.click('c-header .home'))",
          "=document.querySelector('.home-page .apps') && ![...document.querySelectorAll('.home-page .app > span:last-child')].some((a) => a.textContent === 'Mail')"),
        s("AccountLearnt", "__w.world({ noAccount: false }).then(() => window.dispatchEvent(new CustomEvent('commonty-account')))",
          "=[...document.querySelectorAll('.home-page .app > span:last-child')].some((a) => a.textContent === 'Mail')"),
        s("LockedAgain", "__w.menu('Lock')", ".locked c-pin#pin"),
        s("StateUpdate", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", "#banner:not([hidden])"),
        s("MailSearchOlder", "import('./app.js').then((m) => m.go('mail', { query: 'older' }))", ".mail .msg"),
        s("MailEmpty", "__w.world({ empty: true }).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Mail'), 300); })", ".list .nothing"),
        s("FilesEmpty", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".fs-none"),
        // Translate (translate.js): the files asked for and downloaded, two
        // people's words in each other's language, a lock that keeps nothing
        s("TranslateHome", "__w.click('c-header .home')", ".home-page .app[data-key=translate]"),
        s("TranslateOpen", "__w.click('.apps .app[data-key=translate]')", "=/^Translation files: 3\\.5 MB to download\\.$/.test(document.querySelector('.tr-screen .tr-said')?.textContent ?? '')"),
        // no network, then a connection lost half way: said, and gone on from
        s("TranslateOffline", "import('./app.js').then((m) => m.invoke('translate', { action: { do: 'walk', net: 'gone' } })).then(() => __w.click('.tr-screen c-button button', 'Download'))", "=document.querySelector('.tr-screen c-notice')?.textContent.includes('No connection.') && !!document.querySelector('.tr-screen .tr-said')"),
        s("TranslateHalf", "import('./app.js').then((m) => m.invoke('translate', { action: { do: 'walk', net: 'half' } })).then(() => __w.click('.tr-screen c-button button', 'Download'))", "=/ of 3\\.5 MB still to download\\.$/.test(document.querySelector('.tr-screen .tr-said')?.textContent ?? '') && [...document.querySelectorAll('.tr-screen button')].some((b) => b.textContent === 'Resume')"),
        s("TranslateDownload", "import('./app.js').then((m) => m.invoke('translate', { action: { do: 'walk', net: 'fine' } })).then(() => __w.click('.tr-screen c-button button', 'Resume'))", "=!!document.querySelector('.tr-langs') && [...document.querySelectorAll('.tr-who b')].map((b) => b.textContent).join() === 'English,中文'"),
        s("TranslateTalk", "__w.click('.tr-screen c-button button', 'Start')", "=(() => { const y = document.querySelector('.tr-pane.yours')?.textContent ?? '', t = document.querySelector('.tr-pane.theirs')?.textContent ?? ''; return y.includes('Hello, is there a subway station nearby?') && y.includes('About how long is the walk?') && t.includes('有，直走，到银行左转。') && ['#header', '#banner', '#offline'].every((i) => getComputedStyle(document.querySelector(i)).display === 'none'); })()"),
        s("TranslateOriginal", "__w.click('.tr-pane.yours .tr-line')", "=document.querySelector('.tr-pane.yours .tr-original')?.textContent === '你好，请问附近有没有地铁站？'"),
        s("TranslateBigger", "__w.click('.tr-size')", ".tr-screen.size-2 .tr-original"),
        s("TranslateStop", "__w.click('.tr-bar c-button button', 'Stop')", "=[...document.querySelectorAll('.tr-bar button')].map((b) => b.textContent).join() === 'Start,Aa,Save,Speak,Close' && getComputedStyle(document.querySelector('#header')).display !== 'none'"),
        s("TranslateSave", "__w.click('.tr-bar c-button button', 'Save')", "=/^Saved to Files: Translations\\/\\d{4}-\\d\\d-\\d\\d \\d\\d\\.\\d\\d\\.\\d\\d\\.txt/.test(document.querySelector('.c-toast:last-child')?.textContent)"),
        s("TranslateClose", "__w.click('.tr-bar c-button button', 'Close')", ".tr-screen .tr-langs"),
        s("TranslateType", "__w.click('.tr-type button'); setTimeout(() => __w.type('.tr-screen c-field textarea', '你好，请问附近有没有地铁站？\\n太好了，谢谢你！'), 200)", "=document.querySelector('.tr-means .solid')?.textContent === 'Hello, is there a subway station nearby?\\nGreat, thank you!' && document.querySelector('.tr-screen c-field textarea').value.startsWith('你好') && !document.querySelector('.tr-copy').disabled"),
        s("TranslateTypeKept", "__w.click('c-header .home'); setTimeout(() => __w.click('.apps .app[data-key=translate]'), 400); __w.typedBox = document.querySelector('.tr-screen c-field')", "=document.querySelector('.tr-screen c-field') && document.querySelector('.tr-screen c-field') !== __w.typedBox && document.querySelector('.tr-screen c-field textarea').value.endsWith('谢谢你！') && document.querySelector('.tr-means .solid')?.textContent.endsWith('thank you!')"),
        s("TranslateTypeClose", "__w.click('.tr-screen c-button button', 'Close')", ".tr-screen .tr-langs"),
        s("TranslateSpeak", "__w.click('.tr-switch c-toggle button[aria-label=\"Speak\"]')", "=document.querySelector('.tr-screen c-notice')?.textContent.includes('No offline voice for 中文.') && [...document.querySelectorAll('.tr-switch span')].some((s) => s.textContent === 'Without earbuds, speak theirs on this phone')"),
        s("TranslateListenOnly", "__w.click('.tr-switch c-toggle button[aria-label=\"Listen only\"]'); setTimeout(() => __w.click('.tr-screen c-button button', 'Start'), 400)", "=!document.querySelector('.tr-pane.theirs') && document.querySelector('.tr-pane.yours')?.textContent.includes('About how long is the walk?')"),
        s("TranslateLock", "__w.menu('Lock')", ".locked c-pin#pin"),
        s("TranslateNothingKept", "__w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.apps .app[data-key=translate]'), 300); }, 600)", "=!!document.querySelector('.tr-screen .tr-langs') && !document.querySelector('.tr-pane')"),
        s("TranslateSettings", "__w.menu('Translate settings')", "=document.querySelector('.aset[data-app=translate] .aset-head h1')?.textContent === 'Translate settings' && document.querySelector('.aset c-row .meta')?.textContent === '3.5 MB'"),
        s("TranslateDelete", "__w.click('.aset c-row .act', 'Delete'); setTimeout(() => __w.click('.aset c-row .act.danger', 'Delete'), 200)", "=document.querySelector('.aset c-row .meta')?.textContent === 'Not downloaded'"),
        s("TranslateSettingsBack", "__w.click('.aset-head c-button button')", ".tr-screen .tr-said"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneHome", "__w.world({ empty: false, needsPin: false }).then(() => __w.click('c-header .home'))", ".home-page .apps"),
        s("PhoneMail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        // no folder pane there: an address by the menu, and back by the tab
        s("PhoneMailPick", "setTimeout(() => { __w.click('.phone-tabs c-iconbutton button'); setTimeout(() => __w.click('.c-menu button', 'shopping'), 400) }, 400)", "=document.querySelector('.list-head h1')?.checkVisibility() && document.querySelector('.list-head h1').textContent.startsWith('shopping.')"),
        s("PhoneMailBack", "__w.click('.phone-tabs c-tabs button', 'Inbox')", "=!document.querySelector('.list-head h1').checkVisibility() && document.querySelector('.mail .msg')"),
        s("PhoneMessage", "__w.click('.mail .msg')", ".mail.reading .reader-in"),
        s("PhoneMailLabel", "setTimeout(() => { __w.click('.phone-acts c-iconbutton button'); setTimeout(() => __w.click('.c-menu button', 'Label'), 400) }, 400)", "=document.querySelector('.tags .label-field')?.checkVisibility()"),
        s("PhoneBack", "__w.click('c-header .home')", ".mail:not(.reading) .msg"),
        s("PhonePhotos", "__w.home('Photos')", "=(() => { const sc = document.querySelector('.ph-scroll'); if (!sc) return false; const v = sc.getBoundingClientRect(); const on = [...sc.querySelectorAll('.ph-tile:has(canvas, img)')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < innerHeight && r.height > 0; }).length; window.__note = `${on} photos in the window, the grid ${Math.round(v.height)} high from ${Math.round(v.top)}`; return on > 2 && v.height > innerHeight / 2; })()"),
        s("PhoneFiles", "__w.home('Files')", ".fs-list .fs-row"),
        s("PhoneFilesUploads", "window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' }))", ".fs-sending:not([hidden]) .fs-bar"),
        s("PhoneFilesLeftOut", "import('./screens/files/store.js').then((m) => m.upload({ do: 'answer', id: null, how: 'both' }))", "=(() => { const b = document.querySelector('.fs-line b'), g = document.querySelector('.fs-line .grow'); return b?.textContent === '2 not uploaded' && g.getBoundingClientRect().width > 60 && document.querySelector('.fs-line .fs-act').getBoundingClientRect().right <= innerWidth; })()"),
        s("PhoneFilesSaveWaits", "document.querySelector('.fs-line .fs-act button[aria-label=Close]').click(); setTimeout(() => import('./screens/files/store.js').then((m) => m.upload({ do: 'retry', id: 0 })), 200)", "=document.querySelectorAll('.fs-line .fs-small').length === 2 && [...document.querySelectorAll('.fs-line .t')].every((t) => t.scrollWidth <= t.clientWidth)"),
        s("PhoneFilesSaveChoose", "document.querySelectorAll('.fs-line .fs-small button')[1].click()", "=document.querySelectorAll('.fs-ways button').length === 4"),
        s("PhoneFilesSavePlaced", "__w.click('.fs-ways button', 'Save to packing.txt'); setTimeout(() => { document.querySelector('.fs-line .fs-small button').click(); setTimeout(() => __w.click('.fs-ways button', 'Save in My files'), 200); }, 400)", "=!document.querySelector('.c-popup') && document.querySelector('.fs-sending').hidden"),
        s("PhoneFilesPicked", "import('./screens/files/files.js').then((m) => m.files.pick(['bread.jpg', 'Lease.pdf']))", "=document.querySelector('.fs-top .many')?.textContent === '2 selected'"),
        s("PhoneFilesMove", "document.querySelector('.fs-act button[aria-label=Move]').click()", "=[...document.querySelectorAll('.fs-dir')].some((d) => d.textContent === 'Recipes')"),
        s("PhoneFilesFolder", "__w.click('.fs-dir', 'Recipes'); setTimeout(() => { __w.click('.fs-pane c-button button'); setTimeout(() => document.querySelector('[data-id=Recipes]').dispatchEvent(new PointerEvent('click', { bubbles: true, pointerType: 'touch' })), 200); }, 200)", "=[...document.querySelectorAll('.fs-body [data-id]')].map((r) => r.dataset.id).includes('Recipes/Lease.pdf') && document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneFilesDelete", "document.querySelector('[data-id=\"Recipes/bread.jpg\"] .fs-more').click(); setTimeout(() => __w.click('.c-menu button', 'Delete'), 200)", "=document.querySelector('.fs-foot .t')?.textContent === 'bread.jpg deleted'"),
        s("PhoneFilesGrid", "__w.click('.fs-foot button', 'Undo'); __w.click('c-header .home'); setTimeout(() => import('./screens/files/files.js').then((m) => { m.files.pick([]); m.files.look({ grid: true }); }), 400)", ".fs-grid .pic"),
        s("PhoneFile", "import('./screens/files/files.js').then((m) => m.files.look({ grid: false })); import('./app.js').then((a) => a.go('file', { name: 'Lake house plan.md' }))", ".fv-page.md h1"),
        s("PhoneFilePdf", "import('./app.js').then((a) => a.go('file', { name: 'Taxes 2026/lease.pdf' })); setTimeout(() => __w.tool('Pages'), 900)", "=[...document.querySelectorAll('.pdfv-small img')].some((i) => i.naturalWidth > 0) && document.documentElement.scrollWidth <= innerWidth"),
        s("PhoneGit", "__w.home('Git')", ".git-home .member-row"),
        s("PhoneGitRepo", "__w.click('.member-row', 'ann/recipes')", "=document.querySelector('c-header').classList.contains('sub') && document.querySelector('.readme .md h1')?.textContent === 'recipes'"),
        s("PhoneGitBack", "__w.click('c-header .home')", "=document.querySelector('.git-home .member-row') && !document.querySelector('c-header').classList.contains('sub')"),
        // Music's search on a phone: the field opens, its list as wide as the window under it
        s("PhoneMusicSearch", "import('./app.js').then((m) => m.go('music', { view: { kind: 'home' } })); setTimeout(() => { document.querySelector('c-header .search-open').click(); const f = document.querySelector('c-header').searchField; f.value = 'mango'; f.dispatchEvent(new Event('input', { bubbles: true })); }, 500)", "=document.querySelector('.mu-sug .what b')?.textContent === 'Mango Season' && Math.round(document.querySelector('.mu-sugs').getBoundingClientRect().width) === innerWidth && document.querySelector('.mu-sugs').getBoundingClientRect().top >= 40"),
        s("PhoneMusicSearched", "document.querySelector('.mu-sug').click()", "=document.querySelector('.mu-hero h1')?.textContent === 'Mango Season' && !document.querySelector('.mu-sugs') && !document.querySelector('c-header').classList.contains('searching')"),
        // the player over the page, from the bar: its cover large, the order, the queue over it
        s("PhoneMusicPlay", "document.querySelector('.mu-table .mu-pc').click(); document.querySelector('.mu-up').click()", "=document.querySelector('.mu-bar.open') && document.querySelector('.mu-hub .mu-hubcover').getBoundingClientRect().width >= 200 && document.querySelector('.mu-hub').scrollWidth <= innerWidth && document.querySelector('.mu-hubfrom').textContent.startsWith('Playing from ') && document.querySelector('.mu-right').getBoundingClientRect().right <= innerWidth && document.querySelector('.mu-right').getBoundingClientRect().bottom <= innerHeight && document.activeElement.closest('.mu-down')?.getBoundingClientRect().height >= 44 && [...document.querySelectorAll('.mu-ctls button')].every((b) => b.getBoundingClientRect().height >= 44)"),
        s("PhoneMusicOrder", "document.querySelectorAll('.mu-order button').forEach((b) => b.click())", "=[...document.querySelectorAll('.mu-order [aria-pressed=true]')].map((b) => b.ariaLabel).join() === 'Shuffle,Repeat all'"),
        s("PhoneMusicQueue", "document.querySelector('.mu-tab [aria-label=Queue]').click()", "=(() => { const p = document.querySelector('.mu-panel-over'), r = p?.getBoundingClientRect(); return p?.querySelectorAll('.mu-q').length === 4 && p.contains(document.elementFromPoint(r.left + r.width / 2, r.top + 20)); })()"),
        s("PhoneMusicShut", "document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); window.__still = Boolean(document.querySelector('.mu-bar.open')); document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }))", "=window.__still && !document.querySelector('.mu-bar.open') && !document.querySelector('.mu-panel-over')"),
        // the sidebar as a page: playlists, what `+` makes, what adds music
        s("PhoneMusicLibrary", "[...document.querySelectorAll('.mu-tabs button')].at(-1).click()", "=document.querySelector('.mu-main .mu-lib .mu-plus') && document.querySelector('.mu-main .mu-item b') && document.querySelector('.mu-main .mu-add') && document.querySelector('.mu-tabs .on').textContent === 'Library' && document.documentElement.scrollWidth <= innerWidth"),
        // Albums is what it opens with: Playlists first, so the click has something to change
        s("PhoneMusicAlbums", "(() => { const chip = (n) => [...document.querySelectorAll('.mu-main .mu-chip')].find((b) => b.textContent === n).click(); chip('Playlists'); window.__lists = ![...document.querySelectorAll('.mu-main .mu-item small')].some((b) => b.textContent.startsWith('Album')); chip('Albums'); })()", "=window.__lists && [...document.querySelectorAll('.mu-main .mu-item small')].some((b) => b.textContent.startsWith('Album'))"),
        s("PhoneMusicTabs", "document.querySelectorAll('.mu-tabs button')[1].click(); window.__sought = document.querySelector('c-header').classList.contains('searching'); document.querySelectorAll('.mu-tabs button')[0].click()", "=window.__sought && document.querySelector('.mu-home') && document.querySelector('.mu-tabs .on').textContent === 'Home'"),
        s("PhoneMusicLeft", "import('./app.js').then((m) => m.go('home'))", "=document.querySelector('.home-page')"),
        // Passwords with nothing in it: the first screen is what a phone shows first, and the picked section stands out
        s("PhonePasswords", "import('./app.js').then((m) => m.go('passwords'))", "=document.querySelector('.locked.over .state')?.textContent.includes('Set up Passwords')"),
        s("PhonePasswordsStarted", "__w.type('.locked.over c-pin input', '123456'); __w.click('.locked.over form c-button button')", "=(() => { const h = document.querySelector('.pw-first h1')?.getBoundingClientRect(), on = document.querySelector('.pw-side [aria-selected=true]'), off = document.querySelector('.pw-side [aria-selected=false]'); return !document.querySelector('.locked.over') && h?.height > 0 && h.bottom < innerHeight / 2 && on.textContent.includes('All') && getComputedStyle(on).backgroundColor !== getComputedStyle(off).backgroundColor; })()"),
        s("PhonePasswordsLogins", "__w.click('.pw-side c-sidenav button', 'Logins')", "=(() => { const e = document.querySelector('.pw-list'), on = document.querySelector('.pw-side [aria-selected=true]'), off = document.querySelector('.pw-side [aria-selected=false]'); return e?.getBoundingClientRect().height > 0 && e.textContent.includes('No logins yet') && on.textContent.includes('Logins') && getComputedStyle(on).backgroundColor !== getComputedStyle(off).backgroundColor; })()"),
        // an entry stands in the list's place, and Back leads to the list (the walk's made-up app answers a save with its Bank)
        s("PhonePasswordsAdd", "__w.click('.pw-list c-button', 'Add a login')", ".pw-name-input"),
        s("PhonePasswordsName", "__w.type('.pw-name-input', 'Phone one')", "=document.querySelector('.pw-name-input')?.value === 'Phone one'"),
        s("PhonePasswordsSaved", "__w.click('.pw-ihead c-button', 'Save')", "=document.querySelector('.pw-it h1')?.textContent === 'Bank' && !document.querySelector('#pw-list c-listitem')?.checkVisibility()"),
        s("PhonePasswordsBack", "__w.click('.pw-view c-button', 'Back')", "=document.querySelector('#pw-list c-listitem')?.checkVisibility() && document.querySelector('#pw-list').textContent.includes('Bank') && !document.querySelector('.pw-it h1')?.checkVisibility()"),
        // fifty entries: a section picked brings its list into view, and Back leads to the same place in it
        s("PhonePasswordsFifty", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'fifty', on: true } }).then(() => m.go('home'))).then(() => setTimeout(() => import('./app.js').then((m) => m.go('passwords')), 400))", "=document.querySelectorAll('#pw-list c-listitem').length === 50"),
        s("PhonePasswordsFiftyLogins", "__w.click('.pw-side c-sidenav button', 'Logins')", "=(() => { const l = document.querySelectorAll('#pw-list c-listitem'), r = l[3]?.getBoundingClientRect(); return l.length === 38 && r.top > 0 && r.bottom < innerHeight && document.querySelector('#pw-search input').placeholder === 'Search Logins'; })()"),
        s("PhonePasswordsFiftyPick", "document.querySelectorAll('#pw-list c-listitem')[30].scrollIntoView(); window.__top = document.querySelector('.pw-page').scrollTop; document.querySelectorAll('#pw-list c-listitem')[30].click()", "=document.querySelector('.pw-it h1')?.checkVisibility() && document.querySelector('.pw-page').scrollTop === 0"),
        s("PhonePasswordsFiftyBack", "__w.click('.pw-view c-button', 'Back')", "=window.__top > 500 && Math.abs(document.querySelector('.pw-page').scrollTop - window.__top) < 2"),
        s("PhonePasswordsFiftyLink", "__w.click('.pw-side c-sidenav button', 'Shared links'); setTimeout(() => __w.click('#pw-list c-listitem', 'Wifi for guests'), 400)", "=document.querySelector('.pw-it h1')?.textContent === 'Wifi for guests' && document.querySelector('.pw-it h1').checkVisibility()"),
        s("PhonePasswordsFiftyLinkBack", "__w.click('.pw-view c-button', 'Back')", "=!!document.querySelector('#pw-list c-listitem')?.checkVisibility()"),
        s("PhonePasswordsFiftyOver", "import('./app.js').then((m) => m.invoke('passwords', { action: { do: 'fifty', on: false } }).then(() => m.go('home'))).then(() => setTimeout(() => import('./app.js').then((m) => m.go('passwords')), 400))", "=[...document.querySelectorAll('#pw-list c-listitem')].some((r) => r.textContent.includes('Bank')) && document.querySelectorAll('#pw-list c-listitem').length < 5"),
        s("PhonePasswordsLeft", "window.__TAURI__.core.invoke('passwords', { action: { do: 'turn', on: false } }).then(() => import('./app.js')).then((m) => m.go('home'))", ".home-page .apps"),
        s("PhoneSettings", "__w.menu('Settings')", "=document.querySelector('.settings:not(.open) c-sidenav') && getComputedStyle(document.querySelector('.settings > .page')).display === 'none' && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneSettingsOpen", "__w.click('c-sidenav button', 'This device')", "=document.querySelector('.settings.open c-toggle') && document.querySelector('.settings .page-title').textContent === 'This device' && getComputedStyle(document.querySelector('.settings > .side')).display === 'none' && document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneSettingsBack", "__w.click('c-header .home')", "=document.querySelector('.settings:not(.open) c-sidenav') && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneApps", "__w.click('c-sidenav button', 'Apps')", "=document.querySelector('.settings.open .apps-tab') && document.querySelector('.settings .page-title').textContent === 'Apps' && document.querySelector('.apps-tab c-row[data-app=git] c-toggle').getBoundingClientRect().right <= 390"),
        s("PhoneAppsBack", "__w.click('c-header .home')", "=document.querySelector('.settings:not(.open) c-sidenav')"),
        // Pages: the list, a page in its place, and back; the comments all of the screen
        s("PhonePages", "__w.home('Pages')", "=document.querySelector('.pages-side .leaf') && getComputedStyle(document.querySelector('.pmain')).display === 'none' && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhonePagesOpen", "__w.click('.pages-side .leaf .name', 'Welcome')", "=document.querySelector('.ptitle')?.textContent === 'Welcome' && getComputedStyle(document.querySelector('.pages-side')).display === 'none' && document.querySelector('.ptitle').getBoundingClientRect().top < innerHeight / 2 && document.querySelector('c-header').classList.contains('sub')"),
        s("PhonePagesComments", "document.querySelector('.pages-screen .pmenu-open').click(); __w.click('.pmenu button', 'Comments')", "=(() => { const r = document.querySelector('.cpanel textarea')?.closest('.cpanel').getBoundingClientRect(); return r && r.left === 0 && Math.abs(r.right - innerWidth) < 2 && Math.abs(r.bottom - innerHeight) < 2; })()"),
        s("PhonePagesCommentsClose", "__w.click('.cpanel .dbx')", "=!document.querySelector('.cpanel')"),
        s("PhonePagesBack", "__w.click('c-header .home')", "=document.querySelector('.pages-side .leaf').checkVisibility() && getComputedStyle(document.querySelector('.pmain')).display === 'none' && !document.querySelector('c-header').classList.contains('sub')"),
        s("PhoneTranslate", "__w.home('Translate')", "=!!document.querySelector('.tr-screen c-button button')"),
        s("PhoneTranslateReady", "__w.click('.tr-screen c-button button', 'Choose folder')", ".tr-screen .tr-langs"),
        // a phone's screen may be 392.73 wide, of which innerWidth says 392
        s("PhoneTranslateTalk", "__w.world({}).then(() => { const t = document.querySelector('.tr-switch c-toggle button[aria-label=\"Listen only\"]'); if (t.ariaChecked === 'true') t.click(); setTimeout(() => __w.click('.tr-screen c-button button', 'Start'), 400); })", "=(window.__note = `text to ${document.querySelector('.tr-pane.yours')?.getBoundingClientRect().right} of ${innerWidth}: ${document.querySelector('.tr-screen')?.textContent}`) && document.querySelector('.tr-pane.yours')?.textContent.includes('About how long is the walk?') && document.querySelector('.tr-pane.theirs')?.textContent.includes('有，直走，到银行左转。') && document.querySelector('.tr-pane.yours').getBoundingClientRect().right < innerWidth + 1 && ['#header', '#banner', '#offline'].every((i) => getComputedStyle(document.querySelector(i)).display === 'none')"),
        s("PhoneTranslateStop", "__w.click('.tr-bar c-button button', 'Stop'); setTimeout(() => __w.click('.tr-bar c-button button', 'Close'), 400)", ".tr-screen .tr-langs"),
        s("PhoneTranslateType", "__w.click('.tr-type button'); setTimeout(() => __w.type('.tr-screen c-field textarea', '太好了，谢谢你！'), 200)", "=document.querySelector('.tr-means .solid')?.textContent === 'Great, thank you!' && ['.tr-screen c-field textarea', '.tr-means', '.tr-copy'].every((q) => document.querySelector(q).getBoundingClientRect().right < innerWidth + 1)"),
        s("PhoneTranslateTypeClose", "__w.click('.tr-screen c-button button', 'Close')", ".tr-screen .tr-langs"),
        s("PhoneLocked", "__w.menu('Lock')", ".locked c-button"),
        s("PhoneUnlocked", "__w.click('.locked c-button button')", ".home-page .apps"),
        s("PhoneFriends", "__w.menu('Friends')", "=document.querySelectorAll('.friends [data-part=friends] .who-row').length > 0 && [...document.querySelectorAll('.friends c-button, .friends .card')].every((e) => e.getBoundingClientRect().right <= 390)"),
        // the longest name and username there are, and a picture: read whole
        // wherever a friend stands, since a phone has nothing to point with
        s("PhoneFriendsFaces", "__w.world({ friendsLong: true }).then(() => window.dispatchEvent(new CustomEvent('commonty-changed', { detail: { services: ['people'] } }))).then(() => setTimeout(() => document.querySelector('.friends [data-part=friends]').scrollIntoView(), 600))", "=(() => { const r = document.querySelector('.friends [data-part=friends] [data-person^=aa]'); return r.querySelector('.people-face').naturalWidth === 96 && r.querySelector('.name').textContent.length === 40 && [...r.querySelectorAll('.name, .meta')].every((e) => e.scrollWidth <= e.clientWidth); })()"),
        s("PhoneFriendsMe", "document.querySelector('.friends [data-part=me]').scrollIntoView()", "=document.querySelector('#friend-my-name input').value.length === 40 && ((top) => top >= 0 && top < innerHeight / 2)(document.querySelector('.friends [data-part=me]').getBoundingClientRect().top)"),
        s("PhoneFriendsSearch", "__w.click('c-header .home'); setTimeout(() => { __w.type('.big-search input', 'hohenz'); document.querySelector('.big-search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' })); }, 300)", "=(() => { const [b, s] = document.querySelectorAll('.results .hit.person .what > *'); return b.textContent.startsWith('Maximiliana A') && s.textContent.endsWith('mm1 · Your friend') && [b, s].every((e) => e.scrollWidth <= e.clientWidth); })()"),
        s("PhoneFriendsInvite", "__w.menu('Friends'); setTimeout(() => __w.click('.friends [data-part=friends] c-button button', 'Game server'), 500); setTimeout(() => __w.click('.games-page .server', 'midgard'), 1000); setTimeout(() => document.querySelector('.addmember').scrollIntoView({ block: 'center' }), 1300)", "=(() => { const o = [...document.querySelectorAll('.addmember .people-offers button')].find((b) => b.querySelector('.people-face')); return o.querySelector('.aka').textContent.length === 40 && [...o.querySelectorAll('.pname, .aka')].every((e) => e.scrollWidth <= e.clientWidth && e.getBoundingClientRect().bottom <= o.getBoundingClientRect().bottom); })()"),
    ]
}

/// On the phone: signing in from its own first screen, then the phone's
/// screens, and reading a new device's code with the camera. Every way in the
/// computer's walk takes is taken here through the buttons a phone shows: it
/// starts at scanning, and "Back to sign in" comes back there
#[cfg(any(target_os = "android", test))]
fn android() -> Vec<Step> {
    let mut steps = vec![
        // a phone without a screen lock says so before any way in, and goes on by itself once it has one
        s("PhoneScreenLock", "__w.world({ needsLock: true }).then(() => window.dispatchEvent(new Event('commonty-account')))", "=document.querySelector('.gate h1')?.textContent === 'Set a screen lock on this phone first'"),
        s("PhoneWelcome", "__w.world({ needsLock: false })", "=document.querySelector('.gate .card-in c-button button')?.textContent === 'Scan a code from your computer'"),
        s("Login", "__w.click('.gate .card-in c-button button', 'I have a username and password')", "c-field#name"),
        s("SecurityKey", "__w.click('.gate .out .link', 'Use a security key')", "c-field#key-pin"),
        s("Recovery", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => { __w.click('.gate .out .link', 'Passkey, security key or recovery key'); setTimeout(() => __w.click('.gate .out .link', 'Use your recovery key'), 300); }, 300)", "c-field#recovery"),
        // a new device shows its code, no username typed
        s("Approve", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => { __w.click('.gate .out .link', 'Passkey, security key or recovery key'); setTimeout(() => { __w.type('#signin-pin input', '123456'); __w.click('.gate .out .link', 'Show a code for a signed-in device'); }, 300); }, 300)", ".approve-card canvas"),
        s("ApproveOlder", "__w.click('.gate .approve-card .link', 'no device is waiting')", ".older:not([hidden]) c-field#older-name"),
        s("ApproveCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // or a signed-in device's code is typed here
        s("TypeCode", "__w.click('.gate .out .link', 'Cancel'); setTimeout(() => __w.click('.gate .out .link', 'Type the code instead'), 300)", "c-field#device-code"),
        s("TypedCode", "__w.type('#device-code input', 'K7D2-P4X9-M2C8-QRTV'); __w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Continue')", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there' && getComputedStyle(document.querySelector('.approve-card .mine')).display === 'none'"),
        // or the computer's code is scanned, the phone's own way
        // while the answer is waited for, the button says so
        s("Trying", "__w.click('.gate .out .link', 'Cancel'); setTimeout(() => __w.world({ netSlow: 2000 }).then(() => { __w.type('#signin-pin input', '123456'); __w.click('.gate c-button button', 'Scan a code from your computer'); }), 300)", "=document.querySelector('.gate c-button button')?.textContent === 'Trying…'"),
        s("Scanned", "__w.world({ netSlow: 0 })", "=document.querySelector('.approve-card h1')?.textContent === 'Almost there'"),
        s("ScannedCompare", "__w.world({ compared: true })", "=document.querySelector('.approve-card .check-number:not([hidden])')?.textContent === '482 913'"),
        s("Join", "__w.click('.gate .out .link', 'Cancel'); setTimeout(() => __w.click('.gate .card-in c-button button', 'Join with an invite'), 300)", "c-field#invite"),
    ];
    // from the invite to Home the screens and their steps are the computer's,
    // but for the guides': a phone shows the list or the guide, each over the
    // whole width, its folders are tapped, and a guide opened by the keys takes
    // the list's place
    steps.extend(desktop().into_iter().skip_while(|st| st.name != "PickName").take_while(|st| st.name != "Mail").map(|st| match st.name {
        "DocsWidth" => s("DocsWidth", "", "=(() => { const side = document.querySelector('.doc-side').getBoundingClientRect(); window.__note = `list ${Math.round(side.width)} of ${innerWidth}`; return side.left === 0 && Math.abs(side.right - innerWidth) < 2 && !document.querySelector('.doc-main').checkVisibility(); })()"),
        "DocsFolders" => s("DocsFolders", "__w.click('.doc-list .leaf .name', 'Apps'); setTimeout(() => { document.querySelector('.leaf[data-path=\"Apps/Files\"] .name').click(); __w.click('.doc-list .leaf .name', 'Start here'); }, 200)", "=(() => { const side = document.querySelector('.doc-side').getBoundingClientRect(); return side.left === 0 && Math.abs(side.right - innerWidth) < 2 && !document.querySelector('.doc-main').checkVisibility(); })() && document.querySelector('.leaf[data-path=\"Apps/Files\"]')?.ariaExpanded === 'true' && document.querySelector('.leaf[data-path=\"Start here\"]').ariaExpanded === 'false'"),
        "DocsSearchKeys" => s("DocsSearchKeys", "__w.click('.doc-main .doc-all button'); { const i = document.querySelector('.doc-side input'); i.focus(); const key = (k) => i.dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true })); __w.type('.doc-side input', 'recovery key'); key('ArrowDown'); key('ArrowDown'); key('ArrowDown'); key('ArrowUp'); window.__second = document.querySelectorAll('.doc-found')[1].dataset.page; key('Enter'); }", "=document.querySelector('.doc-found.at')?.dataset.page === window.__second && document.querySelector('.doc-found.on')?.dataset.page === window.__second && !document.querySelector('.doc-side').checkVisibility() && (() => { const text = document.querySelector('.doc-main').getBoundingClientRect(); return text.left === 0 && Math.abs(text.right - innerWidth) < 2; })()"),
        _ => st,
    }));
    steps.extend(phone());
    steps.push(s("PhoneAddDevice", "__w.world({ camera: true, compared: false }).then(() => { __w.menu('Settings'); setTimeout(() => { __w.click('c-sidenav button', 'Account'); setTimeout(() => __w.click('c-button button', 'Add a device'), 300); }, 600); })", ".adding canvas"));
    // the other direction, from that screen: the phone reads a new device's code
    steps.push(s("ScanCode", "__w.click('.flow c-button button', 'Scan its code')", "=document.querySelector('.adding c-notice')?.textContent.includes('is asking')"));
    steps
}

// the organisation steps (walk_org.rs), before the step named `at`
#[cfg(not(target_os = "android"))]
fn with_orgs(mut steps: Vec<Step>, at: &str, more: &[(&'static str, &'static str, &'static str)]) -> Vec<Step> {
    let i = steps.iter().position(|st| st.name == at).unwrap_or(steps.len());
    steps.splice(i..i, more.iter().map(|(n, a, e)| s(n, a, e)));
    steps
}

// where there is an X server to play them, the steps by hand
#[cfg(not(target_os = "android"))]
fn with_hands(steps: Vec<Step>) -> Vec<Step> {
    #[cfg(target_os = "linux")]
    return with_orgs(steps, "VideoOpen", HANDS_ON);
    #[cfg(not(target_os = "linux"))]
    steps
}

#[cfg(not(target_os = "android"))]
fn desktop_all() -> Vec<Step> {
    player_part(in_sections(with_orgs(with_hands(desktop()), "OfflineLast", crate::walk_org::DESKTOP), DESKTOP_SECTIONS, crate::walk_org::DESKTOP), &walk_player())
}

#[cfg(not(target_os = "android"))]
fn phone_all() -> Vec<Step> {
    player_part(in_sections(with_orgs(phone(), "PhoneLocked", crate::walk_org::PHONE), PHONE_SECTIONS, crate::walk_org::PHONE), &walk_player())
}

/// Photos as David used it (2026-12-25), by the X server's own pointer and
/// keys (walk_photos.js): + and - there while the photo is zoomed or the
/// pointer is on it, Escape out of an open photo from every state, and the
/// scroll bar dragged through 20,000 photos. Before the walk's `VideoOpen`
#[cfg(target_os = "linux")]
const HANDS_ON: &[(&str, &str, &str)] = &[
    ("PhotoButtonsStay", "window.__h = null; window.__hands.buttons(1).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoButtonsStayZoomed", "window.__h = null; window.__hands.buttons(2).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoWheel", "window.__h = null; window.__hands.wheel().then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoPercent", "window.__h = null; window.__hands.percent().then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEditShown", "window.__h = null; __w.world({ photosEdited: true }).then(() => window.__hands.edited()).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEditShownDone", "window.__h = null; __w.world({ photosEdited: false }).then(async () => { (await import('./screens/photos/photos.js')).forgetMonths(); (await import('./app.js')).go('photos'); window.__h = []; })", HELD),
    ("PhotoEscape", "window.__h = null; window.__hands.escape(1).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEscapeFocus", "window.__h = null; window.__hands.escape(2).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotoEscapeVideo", "window.__h = null; window.__hands.escape(3).then((w) => { window.__h = w; }, (e) => { window.__h = [String(e)]; })", HELD),
    ("PhotosManyOpen", MANY_OPEN, MANY_OPEN_OK),
    ("PhotosBarNormal", "window.__bar = null; __w.world({ photosMany: true }).then(() => window.__hands.many()).then(() => window.__hands.bar('normal')).then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_NORMAL),
    ("PhotosBarFast", "window.__bar = null; window.__hands.bar('fast').then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_FAST),
    ("PhotosBarJump", "window.__bar = null; window.__hands.bar('jump').then((b) => { window.__bar = b; }, (e) => { window.__bar = { shown: -1, why: String(e) }; })", BAR_JUMP),
    ("PhotosBarDone", "window.__h = null; __w.world({ photosMany: false }).then(() => window.__hands.many()).then(() => { window.__h = []; })", "=window.__h && (window.__note = `${document.querySelector('.ph-count').textContent}, ${document.querySelectorAll('.ph-tile :is(canvas, img)').length} drawn`) && document.querySelector('.ph-count').textContent.replace(/\\D/g, '') === '3600' && document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10"),
    // a photo open again, as the steps after these find it
    ("PhotosBarPhoto", "__w.click('.ph-tile')", ".ph-stage img"),
];
// Photos opened with 20,000 photos, from Home, from Trash and back from a
// photo: from the click until every place on the screen has its own picture,
// the longest wait for a frame meanwhile, and the grid where it was left.
// Then scrolled: the time between frames, and places passed without a picture
#[cfg(target_os = "linux")]
const MANY_OPEN_OK: &str = "=window.__open20 && (window.__note = JSON.stringify(window.__open20)) && ['fromHome', 'fromTrash', 'fromPhoto'].every((k) => window.__open20[k]?.[1] < 100) && window.__open20.kept === 50 && window.__open20.scroll1500.blank === 0 && window.__open20.scroll6000.blank === 0";
#[cfg(target_os = "linux")]
const MANY_OPEN: &str = r#"(async () => {
    window.__open20 = null;
    const q = (s) => document.querySelector(s), wait = (n) => new Promise((d) => setTimeout(d, n)), out = {};
    const until = async (f, most = 8000) => { const t = performance.now(); while (!f()) { if (performance.now() - t > most) throw new Error('waited: ' + f); await new Promise(requestAnimationFrame); } };
    await __w.world({ photosMany: true });
    await window.__hands.many();
    // every place on the screen with its own picture
    const full = () => { const s = q('.ph-scroll'); if (!s) return false; const v = s.getBoundingClientRect(); const on = [...s.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom; }); return on.length > 8 && on.every((t) => t.classList.contains('none') || t.querySelector('img, canvas:not(.rough):not(.glance)')); };
    const visit = async (name, go) => { let longest = 0, last = performance.now(), on = true; const f = (t) => { longest = Math.max(longest, t - last); last = t; if (on) requestAnimationFrame(f); }; const t0 = performance.now(); requestAnimationFrame(f); go(); const task = performance.now() - t0; await wait(0); await until(full); out[name] = [Math.round(task), Math.round(performance.now() - t0), Math.round(longest)]; await wait(700); on = false; };
    __w.click('c-header .home'); await until(() => q('.home-page .app')); await wait(600);
    await visit('fromHome', () => __w.click('.home-page .app', 'Photos'));
    await visit('trash', () => __w.click('.ph-nav button', 'Trash'));
    await visit('fromTrash', () => __w.click('.ph-nav button', 'Photos'));
    const s = q('.ph-scroll'); s.scrollTop = s.scrollHeight / 2; await wait(1500);
    q('.ph-tile').click(); await until(() => q('.ph-stage img, .ph-stage canvas')); await wait(500);
    await visit('fromPhoto', () => q('.ph-act[aria-label=Back]').click());
    out.kept = Math.round(q('.ph-scroll').scrollTop / q('.ph-scroll').scrollHeight * 100);
    // scrolled steadily for two seconds, at a reading and at a searching pace
    for (const speed of [1500, 6000]) {
        const sc = q('.ph-scroll'), gaps = [], from = sc.scrollTop, t0 = performance.now(); let last = t0; window.__photos.blank = 0; window.__photos.drawMax = 0;
        await new Promise((done) => { const f = (t) => { gaps.push(t - last); last = t; sc.scrollTop = from + (t - t0) * speed / 1000; if (t - t0 < 2000) requestAnimationFrame(f); else done(); }; requestAnimationFrame(f); });
        gaps.sort((a, b) => a - b);
        out[`scroll${speed}`] = { p50: Math.round(gaps[gaps.length >> 1]), p95: Math.round(gaps[Math.floor(gaps.length * 0.95)]), max: Math.round(gaps.at(-1)), blank: window.__photos.blank, draw: Math.round(window.__photos.drawMax) };
        await wait(600);
    }
    window.__open20 = out;
})().catch((e) => { window.__open20 = { why: String(e) }; })"#;
#[cfg(target_os = "linux")]
const HELD: &str = "=window.__h && (window.__note = window.__h.join('; ')) === ''";
#[cfg(target_os = "linux")]
const BAR_NORMAL: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90";
// `filled`: the share of the screen's places with something in them while it is
// dragged, a photo's 16 colours at least (18 to 29 % in a fast drag before
// they were there first, 98 to 100 % since). `pictures`: with a picture. In a
// jump 41 to 65 % with a read a tile, 78 to 95 % by the screen's sheet. In the
// fast drag it has no limit: the hand is a screen on every 16 ms, so it says
// how many sheets the machine makes in that time (9 to 39 %, and 20 with a
// read a tile). What must hold there at any speed: the photos come with their
// screen, not each by a read of its own (`alone`, 0 to 3 %, and 100 % with a read a
// tile, on two to four cores, idle and with six programs beside it), and one
// that came for a photo still standing is there in the next frame (`late`)
#[cfg(target_os = "linux")]
const BAR_FAST: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90 && window.__bar.alone <= 10 && window.__bar.late === 0";
#[cfg(target_os = "linux")]
const BAR_JUMP: &str = "=window.__bar && (window.__note = JSON.stringify(window.__bar)) && window.__bar.shown >= 0 && window.__bar.filled >= 90 && window.__bar.pictures >= 65";

/// The walk's sections (docs/design/ci.md, The walk in sections): a short
/// shell (signing up, Home, locking) and one section a service. A step is
/// in the section of the last of these at or before it; the organisation
/// steps (walk_org.rs) are "org". `WALK_SECTIONS=photos,git` walks the shell
/// and those sections, with the sections they need, in the walk's order;
/// unset, the whole walk
pub const SECTIONS: &[&str] = &["shell", "mail", "photos", "music", "dictation", "movies", "files", "git", "settings", "ai", "games", "projects", "computers", "pages", "passwords", "translate", "org"];

#[cfg(not(target_os = "android"))]
const DESKTOP_SECTIONS: &[(&str, &str)] = &[
    ("Login", "shell"),
    ("Mail", "mail"),
    ("Photos", "photos"),
    ("Music", "music"),
    ("Dictation", "dictation"),
    ("Movies", "movies"),
    ("VideoHevc", "photos"),
    ("Files", "files"),
    ("GitHome", "git"),
    ("StateOffline", "shell"),
    ("SettingsAccount", "settings"),
    ("AiHome", "ai"),
    ("GamesLibrary", "games"),
    ("ProjectsMine", "projects"),
    ("ComputersFirstNumber", "computers"),
    ("PagesOn", "pages"),
    ("PasswordsOff", "passwords"),
    ("OfflineLast", "shell"),
    ("TranslateHome", "translate"),
];

#[cfg(not(target_os = "android"))]
const PHONE_SECTIONS: &[(&str, &str)] = &[
    ("PhoneHome", "shell"),
    ("PhoneMail", "mail"),
    ("PhonePhotos", "photos"),
    ("PhoneFiles", "files"),
    ("PhoneGit", "git"),
    ("PhoneMusicSearch", "music"),
    ("PhonePasswords", "passwords"),
    ("PhoneSettings", "settings"),
    ("PhonePages", "pages"),
    ("PhoneTranslate", "translate"),
    ("PhoneLocked", "shell"),
];

/// What a section's steps find left by another's: walked with it, in the
/// walk's order. The organisations' steps start from Settings (the phone's
/// from its side list) and expect Home as Settings' steps arranged it
const NEEDS: &[(&str, &str)] = &[("org", "settings")];

/// The sections WALK_SECTIONS asks for, with what they need; None for all
fn chosen() -> Option<Vec<&'static str>> {
    let asked = std::env::var("WALK_SECTIONS").ok().filter(|v| !v.trim().is_empty())?;
    let mut out = vec!["shell"];
    let mut todo: Vec<String> = asked.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    while let Some(name) = todo.pop() {
        let Some(&known) = SECTIONS.iter().find(|s| **s == name) else {
            eprintln!("walk: no section {name:?} (WALK_SECTIONS; the sections are {})", SECTIONS.join(", "));
            crate::testexit::end(1);
        };
        if !out.contains(&known) {
            out.push(known);
            todo.extend(NEEDS.iter().filter(|(s, _)| *s == known).map(|(_, n)| n.to_string()));
        }
    }
    Some(out)
}

#[cfg(not(target_os = "android"))]
fn in_sections(steps: Vec<Step>, table: &[(&str, &str)], orgs: &[(&str, &str, &str)]) -> Vec<Step> {
    let chosen = chosen();
    let mut section = "shell";
    steps
        .into_iter()
        .filter_map(|st| {
            if let Some((_, s)) = table.iter().find(|(n, _)| *n == st.name) {
                section = s;
            }
            let here = if orgs.iter().any(|(n, _, _)| *n == st.name) { "org" } else { section };
            chosen.as_ref().is_none_or(|c| c.contains(&here)).then_some(st)
        })
        .collect()
}

/// The film player's steps, which seek in a playing film, may be walked in a
/// window of their own (check-native-ui.sh; docs/design/app.md, "A playing
/// film hangs the window"): `WALK_PLAYER=apart` leaves them out, `only` walks
/// them, with the shell and Movies opened before them. Both together are the
/// whole walk; unset, one window walks it.
#[cfg(not(target_os = "android"))]
fn walk_player() -> String {
    std::env::var("WALK_PLAYER").unwrap_or_default()
}

#[cfg(not(target_os = "android"))]
fn player_part(steps: Vec<Step>, part: &str) -> Vec<Step> {
    let players = |st: &Step| st.name.starts_with("Player");
    match part {
        "" => steps,
        "apart" => steps.into_iter().filter(|st| !players(st)).collect(),
        "only" => {
            let end = steps.iter().rposition(players).map_or(0, |i| i + 1);
            steps.into_iter().take(end).filter(|st| st.name == "Movies" || !st.name.starts_with("Movies")).collect()
        }
        other => {
            eprintln!("walk: WALK_PLAYER is \"apart\" or \"only\", not {other:?}");
            crate::testexit::end(1);
        }
    }
}

/// How many steps a whole walk reports
fn total() -> usize {
    #[cfg(target_os = "android")]
    return android().len();
    #[cfg(not(target_os = "android"))]
    return desktop_all().len() + phone_all().len();
}

// the window sizes every desktop screen is looked at in, beside the walk's
// own: a big screen, smaller laptops, a window made narrow, a phone
#[cfg(not(target_os = "android"))]
const SIZES: [(u32, u32); 6] = [(1440, 900), (1024, 768), (800, 600), (640, 480), (480, 800), (390, 844)];
// and three more for every step that ends with a Projects popup open: a
// field ran past its popup's side at widths between the ones above
#[cfg(not(target_os = "android"))]
const POPUP_SIZES: [(u32, u32); 3] = [(1600, 900), (900, 700), (411, 823)];
// and three for Music's pages, which fill a big screen
#[cfg(not(target_os = "android"))]
const WIDE_SIZES: [(u32, u32); 3] = [(1600, 900), (1920, 1080), (2560, 1440)];
#[cfg(not(target_os = "android"))]
fn projects_popup(st: &Step) -> bool {
    st.name.starts_with("Projects") && (st.expect.contains("=__w.popped(") || st.expect.contains(".c-veil .c-popup"))
}

// fitted, then what the pinch makes of the photo and of the page, then fitted
// again; twice as large once ten events are in
#[cfg(target_os = "linux")]
const PINCH: &str = "(async () => { const key = () => document.dispatchEvent(new KeyboardEvent('keydown', { key: '0', bubbles: true })), wide = () => document.querySelector('.ph-pic').getBoundingClientRect().width; window.__pinched = ''; key(); const one = wide(); for (let i = 0; i < 300 && !(wide() / one > 1.995); i++) await new Promise((done) => setTimeout(done, 10)); await new Promise((done) => setTimeout(done, 100)); window.__pinched = `${(wide() / one).toFixed(2)} times, the page ${visualViewport.scale}`; key(); })()";
#[cfg(target_os = "linux")]
const PINCHED: &str = "=(window.__note = window.__pinched) === '2.00 times, the page 1' && !document.querySelector('.ph-stage.zoomed')";

// the steps with a touchpad's pinch, and where on the page: on the photo, on
// the bar over it
#[cfg(target_os = "linux")]
const PINCHES: [(&str, f64, f64); 2] = [("PhotoPinch", 640.0, 400.0), ("PhotoPinchBar", 640.0, 90.0)];

const CROP_MARKS: &str = r#"(async () => {
    window.__cropped = null;
    const q = (s) => document.querySelector(s), wait = (n) => new Promise((done) => setTimeout(done, n)), ask = (action) => window.__TAURI__.core.invoke('photos', { action });
    const until = async (f) => { while (!f()) await wait(20); };
    const open = async () => { __w.click('.ph-act[aria-label=Edit]'); await until(() => q('.ph-ed-src > img')); await wait(300); };
    const at = () => q('.ph-ed-frame').getBoundingClientRect(), tab = async (name) => { __w.click('.ph-ed-parts button', name); await wait(120); };
    const drag = async (x, y, u, v) => { const b = at(), to = (type, x, y) => q('.ph-ed-stage').dispatchEvent(new PointerEvent(type, { clientX: b.left + b.width * x, clientY: b.top + b.height * y, pointerId: 1, pointerType: 'mouse', bubbles: true })); to('pointerdown', x, y); to('pointermove', (x + u) / 2, (y + v) / 2); to('pointermove', u, v); to('pointerup', u, v); await wait(400); };
    const angle = async (v) => { const n = q('.ph-ed-strip input[type=number], .ph-ed-stage input[type=number], .ph-edit input[type=number]'); n.value = String(v); n.dispatchEvent(new Event('change', { bubbles: true })); await wait(300); };
    const turn = async (label) => { __w.click(`.ph-act[aria-label="${label}"]`); await wait(300); };
    // the picture as it stands on the page, over white, in small squares
    const small = (draw) => { const c = document.createElement('canvas'); c.width = 60; c.height = 60; const g = c.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, 60, 60); g.imageSmoothingQuality = 'high'; draw(g); return g.getImageData(0, 0, 60, 60).data; };
    const shown = () => { const c = q('.ph-mark'), o = c.getBoundingClientRect(), b = at(), k = devicePixelRatio; return small((g) => g.drawImage(c, (b.left - o.left) * k, (b.top - o.top) * k, b.width * k, b.height * k, 0, 0, 60, 60)); };
    const ink = (d) => { let n = 0; for (let i = 0; i < d.length; i += 4) n += d[i + 1] < 235; return n; };
    const apart = (a, b) => { let n = 0; for (let i = 0; i < a.length; i += 4) n += Math.abs(a[i + 1] - b[i + 1]) > 60; return n; };
    const picture = async (b64) => { const m = await createImageBitmap(new Blob([Uint8Array.from(atob(b64), (c) => c.charCodeAt(0))], { type: 'image/jpeg' })); return small((g) => g.drawImage(m, 0, 0, 60, 60)); };
    const blurs = () => [...document.querySelectorAll('.ph-blur')].filter((n) => { const a = n.getBoundingClientRect(), b = at(); return a.right > b.left + 1 && a.left < b.right - 1 && a.bottom > b.top + 1 && a.top < b.bottom - 1 && a.width > 5; }).length;
    const said = [], wrong = [];
    const ways = { cropped: [() => drag(1, 0.5, 0.5, 0.5), () => drag(1, 0.5, 2.5, 0.5)], straightened: [() => angle(20), () => angle(0)], turned: [() => turn('Turn right'), () => turn('Turn left')] };
    for (const [name, [go, back]] of Object.entries(ways)) {
        await ask({ do: 'walkEditsKept', on: false }); await open(); await tab('Crop');
        const [fw, fh] = q('.ph-pixels').textContent.split(' × ').map(Number);
        await tab('Markup');
        for (const [tool, ...where] of [['Rectangle', 0.86, 0.04, 0.97, 0.14], ['Line', 0.55, 0.3, 0.97, 0.3], ['Blur', 0.86, 0.85, 0.97, 0.96]]) { __w.click(`.ph-mk [aria-label=${tool}]`); await drag(...where); }
        await tab('Adjust'); const drawn = shown(), hid = blurs();
        await tab('Crop'); await go(); await tab('Adjust');
        const seen = shown(), seenBlurs = blurs();
        __w.click('.ph-ed-top c-button button', 'Save'); await until(() => !q('.ph-edit'));
        const white = document.createElement('canvas'); white.width = 900; white.height = Math.round(900 * fh / fw); const g = white.getContext('2d'); g.fillStyle = '#fff'; g.fillRect(0, 0, white.width, white.height);
        const got = await ask({ do: 'walkTextExport', original: white.toDataURL('image/png').split(',')[1], reference: '' });
        const saved = apart(seen, await picture(got.export)), clean = ink(await picture(got.export));
        await ask({ do: 'walkEditsKept', on: true }); await open(); await ask({ do: 'walkEditsKept', on: false });
        const again = apart(seen, shown());
        await tab('Crop'); await back(); await tab('Adjust');
        const home = apart(drawn, shown()), hides = blurs();
        said.push(`${name}: ink ${ink(drawn)} to ${ink(seen)}, blurs ${hid} to ${seenBlurs}, export differs ${saved} (ink ${clean}), opened again ${again}, back ${home} blurs ${hides}`);
        const gone = name === 'cropped' ? ink(seen) === 0 && clean === 0 && seenBlurs === 0 : name === 'straightened' ? ink(seen) > 0 && seenBlurs === 0 : ink(seen) > 0 && seenBlurs === 1;
        if (!(ink(drawn) > 10 && hid === 1 && gone && saved <= 2 && again <= 2 && home <= 2 && hides === 1)) wrong.push(name);
        __w.click('.ph-ed-top .ph-act[aria-label=Cancel]'); await wait(150); if (q('.c-popup')) __w.click('.c-popup button', 'Discard'); await until(() => !q('.ph-edit'));
    }
    window.__cropped = `${wrong.length ? 'wrong: ' + wrong : 'all as drawn'}; ${said.join('; ')}`;
})()"#;

// the steps that show the photo editor's controls
#[cfg(not(target_os = "android"))]
const EDITOR: [&str; 14] = ["PhotoEdit", "PhotoCrop", "PhotoCropKept", "PhotoDial", "PhotoAdjust", "PhotoEditorBar", "PhotoFilters", "PhotoDropper", "PhotoMarkup", "PhotoMarkupMore", "PhotoMarkupTools", "PhotoColour", "PhotoTyping", "PhotoPicked"];

// the window at `w`×`h`, then, once the page has that width and has laid
// itself out again, its layout check (walk_layout.js)
fn layout_at(win: &tauri::WebviewWindow, step: &str, w: u32, h: u32, look: bool) {
    let _ = win.set_size(tauri::LogicalSize::new(f64::from(w), f64::from(h)));
    let size = format!("{w}x{h}");
    let check = std::env::var_os("WALK_SETTLE_CHECK").is_some();
    *STEP.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
    let _ = win.eval(format!("window.__layoutAt({step:?}, {size:?}, {w}, {look}, {check})"));
    let start = std::time::Instant::now();
    let said = {
        let mut seen = STEP.0.lock().unwrap_or_else(|e| e.into_inner());
        while seen.is_none() && start.elapsed() < STEP_MOST {
            seen = STEP.1.wait_timeout(seen, STEP_MOST).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
        seen.clone().unwrap_or_default()
    };
    if !said.contains(":done:") {
        eprintln!("walk: {step}: the window never became {size} ({said})");
        let _ = win.eval(format!("window.__errors.push('walk: {step}: the window never became {size} ({said})')"));
        return;
    }
    if look {
        shot(&format!("{step}@{size}"));
    }
}

pub(crate) fn shot(name: &str) {
    if let Ok(cmd) = std::env::var("WALK_SHOT") {
        let _ = std::process::Command::new("sh").arg("-c").arg(format!("{cmd} {name}")).status();
    }
}

// the phone's WebView runs an evaluated script without the page's address
// (a relative import there resolves against about:blank): a step's imports
// go through __w.import, which makes the address whole from the page's
fn on_page(act: &str) -> std::borrow::Cow<'_, str> {
    rewritten(act, cfg!(target_os = "android"))
}

fn rewritten(act: &str, phone: bool) -> std::borrow::Cow<'_, str> {
    if phone { act.replace("import('", "__w.import('").into() } else { act.into() }
}

static BEGUN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// After the window is set up: the steps, then the page's report
pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    let _ = APP.set(app.clone());
    if std::env::var_os("WALK_FROM").is_some() { signed_in(); }
    std::thread::spawn(move || {
        // the git world is made before the steps, not inside one (making
        // its storage takes a while on a slow machine)
        if let Err(e) = walk_git() {
            eprintln!("walk: no git world: {e}");
            crate::testexit::end(1);
        }
        walk_pictures();
        std::thread::spawn(crate::walk_movies::ready);
        // the page may have asked the real device before the walk began
        #[cfg(target_os = "android")]
        if let Some(w) = app.get_webview_window("main") {
            LOADED.store(false, Ordering::SeqCst);
            let _ = w.eval("location.reload()");
        }
        let start = std::time::Instant::now();
        while !LOADED.load(Ordering::SeqCst) {
            if start.elapsed() > Duration::from_secs(60) {
                eprintln!("walk: the page never called status (a script did not load)");
                crate::testexit::end(1);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(1));
        let Some(w) = app.get_webview_window("main") else {
            eprintln!("walk: no main window");
            crate::testexit::end(1);
        };
        // what goes wrong in the page is kept for the report
        // WALK_RTT_MS: the link to wherever the film is converted takes this long to answer
        // (a home network about 5 ms, a relay about 120): PlayerJumpTimes says what jumps cost then
        let rtt: u64 = std::env::var("WALK_RTT_MS").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
        let _ = w.eval(format!(
            "window.__errors = []; window.__steps = []; window.__rtt = {rtt};\
             window.addEventListener('error', (e) => window.__errors.push('error: ' + e.message + ' at ' + e.filename + ':' + e.lineno));\
             window.addEventListener('unhandledrejection', (e) => window.__errors.push('rejected: ' + String(e.reason)));\
             document.addEventListener('securitypolicyviolation', (e) => window.__errors.push('content policy: ' + e.violatedDirective + ' ' + e.blockedURI));\
             for (const k of ['error', 'warn']) {{ const f = console[k]; console[k] = (...a) => {{ window.__errors.push('console.' + k + ': ' + a.join(' ')); f.apply(console, a); }}; }}\
             window.__home = {home:?};\
             {HELPERS}{SCROLL_KIT}{PREP_KIT}{LOOK}{LAYOUT}{HANDS}", home = HOME
        ));
        let _ = w.set_size(tauri::LogicalSize::new(1280.0, 800.0));
        std::thread::sleep(Duration::from_millis(800));
        // after each step: at desktop size, the screen at every size and
        // back; at phone width, as it is
        // each step's line says when it ended, from the first: a slow walk
        // shows where its time went
        let began = std::time::Instant::now();
        match chosen() {
            Some(c) => eprintln!("walk: sections {} of {}", c.join(", "), SECTIONS.join(", ")),
            None => eprintln!("walk: every section"),
        }
        let walk = |steps: Vec<Step>, sizes: &[(u32, u32)], home: (u32, u32)| {
            // a shorter walk too: steps whose names start with any of
            // WALK_SKIP's (comma separated) are left out
            let skip: Vec<String> = std::env::var("WALK_SKIP").map(|v| v.split(',').filter(|p| !p.is_empty()).map(String::from).collect()).unwrap_or_default();
            let mut failed: Vec<&str> = Vec::new();
            // a shorter walk too: signed in already, from WALK_FROM on
            let from = std::env::var("WALK_FROM").ok();
            let mut begun = from.is_none() || BEGUN.load(Ordering::SeqCst);
            for st in steps {
                begun |= from.as_deref() == Some(st.name);
                if !begun { continue; }
                BEGUN.store(true, Ordering::SeqCst);
                if skip.iter().any(|p| st.name.starts_with(p.as_str())) {
                    continue;
                }
                *STEP.0.lock().unwrap_or_else(|e| e.into_inner()) = None;
                *GIT_ERROR.lock().unwrap_or_else(|e| e.into_inner()) = None;
                // a selector that must match, or after "=" an expression that must hold
                let check = match st.expect.strip_prefix('=') {
                    Some(js) => js.to_string(),
                    None => format!("document.querySelector({:?})", st.expect),
                };
                // a step without an act looks at the page as it is
                if st.act.is_empty() {
                    let _ = w.eval("window.__heldBefore = false");
                } else {
                    let _ = w.eval(format!("window.__before(() => ({check}))"));
                    let _ = w.eval(format!("{}\n;if (window.__heldBefore) window.__before()", on_page(st.act)));
                }
                #[cfg(target_os = "linux")]
                if let Some((_, x, y)) = PINCHES.iter().find(|(n, _, _)| *n == st.name) {
                    crate::pinch::play(w.app_handle(), *x, *y, 2.0);
                }
                // looked at by the page's own clock, until it holds or
                // STEP_MOST has gone by; the page says when, so a slow
                // machine waits longer instead of failing
                let _ = w.eval(format!("window.__look({:?}, () => ({check}), {}, {})", st.name, !st.still.is_empty(), STEP_MOST.as_millis()));
                if !step_seen(st.name, STEP_MOST + Duration::from_secs(15)) {
                    eprintln!("walk: {} not reported: the page stopped answering", st.name);
                    STEP_HELD.store(false, std::sync::atomic::Ordering::SeqCst);
                }
                if STEP_HELD.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    failed.clear();
                } else {
                    if let Some(e) = GIT_ERROR.lock().unwrap_or_else(|e| e.into_inner()).take() {
                        eprintln!("walk:   Git said: {e}");
                    }
                    failed.push(st.name);
                    if failed.len() >= FAILED_MOST {
                        eprintln!("walk: stopped: {} steps in a row did not hold, from {} on", failed.len(), failed[0]);
                        crate::testexit::end(1);
                    }
                }
                eprintln!("walk: {} ({} s)", st.name, began.elapsed().as_secs());
                shot(st.name);
                // three more for a Projects popup, and a small laptop's window
                // for the photo editor
                #[cfg(not(target_os = "android"))]
                let more: &[(u32, u32)] = if projects_popup(&st) {
                    &POPUP_SIZES
                } else if matches!(st.name, "MusicWideHome" | "MusicWideRow" | "MusicWideRecord") {
                    &WIDE_SIZES
                } else if !sizes.is_empty() && EDITOR.contains(&st.name) {
                    &[(1280, 720)]
                } else if st.name.starts_with("PhoneFriends") {
                    // the narrowest phones
                    &[(360, 740)]
                } else {
                    &[]
                };
                #[cfg(target_os = "android")]
                let more: &[(u32, u32)] = &[];
                for &(sw, sh) in more.iter().chain(sizes) {
                    layout_at(&w, st.name, sw, sh, true);
                }
                if sizes.last().is_some_and(|&last| last != home) {
                    layout_at(&w, st.name, home.0, home.1, false);
                }
                let loops = match st.name { "PlayerOpen" => "WALK_BACK_SEEKS", "PlayerSeekBackWhileStarting" => "WALK_FAR_SEEKS", _ => "" };
                if !loops.is_empty() {
                    if let Some(n) = std::env::var(loops).ok().and_then(|v| v.parse().ok()) {
                        far_seeks(&w, n);
                    }
                }
                // a shorter walk while working on one screen: no verdict
                if std::env::var("WALK_UNTIL").is_ok_and(|u| u == st.name) {
                    eprintln!("walk: stopped after {} (WALK_UNTIL)", st.name);
                    crate::testexit::end(2);
                }
            }
        };
        #[cfg(not(target_os = "android"))]
        {
            walk(desktop_all(), &SIZES, (1280, 800));
            let _ = w.set_size(tauri::LogicalSize::new(390.0, 844.0));
            std::thread::sleep(Duration::from_millis(800));
            walk(phone_all(), &[(390, 844)], (390, 844));
        }
        #[cfg(target_os = "android")]
        walk(android(), &[], (0, 0));
        // the fonts: each one loads, asked for by name. Not whether its face
        // happens to be loaded now: a style rebuild (a stylesheet change, or
        // WebKit freeing memory) gives every @font-face a new, unloaded face
        // until some text needs it, so the last screen decided. A rebuild
        // first, so that never passes by luck
        let _ = w.eval(
            "(async () => {\
               const sheet = Object.assign(document.createElement('link'), { rel: 'stylesheet', href: 'app.css?walk' });\
               await new Promise((done) => { sheet.onload = sheet.onerror = done; document.head.append(sheet); });\
               sheet.remove(); void document.body.offsetWidth;\
               for (const [name, font] of [['Public Sans', \"15px 'Public Sans'\"], ['IBM Plex Mono', \"16px 'IBM Plex Mono'\"]]) {\
                 const faces = await document.fonts.load(font).catch(() => []);\
                 if (!faces.length || faces.some((f) => f.status !== 'loaded')) window.__errors.push(name + ' did not load (' + [...document.fonts].map((f) => f.family + ' ' + f.weight + ' ' + f.status).join(', ') + ')');\
               }\
               for (const [what, steps] of Object.entries(window.__layout || {})) window.__errors.push('layout at ' + what + ' (on ' + steps.length + ': ' + steps.slice(0, 5).join(', ') + ')');\
               window.__TAURI__.core.invoke('set_setting', { name: 'walk', value: { steps: window.__steps, errors: window.__errors } });\
             })();",
        );
    });
}

fn verdict(value: &Value) {
    let mut bad = Vec::new();
    let steps = value["steps"].as_array().cloned().unwrap_or_default();
    if steps.len() != total() {
        bad.push(format!("{} of {} steps reported", steps.len(), total()));
    }
    for st in &steps {
        if st[1] != true {
            bad.push(format!("{} did not show what it should", st[0]));
        }
    }
    for e in value["errors"].as_array().into_iter().flatten() {
        bad.push(format!("the page: {}", e.as_str().unwrap_or_default()));
    }
    if bad.is_empty() {
        println!("walk: {} screens, no errors", steps.len());
        crate::testexit::end(0);
    }
    for b in &bad {
        eprintln!("walk: {b}");
    }
    crate::testexit::end(1);
}

// Photos' made-up library: 12 months of 300 photos, enough to fling through,
// and a few real pictures the `photo:` scheme answers with
// a year of 300 photos a month; with `photosMany`, ten of 167: 20,040
static PHOTOS_MANY: AtomicBool = AtomicBool::new(false);
fn months_and_each() -> (u32, u32) { if PHOTOS_MANY.load(Ordering::SeqCst) { (120, 167) } else { (12, 300) } }
fn photo_id(month: u32, i: u32) -> String { format!("{:032x}{:032x}", month, i) }
// the newest month's photos: more as the walk's import brings them
fn month_count(k: u32) -> u32 { let each = months_and_each().1; if k == 0 { each + IMPORTED.load(Ordering::SeqCst) } else { each } }
fn walk_summary(month_of: impl Fn(u32) -> u32) -> Value {
    json!((0..months_and_each().0).map(|k| json!({ "month": month_of(k), "count": month_count(k) })).collect::<Vec<_>>())
}
fn walk_month_of(k: u32) -> u32 { 202512 - (k / 12) * 100 - (k % 12) }
fn walk_glances() -> Result<(Vec<u8>, &'static str, bool), String> {
    static OF: std::sync::OnceLock<Vec<Option<commonty_photos_render::Glance>>> = std::sync::OnceLock::new();
    // each kind of tile once: the made-up ones, a raw's, a video's
    let of = OF.get_or_init(|| walk_tiles(256).iter().map(|t| commonty_photos_render::glance(t))
        .chain([walk_raw().ok().and_then(|t| commonty_photos_render::glance(&t.0)), walk_frame().and_then(|t| commonty_photos_render::glance(&t.0))]).collect());
    let months = months_and_each().0;
    let mut out = months.to_le_bytes().to_vec();
    for k in 0..months { out.extend(walk_month_of(k).to_le_bytes()); out.extend(month_count(k).to_le_bytes()); }
    for k in 0..months {
        for i in 0..month_count(k) {
            let m = walk_month_of(k);
            let n = photo_id(m, i).bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
            let g = if no_tile(m, i) { None } else if i % 37 == 5 { of[17].or(of[n % 16]) } else if walk_raw_at(i) { of[16] } else { of[n % 16] };
            out.push(u8::from(g.is_some()));
            out.extend(g.unwrap_or([0; 48]));
        }
    }
    Ok((out, "application/octet-stream", false))
}
fn walk_month(m: u32) -> Value {
    let n = month_count(u32::from(m != 202512));
    json!((0..n).map(|i| json!({ "id": photo_id(m, i), "taken": 1_764_000_000_i64 - i64::from(i) * 3600,
        "offset": 0, "w": 4000, "h": 3000, "media": if i % 37 == 5 || (no_tile(m, i) && i % 2 == 0) { 1 } else if walk_raw_at(i) { 2 } else { 0 }, "flags": u8::from(i % 11 == 0), "duration": 42_000,
        "tile": !no_tile(m, i) })).map(|mut e| {
            if let Some((_, n, r)) = walk_edit(e["id"].as_str().unwrap_or("")) { let (_, _, w, h) = r.frame(8640, 5760); (e["edit"], e["w"], e["h"]) = (json!(n), json!(w), json!(h)); }
            e
        }).collect::<Vec<_>>())
}
// months asked while `.0` are answered only when `.1` moves on
static MONTHS_LATE: (Mutex<(bool, u64)>, std::sync::Condvar) = (Mutex::new((false, 0)), std::sync::Condvar::new());
fn photos(action: &Value) -> Result<Value, String> {
    let month_of = walk_month_of;
    match action["do"].as_str().unwrap_or("") {
        "session" => Ok(json!({ "token": walk_token() })),
        "openHidden" | "closeHidden" => Ok(json!({ "ok": true })),
        "importState" => {
            let running = IMPORTING.load(Ordering::SeqCst);
            Ok(json!({ "folders": [], "records": null, "dump": null, "takeout": null, "running": running, "total": if running { IMPORT_TOTAL } else { 0 },
                "done": if running { IMPORTED.load(Ordering::SeqCst) } else { 0 }, "stage": if running { "Importing" } else { "" }, "failed": 0, "failures": [] }))
        }
        "open" if PHOTOS_OPEN_FAILS.load(Ordering::SeqCst) => Err("Photos is catching up with your other devices; try again in a moment".into()),
        "ahead" => {
            let ids: Vec<String> = action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            walk_fitted().ahead(&ids, action["fit"].as_str().and_then(commonty_app_photos::photos::fit_size));
            Ok(json!({ "ok": true }))
        }
        "deep" if action["edit"].is_i64() => walk_deep_edited(action["id"].as_str().unwrap_or("")).map(|d| { let (width, height) = d.size(); json!({ "width": width, "height": height }) }),
        "deep" => walk_deep().map(|d| { let (width, height) = d.size(); json!({ "width": width, "height": height }) }),
        "pixels" => {
            use base64::Engine;
            let (d, n) = (walk_deep()?, |k: &str| action[k].as_u64().unwrap_or(0) as u32);
            let ((width, height), (w, h, rgb)) = (d.size(), d.pixels(n("x"), n("y"), &serde_json::from_value(action["look"].clone()).unwrap_or_default())?);
            Ok(json!({ "width": width, "height": height, "w": w, "h": h, "rgb": base64::engine::general_purpose::STANDARD.encode(rgb) }))
        }
        // the account's colours, as photos-store answers them, none kept
        "colours" => Ok(json!({ "recent": [], "saved": [] })),
        "colourUsed" => Ok(json!({ "recent": [action["color"]], "saved": [] })),
        "colourForget" => Ok(json!({ "recent": [], "saved": [] })),
        "colourSave" => Ok(json!({ "recent": [], "saved": [{ "name": action["name"], "color": action["color"] }] })),
        // the editor's save, kept for the export below
        "edit" => {
            *LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()) = Some(action["recipe"].clone());
            let mut at = SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner());
            if at.0 { at.1 = Some((action["id"].as_str().unwrap_or("").into(), at.1.as_ref().map_or(1, |e| e.1 + 1), serde_json::from_value(action["recipe"].clone()).unwrap_or_default())); }
            Ok(json!({ "ok": true, "edit": at.1.as_ref().map(|e| e.1) }))
        }
        "walkTextExport" => text_export(action),
        // how far from grey the picture at an address is: the page may not
        // read the pixels of what the scheme gave it
        "walkColour" => {
            let (bytes, _, _) = photo(action["path"].as_str().unwrap_or(""))?;
            let g = commonty_photos_render::glance(&bytes).ok_or("not a picture")?;
            Ok(json!(g.chunks(3).map(|c| c.iter().max().unwrap_or(&0) - c.iter().min().unwrap_or(&0)).max()))
        }
        "walkCpu" => Ok(web_cpu()),
        "emptyTrash" => { EMPTIED.fetch_add(1, Ordering::SeqCst); Ok(json!({ "gone": 0 })) }
        "download" => { DOWNLOADS.lock().map_err(|e| e.to_string())?.push(action["what"].clone()); Ok(json!({ "saved": true })) }
        // what each Download asked for, since it was last looked at
        "walkDownloads" => Ok(Value::Array(std::mem::take(&mut *DOWNLOADS.lock().map_err(|e| e.to_string())?))),
        "walkEmptied" => Ok(json!({ "times": EMPTIED.load(Ordering::SeqCst) })),
        "textLayer" => crate::commands::text_layer(action),
        "summary" => Ok(walk_summary(month_of)),
        // a search: "december" finds the newest month's, "acadia" twelve of the one before
        "open" | "month" if action["view"].as_str().is_some_and(|v| v.starts_with("search/")) => {
            let typed = action["view"].as_str().unwrap_or_default()["search/".len()..].to_lowercase();
            let (k, n) = if "december 2025".starts_with(&typed) { (0, 40) } else if typed == "acadia" || typed == "lake" { (1, 12) } else { (0, 0) };
            let entries = Value::Array(walk_month(month_of(k)).as_array().into_iter().flatten().take(n).cloned().collect());
            if action["do"] == "month" { return Ok(entries); }
            let suggest = if typed == "dec" { json!([{ "what": "month", "name": "December 2025", "search": "December 2025", "count": 40 }, { "what": "album", "name": "Decorating", "search": "Decorating", "count": 3 }]) } else { json!([]) };
            Ok(json!({ "token": walk_token(), "summary": if n == 0 { json!([]) } else { json!([{ "month": month_of(k), "count": n }]) },
                "first": if n == 0 { Value::Null } else { json!({ "month": month_of(k), "entries": entries }) }, "suggest": suggest }))
        }
        "month" => {
            let mut late = MONTHS_LATE.0.lock().unwrap_or_else(|e| e.into_inner());
            if late.0 {
                let came = late.1;
                while late.1 == came { late = MONTHS_LATE.1.wait(late).unwrap_or_else(|e| e.into_inner()); }
            }
            drop(late);
            if action["month"].as_u64().is_none() { return Err("say which month".into()); }
            Ok(walk_month(action["month"].as_u64().unwrap_or(0) as u32))
        }
        "open" => Ok(json!({ "token": walk_token(), "summary": walk_summary(month_of), "first": { "month": month_of(0), "entries": walk_month(month_of(0)) } })),
        "named" => Ok(json!([("lake.jpg", 0), ("lake (2).jpg", 1), ("2025-12-24 18.02.05.jpg", 3)].map(|(n, i)| json!({ "id": photo_id(202512, i),
            "name": format!("Photos/2025/12 December/{n}"), "size": 4_000_000, "time": 1_764_000_000, "media": 0, "w": 4000, "h": 3000 })))),
        "edits" => {
            let kept = LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()).clone().filter(|_| EDITS_KEPT.load(Ordering::SeqCst));
            Ok(json!({ "edits": kept, "made": null, "apart": null, "draft": null }))
        }
        // the editor opens on what was last saved, or on nothing
        "walkEditsKept" => { EDITS_KEPT.store(action["on"] == true, Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "details" => Ok(json!({ "id": action["id"], "taken": 1_764_000_000, "camera": "NIKON Z 50", "name": "DSC_6052.NEF",
            "width": 6048, "height": 4024, "bytes": 27_400_000, "place": { "lat": 40.71, "lon": -74.0 }, "near": commonty_app_photos::map::near(40.71, -74.0), "from": "a program", "caption": null })),
        "shot" => Ok(json!(commonty_photos_core::exif::Shot { lens: Some("NIKKOR Z DX 16-50mm f/3.5-6.3 VR".into()), exposure: Some(1.0 / 125.0), aperture: Some(6.3), iso: Some(400), focal: Some(35.0), focal35: Some(52) })),
        "trashKept" => Ok(json!({ "days": TRASH_DAYS.load(Ordering::SeqCst) })),
        "trashDays" => { TRASH_DAYS.store(action["days"].as_u64().unwrap_or(0), Ordering::SeqCst); Ok(json!({ "ok": true })) }
        "albums" => Ok(json!([{ "id": "a".repeat(32), "name": "Grandma 90", "count": 86, "cover": photo_id(202512, 3), "items": [] },
            { "id": "b".repeat(32), "name": "Acadia 2025", "count": 212, "cover": photo_id(202511, 9), "items": [] }])),
        d if d.starts_with("shared") => shared_album(action),
        // the map: five photos in Boston, close enough to cluster, and one in London
        "places" if PHOTOS_NO_PLACES.load(Ordering::SeqCst) => Ok(json!([])),
        "places" => Ok(json!((0..6).map(|i| if i < 5 {
            json!([photo_id(202512, i), 42.36 + f64::from(i) * 0.001, -71.06, 1_764_000_000_i64 - i64::from(i), 202_512])
        } else {
            json!([photo_id(202512, i + 1), 51.5, -0.12, 1_764_000_000_i64, 202_512])
        }).collect::<Vec<_>>())),
        // no planet on the walk's fleet: the page draws the built-in world
        "mapStatus" => Ok(json!({ "check": null, "planet": false })),
        _ => Ok(json!({ "ok": true })),
    }
}

static LAST_EDIT: Mutex<Option<Value>> = Mutex::new(None);
// with the world's `photosEdited`, the photo saved last shows with its edits,
// drawn as the device draws them (photos.rs, with_edits): its id, which edit
type ShownEdit = (String, i64, commonty_photos_core::recipe::Recipe);
static SHOWN_EDIT: Mutex<(bool, Option<ShownEdit>)> = Mutex::new((false, None));
fn walk_edit(id: &str) -> Option<ShownEdit> {
    let of = id.split('.').next().unwrap_or("");
    SHOWN_EDIT.lock().unwrap_or_else(|e| e.into_inner()).1.clone().filter(|e| e.0 == of)
}
fn walk_edited(id: &str, picture: Vec<u8>) -> Result<Vec<u8>, String> {
    walk_edit(id).map_or(Ok(picture.clone()), |e| commonty_photos_render::edited(&picture, &e.2))
}
static EDITS_KEPT: AtomicBool = AtomicBool::new(false);

// A large import running beside the walk's Photos steps: the real library
// (commonty-photos-store) adding 12-megapixel photos one at a time, as an
// import holds one file at a time, into storage held in memory, with the
// work an import does (renditions, the lossless JPEG form) on the import's
// own threads, as on a device; the newest month grows as photos arrive
const IMPORT_TOTAL: u32 = 4550;
static IMPORTING: AtomicBool = AtomicBool::new(false);
static IMPORTED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static DOWNLOADS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static EMPTIED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static PHOTOS_OPEN_FAILS: AtomicBool = AtomicBool::new(false);
// a library with no photo that has a place: the map still draws the world
static PHOTOS_NO_PLACES: AtomicBool = AtomicBool::new(false);
// the newest month's first photos and videos with no grid picture (videos,
// HEIC): what David's library opened on
static PHOTOS_NO_TILES: AtomicBool = AtomicBool::new(false);
static TRASH_DAYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(90);
const NO_TILES: u32 = 120;
// an opening of its own while it lasts: no picture the window decoded
// before stands in for one the grid cannot have
fn walk_token() -> &'static str { if PHOTOS_NO_TILES.load(Ordering::SeqCst) { "walk-nt" } else { "walk" } }
fn no_tile(month: u32, i: u32) -> bool { PHOTOS_NO_TILES.load(Ordering::SeqCst) && month == 202512 && i < NO_TILES }
// A device that keeps nothing (photos.md, Browsing): each month's pack of
// tiles read from the boxes the first time it is drawn, PACK_FETCH each, as
// a device on the home network reads one; one read per pack, packs at once,
// every tile of a pack waiting for its read
static PHOTOS_COLD: Mutex<(bool, std::collections::BTreeMap<String, std::time::Instant>)> = Mutex::new((false, std::collections::BTreeMap::new()));
const PACK_FETCH: Duration = Duration::from_millis(25);

#[derive(Default)]
struct MemBlobs(Mutex<std::collections::BTreeMap<String, Vec<u8>>>);
impl commonty_photos_store::Blobs for MemBlobs {
    fn get(&self, name: &str) -> Result<Vec<u8>, String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).get(name).cloned().ok_or_else(|| "not found".into()) }
    fn put(&self, name: &str, bytes: &[u8]) -> Result<(), String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).insert(name.into(), bytes.to_vec()); Ok(()) }
    fn delete(&self, name: &str) -> Result<(), String> { self.0.lock().unwrap_or_else(|e| e.into_inner()).remove(name); Ok(()) }
    fn list(&self, prefix: &str) -> Result<Vec<(String, String)>, String> {
        Ok(self.0.lock().unwrap_or_else(|e| e.into_inner()).range(prefix.to_string()..).take_while(|(k, _)| k.starts_with(prefix)).map(|(k, v)| (k.clone(), v.len().to_string())).collect())
    }
    fn age(&self) -> Option<i64> { Some(0) }
}

fn walk_arrive() {
    // what the page sees arrive: seven photos a second for three seconds,
    // however fast this machine makes the real ones (walk_import), then the
    // page settles while the import's work goes on. Asked for by the step
    // that watches them come, so it never starts before that step looks
    std::thread::spawn(|| {
        while IMPORTING.load(Ordering::SeqCst) && IMPORTED.load(Ordering::SeqCst) < 21 {
            std::thread::sleep(std::time::Duration::from_secs(1));
            IMPORTED.fetch_add(7, Ordering::SeqCst);
        }
    });
}

fn walk_import(on: bool) {
    if !on {
        IMPORTING.store(false, Ordering::SeqCst);
        return;
    }
    if IMPORTING.swap(true, Ordering::SeqCst) { return; }
    IMPORTED.store(0, Ordering::SeqCst);
    std::thread::spawn(|| {
        let photos: Vec<Vec<u8>> = (0..4u8).map(|k| commonty_photos_render::sample(4000, 3000, 40 + k * 50)).collect();
        let mut n = 0u32;
        while IMPORTING.load(Ordering::SeqCst) {
            // a fresh library every so often: the walk keeps no 100 GB
            let dir = std::env::temp_dir().join(format!("walk-import-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            let Ok(mut lib) = commonty_photos_store::Photos::open(&dir, [7; 32], [9; 32]) else { return };
            let blobs = MemBlobs::default();
            for k in 0..40 {
                if !IMPORTING.load(Ordering::SeqCst) { break; }
                n += 1;
                // each file its own bytes, as an import's are
                let mut bytes = photos[k % photos.len()].clone();
                bytes.extend_from_slice(&n.to_be_bytes());
                let up = commonty_photos_store::library::Upload { name: format!("IMG_{n:05}.jpg"), bytes, from: Some("walk".into()), modified: 1_764_000_000, given: Default::default() };
                if let Err(e) = lib.add(&blobs, vec![up], 1_764_000_000) { eprintln!("walk: import: {e}"); }
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}

// The CPU time the window's web process has had, in ns: its main thread
// (the page's scripts, style, layout and paint) and all its threads. Read
// by PhotosScrollLoad around a scroll and said beside its counts: the
// thread's own work, not judged (it varies by machine). Null where
// it cannot be read (not Linux, or no such process seen). The busiest,
// should there be more than one
fn web_cpu() -> Value {
    #[cfg(target_os = "linux")]
    {
        let ns = |task: &std::path::Path| std::fs::read_to_string(task.join("schedstat")).ok()
            .and_then(|s| s.split_whitespace().next().and_then(|n| n.parse::<u64>().ok()));
        // the app's descendants (the sandbox puts a launcher between)
        let mut parent = std::collections::HashMap::new();
        for e in std::fs::read_dir("/proc").into_iter().flatten().flatten() {
            let Ok(pid) = e.file_name().to_string_lossy().parse::<u32>() else { continue };
            let Ok(stat) = std::fs::read_to_string(e.path().join("stat")) else { continue };
            let Some(rest) = stat.rfind(')').map(|i| &stat[i + 1..]) else { continue };
            if let Some(pp) = rest.split_whitespace().nth(1).and_then(|p| p.parse::<u32>().ok()) {
                parent.insert(pid, pp);
            }
        }
        let me = std::process::id();
        let ours = |mut p: u32| { for _ in 0..8 { match parent.get(&p) { Some(&pp) if pp == me => return true, Some(&pp) if pp > 1 => p = pp, _ => return false } } false };
        let mut best: Option<(u64, u64)> = None;
        for &pid in parent.keys() {
            let dir = std::path::PathBuf::from(format!("/proc/{pid}"));
            let comm = std::fs::read_to_string(dir.join("comm")).unwrap_or_default();
            if !comm.starts_with("WebKitWebProces") || !ours(pid) {
                continue;
            }
            let Some(main) = ns(&dir.join("task").join(pid.to_string())) else { continue };
            let all: u64 = std::fs::read_dir(dir.join("task")).into_iter().flatten().flatten().filter_map(|t| ns(&t.path())).sum();
            if best.is_none_or(|(m, _)| main > m) {
                best = Some((main, all));
            }
        }
        if let Some((main, all)) = best {
            return json!({ "main": main, "all": all });
        }
    }
    Value::Null
}

// The last saved recipe, exported by the device onto `original` (a white
// picture the editor's size), as PhotoEditText compares it with the editor's
// own canvas. With WALK_TEXT_REFERENCE set to a folder, the editor's canvas
// and the recipe are kept there: photos-render's fixture (tests/text.rs).
fn text_export(action: &Value) -> Result<Value, String> {
    use base64::Engine;
    let b64 = base64::engine::general_purpose::STANDARD;
    let recipe = LAST_EDIT.lock().unwrap_or_else(|e| e.into_inner()).clone().ok_or("nothing saved")?;
    let recipe: commonty_photos_core::recipe::Recipe = serde_json::from_value(recipe).map_err(|e| e.to_string())?;
    let original = b64.decode(action["original"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
    if let Some(dir) = std::env::var_os("WALK_TEXT_REFERENCE") {
        let dir = std::path::PathBuf::from(dir);
        let reference = b64.decode(action["reference"].as_str().unwrap_or_default()).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("text-reference.png"), reference).map_err(|e| e.to_string())?;
        std::fs::write(dir.join("text-reference.json"), serde_json::to_vec_pretty(&recipe).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    }
    Ok(json!({ "export": b64.encode(commonty_photos_render::edited(&original, &recipe)?) }))
}

// The walk's shared album (photos_albums.rs, made up): the family's, with
// photos Lingyun and David added; Ravi may be asked in
struct SharedWalk { entries: Vec<(String, &'static str)>, ravi: Option<&'static str> }
static SHARED_WALK: Mutex<Option<SharedWalk>> = Mutex::new(None);
const WALK_ALBUM: &str = "f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1a1";
fn shared_album(action: &Value) -> Result<Value, String> {
    let mut g = SHARED_WALK.lock().unwrap_or_else(|e| e.into_inner());
    let w = g.get_or_insert_with(|| SharedWalk {
        entries: (0..60).map(|i| (photo_id(202507, 900 + i), if i % 3 == 0 { "You" } else { "lingyun" })).collect(),
        ravi: None,
    });
    let view = |w: &SharedWalk| json!({ "album": WALK_ALBUM, "name": "Lake house 2025", "org": "f0".repeat(32), "orgName": "Our family",
        "canAdd": true, "canManage": true,
        "entries": w.entries.iter().enumerate().map(|(i, (id, by))| json!({ "id": id, "tile": &id[48..], "taken": 1_752_000_000 - i as i64 * 3600,
            // the second a phone's video (WALK_VIDEO), as a shared one plays
            "media": u8::from(i == 1), "duration": if i == 1 { 12_000 } else { 0 }, "width": 4000, "height": 3000, "by": by })).collect::<Vec<_>>() });
    let ids = || action["ids"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect::<Vec<_>>()).unwrap_or_default();
    let members = |w: &SharedWalk| {
        let mut m = vec![
            json!({ "key": "01".repeat(32), "username": "david", "me": true, "rung": "write", "invited": false, "canRemove": false }),
            json!({ "key": "02".repeat(32), "username": "lingyun", "me": false, "rung": "write", "invited": false, "canRemove": false }),
        ];
        if let Some(r) = w.ravi { m.push(json!({ "key": "04".repeat(32), "username": "ravi", "me": false, "rung": r, "invited": true, "canRemove": true })); }
        let others = if w.ravi.is_some() { json!([]) } else { json!([{ "key": "04".repeat(32), "username": "ravi" }]) };
        json!({ "members": m, "others": others, "canManage": true })
    };
    match action["do"].as_str().unwrap_or_default() {
        "sharedList" | "sharedRefresh" => Ok(json!([{ "album": WALK_ALBUM, "name": "Lake house 2025", "org": "f0".repeat(32), "orgName": "Our family",
            "count": w.entries.len(), "cover": w.entries.first().map(|e| e.0.clone()), "coverTile": w.entries.first().map(|e| e.0[48..].to_string()) }])),
        "sharedOpen" | "sharedSync" | "sharedNew" => Ok(view(w)),
        "sharedAdd" => {
            // one of them has a blur: asked first, as the device does
            if action["whole"] != true { return Ok(json!({ "blurred": 1 })); }
            for id in ids().into_iter().rev() { w.entries.insert(0, (id, "You")); }
            Ok(view(w))
        }
        "sharedRemove" => {
            let gone = ids();
            w.entries.retain(|(id, _)| !gone.contains(id));
            Ok(view(w))
        }
        "sharedMembers" => Ok(members(w)),
        "sharedInvite" => { w.ravi = Some(if action["rung"] == "write" { "write" } else { "read" }); Ok(members(w)) }
        "sharedUninvite" => { w.ravi = None; Ok(members(w)) }
        _ => Err("not a Photos request".into()),
    }
}

// said once: a step asked for the walk's video, and no file was named for it
static NO_VIDEO: std::sync::Once = std::sync::Once::new();

/// Part of the walk's video ("/walk/m/<id>", or a shared album's), the file WALK_VIDEO names (the
/// app check makes one with ffmpeg): its opening seconds at once, as from
/// this device's disk, and anything later after a slow network's delay.
pub fn video(path: &str, start: u64, len: u64) -> Result<commonty_app_photos::photos::Played, String> {
    // a file of a repository of the walk's, as in the app
    if let Some((kind @ ("rv" | "rs"), name)) = path.strip_prefix("/walk/").and_then(|r| Some((r.split('/').next()?, r.splitn(3, '/').nth(2)?))) {
        let name = hex::decode(name).ok().and_then(|n| String::from_utf8(n).ok()).ok_or("no such file")?;
        return crate::opened::git_part(&|a| git(a, None), &name, kind == "rs", start, len);
    }
    if let Some(b) = crate::walk_files::bytes(path) {
        let b = b?;
        let (at, total) = ((start as usize).min(b.len()), b.len() as u64);
        let to = at.saturating_add(len.min(4 << 20) as usize).min(b.len());
        if at >= to { return Err("past the file's end".into()); }
        return Ok(commonty_app_photos::photos::Played { bytes: b[at..to].to_vec(), start, total });
    }
    static FILE: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    static HEVC: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    static SOUND: std::sync::OnceLock<Option<Vec<u8>>> = std::sync::OnceLock::new();
    // the library's, a movie's, or a shared album's ("/walk/a/<album>/m/<id>")
    let shared = path.strip_prefix("/walk/a/").and_then(|r| r.split_once('/')).is_some_and(|(_, r)| r.starts_with("m/"));
    if !path.starts_with("/walk/m/") && !path.starts_with("/walk/mv/") && !path.starts_with("/walk/fv/") && !shared { return Err("no such video".into()); }
    // a video no window can play: bytes that are not one
    if path.ends_with("ffff") {
        let junk = vec![7u8; 64 << 10];
        let at = (start as usize).min(junk.len());
        let to = at.saturating_add(len.min(1 << 20) as usize).min(junk.len());
        if at >= to { return Err("past the video's end".into()); }
        return Ok(commonty_app_photos::photos::Played { bytes: junk[at..to].to_vec(), start, total: junk.len() as u64 });
    }
    // Files' sound (its name ends in ".m4a", in hex); an iPhone's HEVC video,
    // for ids ending "eeee"; a Pixel's H.264 for the rest
    let (file, of) = if path.ends_with("2e6d3461") { (&SOUND, "WALK_SOUND") } else if path.ends_with("eeee") { (&HEVC, "WALK_VIDEO_HEVC") } else { (&FILE, "WALK_VIDEO") };
    let file = file.get_or_init(|| std::env::var_os(of).and_then(|p| std::fs::read(p).ok()))
        .as_ref().ok_or_else(|| {
            NO_VIDEO.call_once(|| eprintln!("walk: WALK_VIDEO, WALK_VIDEO_HEVC or WALK_SOUND names no file that can be read, so it can not play (app/check-native-ui.sh makes all three)"));
            "no video in this walk"
        })?;
    let total = file.len() as u64;
    if start >= total { return Err("past the video's end".into()); }
    let len = len.min(commonty_photos_store::library::MOST_READ).min(total - start);
    let opening = commonty_photos_store::library::head_len(total, commonty_photos_core::mp4::duration_ms(file).unwrap_or(0));
    if start + len > opening { std::thread::sleep(Duration::from_millis(250)); }
    let at = start as usize;
    Ok(commonty_app_photos::photos::Played { bytes: file[at..at + len as usize].to_vec(), start, total })
}

fn walk_screen(size: commonty_photos_core::pack::Size) -> &'static Vec<u8> {
    static SCREEN: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    static HALF: std::sync::OnceLock<Vec<u8>> = std::sync::OnceLock::new();
    if size == commonty_photos_core::pack::Size::Half { HALF.get_or_init(|| commonty_photos_render::sample(1280, 853, 120)) }
    else { SCREEN.get_or_init(|| commonty_photos_render::sample(2560, 1706, 120)) }
}

// the walk's fitted pictures, made as the device makes them (photos_fit.rs)
fn walk_fitted() -> &'static std::sync::Arc<commonty_app_photos::photos_fit::Fitted> {
    static F: std::sync::OnceLock<std::sync::Arc<commonty_app_photos::photos_fit::Fitted>> = std::sync::OnceLock::new();
    F.get_or_init(|| commonty_app_photos::photos_fit::Fitted::new(192 << 20, Box::new(|_, size| Some(std::sync::Arc::new(walk_screen(size).clone())))))
}

/// A picture for the walk: "/walk/<size>/<id>" or "/walk/v/<w>x<h>/<id>",
/// from a few made once, as the device's own `photo_bytes` answers.
// the grid's made-up tiles, sixteen of each size
fn walk_tiles(px: u32) -> &'static Vec<Vec<u8>> {
    static PICS: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    static PICS2: std::sync::OnceLock<Vec<Vec<u8>>> = std::sync::OnceLock::new();
    let lock = if px == 256 { &PICS } else { &PICS2 };
    lock.get_or_init(|| (0..16u8).map(|k| commonty_photos_render::sample(px, px, k * 16)).collect())
}

// the walk's camera raw files (NEF-shaped, a JPEG in a SubIFD, turned a
// quarter by the raw's orientation) and their grid tiles
fn walk_raw_at(i: u32) -> bool { i % 41 == 7 && i % 37 != 5 }
type Tiles = (Vec<u8>, Vec<u8>);
fn walk_raw() -> Result<&'static Tiles, String> {
    static R: std::sync::OnceLock<Result<Tiles, String>> = std::sync::OnceLock::new();
    R.get_or_init(|| {
        let nef = commonty_photos_core::raw::sample(&commonty_photos_render::sample(1600, 1200, 220), 6, "2025:12:01 10:00:00");
        commonty_photos_render::make(&nef).map(|r| (r.grid, r.grid2x))
    }).as_ref().map_err(Clone::clone)
}

// the walk's video's first frame as grid tiles (photos_mend.rs), where
// this computer has ffmpeg
fn walk_frame() -> Option<&'static (Vec<u8>, Vec<u8>)> {
    static F: std::sync::OnceLock<Option<(Vec<u8>, Vec<u8>)>> = std::sync::OnceLock::new();
    F.get_or_init(|| {
        let bytes = std::fs::read(std::env::var_os("WALK_VIDEO")?).ok()?;
        let n = bytes.len() as u64;
        let r = commonty_photos_render::make(&commonty_app_movies::movies_convert::frame_of(bytes, n)?).ok()?;
        Some((r.grid, r.grid2x))
    }).as_ref()
}

/// The walk's pictures, made before its steps as a device's are made at
/// upload: making them is no part of what a step measures.
fn walk_pictures() {
    walk_tiles(256);
    walk_tiles(512);
    walk_frame();
    walk_screen(commonty_photos_core::pack::Size::Screen);
    walk_screen(commonty_photos_core::pack::Size::Half);
}

// the original the walk zooms into: 50 megapixels, as today's phones make,
// of the screen picture's shape, and larger than walk_month's record of it, so
// 100 % is the file's own
fn walk_deep() -> Result<&'static commonty_photos_render::Deep, String> {
    static D: std::sync::OnceLock<Result<commonty_photos_render::Deep, String>> = std::sync::OnceLock::new();
    D.get_or_init(|| commonty_photos_render::Deep::open(&commonty_photos_render::sample(8640, 5760, 90))).as_ref().map_err(Clone::clone)
}

// the same with the edits it shows with
fn walk_deep_edited(id: &str) -> Result<std::sync::Arc<commonty_photos_render::Deep>, String> {
    type Made = Option<(i64, std::sync::Arc<commonty_photos_render::Deep>)>;
    static D: Mutex<Made> = Mutex::new(None);
    let (_, n, r) = walk_edit(id).ok_or("no edits")?;
    let mut d = D.lock().unwrap_or_else(|e| e.into_inner());
    if d.as_ref().is_none_or(|d| d.0 != n) {
        *d = Some((n, std::sync::Arc::new(commonty_photos_render::Deep::edited(&commonty_photos_render::sample(8640, 5760, 90), &r)?)));
    }
    Ok(d.as_ref().ok_or("no edits")?.1.clone())
}

pub fn photo(path: &str) -> Result<(Vec<u8>, &'static str, bool), String> {
    let mut parts = path.trim_start_matches('/').splitn(3, '/');
    if !parts.next().is_some_and(|t| t.starts_with("walk")) { return Err("no such picture".into()); }
    let size = match parts.next().unwrap_or("") { "ft" => "g2", "fp" => "s", s => s }; // Files' own
    let rest = parts.next().unwrap_or("");
    // the page's own time on a CPU, asked and waited for (`work` in HELPERS)
    if rest == "cpu" { return Ok((web_cpu().to_string().into_bytes(), "application/json", true)); }
    let id = rest.rsplit('/').next().unwrap_or("");
    let n = id.split('.').next().unwrap_or("").bytes().fold(0usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize));
    match size {
        "g" | "g2" => {
            let num = |h: Option<&str>| h.and_then(|h| u32::from_str_radix(h.split('.').next()?, 16).ok());
            if let (Some(m), Some(i)) = (num(id.get(..32)), num(id.get(32..))) {
                if no_tile(m, i) { return Err("no tile for that photo".into()); }
            }
            let ready = {
                // the pack's month: the id's first half (photo_id)
                let mut c = PHOTOS_COLD.lock().unwrap_or_else(|e| e.into_inner());
                let pack = format!("{size}/{}", id.get(..32).unwrap_or(id));
                if c.0 { Some(*c.1.entry(pack).or_insert_with(|| std::time::Instant::now() + PACK_FETCH)) } else { None }
            };
            if let Some(at) = ready { std::thread::sleep(at.saturating_duration_since(std::time::Instant::now())); }
            // a video's tile: a frame of the walk's own video, made by
            // ffmpeg in its sandbox as the mending pass makes one
            let video = num(id.get(32..)).is_some_and(|i| i % 37 == 5);
            if let Some((g, g2)) = video.then(walk_frame).flatten() { return Ok((if size == "g" { g.clone() } else { g2.clone() }, "image/jpeg", true)); }
            // a camera raw file's tile: made from the JPEG it carries, as
            // an import makes it
            if num(id.get(32..)).is_some_and(walk_raw_at) {
                let (g, g2) = walk_raw()?;
                return Ok((if size == "g" { g.clone() } else { g2.clone() }, "image/jpeg", true));
            }
            let pics = walk_tiles(if size == "g" { 256 } else { 512 });
            Ok((walk_edited(id, pics[n % pics.len()].clone())?, "image/jpeg", true))
        }
        // a view's photos in 16 colours each, as photos_glance.rs gives them
        "gl" => walk_glances(),
        // a screen of tiles as one small picture, as photos.rs makes it
        "gs" => {
            let tiles: Vec<_> = rest.split('-').map(|id| photo(&format!("/walk/g/{id}")).ok().map(|t| t.0)).collect();
            Ok((commonty_photos_render::sheet(&tiles)?, "image/jpeg", false))
        }
        "s" => Ok((walk_screen(commonty_photos_core::pack::Size::Screen).clone(), "image/jpeg", true)),
        "d" => {
            let mut at = rest.split(['/', '-']).filter_map(|n| n.parse().ok());
            let (Some(level), Some(c), Some(r)) = (at.next(), at.next(), at.next()) else { return Err("no such picture".into()) };
            if id.contains('.') { return Ok((walk_deep_edited(id)?.piece(level as usize, c, r)?, "image/jpeg", false)); }
            Ok((walk_deep()?.piece(level as usize, c, r)?, "image/jpeg", false))
        }
        // the map's built-in world, as the app serves it
        "w" => Ok((commonty_app_photos::map::world_tile(rest)?, "application/x-protobuf", true)),
        // a shared album's tile or screen picture
        "a" if rest.contains("/t/") => Ok((walk_tiles(512)[n % 16].clone(), "image/jpeg", true)),
        "a" if rest.contains("/s/") => Ok((walk_screen(commonty_photos_core::pack::Size::Screen).clone(), "image/jpeg", true)),
        // a catalogue's record in Music, and an item of the Archive (walk_music.rs)
        "mr" | "mu" => Ok((walk_tiles(512)[n % 16].clone(), "image/jpeg", true)),
        // Movies' posters, backdrops and stills
        "ma" => Ok((walk_screen(commonty_photos_core::pack::Size::Half).clone(), "image/jpeg", true)),
        "v" => {
            let size = rest.split_once('/').and_then(|(d, _)| commonty_app_photos::photos::fit_size(d)).ok_or("no such picture")?;
            Ok((walk_fitted().get(id, size, |s| walk_edited(id, walk_screen(s).clone()))?.to_vec(), "image/jpeg", true))
        }
        _ => Err("no such picture".into()),
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod sections {
    /// A way in that the computer's walk takes and the phone's does not would
    /// go unseen on the phone
    #[test]
    fn the_phone_takes_every_way_in_the_computer_does() {
        let phone: Vec<&str> = android().iter().map(|s| s.name).collect();
        for st in desktop().into_iter().take_while(|st| st.name != "Mail") {
            // the computer's look at the phone's first screen is the phone's first step
            let name = if st.name == "Welcome" { "PhoneWelcome" } else { st.name };
            assert!(phone.contains(&name), "{name} is not walked on the phone");
        }
    }

    use super::*;

    // an app the build lists has steps of its own, and no app is walked that
    // the build does not list
    #[test]
    fn the_apps_walked_are_the_apps_listed() {
        let walked: std::collections::BTreeSet<&str> = SECTIONS.iter().copied().filter(|s| !["shell", "settings", "org"].contains(s)).collect();
        // (the walk's build lists the translator on a computer too)
        let listed = super::walk_apps().into_iter().collect();
        assert_eq!(walked, listed);
    }

    // every boundary names a step of its list and a known section, every
    // section has steps, and the sections together are the whole walk
    /// What the walk itself keeps on the page no step writes over, nor reads
    /// as its own: `__was` was once both, and hid what a step had noted
    #[test]
    fn no_step_uses_the_names_the_walk_keeps() {
        let own = ["__before", "__check", "__heldBefore", "__look", "__shortDue", "__unwrapped"];
        let names = |js: &'static str| js.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        for st in desktop().iter().chain(&phone()) {
            for n in names(st.act).chain(names(st.expect)) {
                assert!(!own.contains(&n), "{} uses {n}, the walk's own", st.name);
            }
        }
    }

    #[test]
    fn the_sections_split_the_whole_walk() {
        let desktop = with_orgs(with_hands(desktop()), "OfflineLast", crate::walk_org::DESKTOP);
        let phone = with_orgs(phone(), "PhoneLocked", crate::walk_org::PHONE);
        for (table, steps) in [(DESKTOP_SECTIONS, &desktop), (PHONE_SECTIONS, &phone)] {
            assert_eq!(table[0].1, "shell", "a walk starts in the shell");
            for (name, section) in table {
                assert!(steps.iter().any(|st| st.name == *name), "{name} is not a step");
                assert!(SECTIONS.contains(section), "{section} is not a section");
            }
        }
        for (s, n) in NEEDS {
            assert!(SECTIONS.contains(s) && SECTIONS.contains(n), "{s} needs {n}");
        }
        let mut seen: Vec<&str> = DESKTOP_SECTIONS.iter().chain(PHONE_SECTIONS).map(|(_, s)| *s).collect();
        seen.push("org");
        for s in SECTIONS {
            assert!(seen.contains(s), "{s} has no steps");
        }
        // the player's window and the other one together too
        let names = |steps: Vec<Step>| steps.iter().map(|st| st.name).collect::<Vec<_>>();
        let whole = || with_orgs(with_hands(super::desktop()), "OfflineLast", crate::walk_org::DESKTOP);
        let (apart, only) = (names(player_part(whole(), "apart")), names(player_part(whole(), "only")));
        for st in &desktop {
            assert!(apart.contains(&st.name) != only.contains(&st.name) || !st.name.starts_with("Player"), "{} is walked in one of the two", st.name);
            assert!(apart.contains(&st.name) || only.contains(&st.name), "{} is walked", st.name);
        }
        assert!(only.contains(&"Movies") && only.last().is_some_and(|n| n.starts_with("Player")));
        assert_eq!(names(player_part(whole(), "")).len(), desktop.len());
        assert!(player_part(super::phone(), "only").is_empty() && !super::phone().iter().any(|st| st.name.starts_with("Player")));
        // unset, nothing is left out
        assert!(std::env::var("WALK_PLAYER").is_err());
        assert!(std::env::var("WALK_SECTIONS").is_err());
        assert_eq!(desktop_all().len(), desktop.len());
        assert_eq!(phone_all().len(), phone.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn on_the_phone_every_import_of_a_step_goes_through_the_page() {
        let act = "(async () => { const m = await import('./screens/home.js'); await import('/kit/x.js'); })()";
        assert_eq!(
            rewritten(act, true),
            "(async () => { const m = await __w.import('./screens/home.js'); await __w.import('/kit/x.js'); })()"
        );
        // elsewhere the step is left as it is, and a step with no import too
        assert_eq!(rewritten(act, false), act);
        assert_eq!(rewritten("window.__w.click('x')", true), "window.__w.click('x')");
        // the helper the rewrite calls is on the page
        assert!(HELPERS.contains("import(path) { return import(new URL(path, location.href).href); }"), "window.__w has no import");
    }
}

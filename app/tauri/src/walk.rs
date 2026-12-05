//! `--walk`: the page in the real window engine, walked through its main
//! screens by clicking what a person clicks, at desktop size and at phone
//! width. The window's commands answer from a made-up account kept here (no
//! device, box or service is touched). Passes (exit 0) only when every step
//! showed what it should and nothing went wrong in the page: no uncaught
//! error or rejected promise, nothing written to its console as an error or
//! warning, no content policy refusal, and the fonts loaded. With
//! `WALK_SHOT` set, it runs `sh -c "$WALK_SHOT <step>"` after each step (a
//! screenshot). Run under Xvfb (app/package.nix, the app check).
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
    ON.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(300));
        eprintln!("walk: no verdict within five minutes");
        std::process::exit(1);
    });
}

/// Where the made-up device is
struct World {
    set_up: bool,
    unlocked: bool,
    needs_pin: bool,
    joining: bool,
    holding: Option<String>,
    update_ready: bool,
    empty: bool,
    password: bool,
    offline: bool,
}

static WORLD: Mutex<World> = Mutex::new(World {
    set_up: false,
    unlocked: false,
    needs_pin: true,
    joining: false,
    holding: None,
    update_ready: false,
    empty: false,
    password: true,
    offline: false,
});

// the window, for what the app tells the page on its own (online.rs)
static APP: std::sync::OnceLock<tauri::AppHandle> = std::sync::OnceLock::new();

fn world() -> std::sync::MutexGuard<'static, World> {
    WORLD.lock().unwrap_or_else(|e| e.into_inner())
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

const CODE: &str = "K7D2P-4X9M2-C8QRT-VW3YZ-A6BNF-H";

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
        "keyStore": "the TPM",
        "version": env!("CARGO_PKG_VERSION"),
        "signIn": ["recovery", "password", "securityKey", "nativePasskey"],
        "settings": { "background": true, "autostart": true, "idleMinutes": 15 },
        "account": (w.set_up && w.unlocked).then(|| json!({ "username": "david", "ways": ways(&w), "reminder": false, "admin": true })),
        "holding": w.holding.as_ref().map(|n| json!({ "name": n, "until": now() + 1800 })),
        "joining": w.joining.then(|| json!({ "name": "david", "code": CODE, "qr": crate::signin::qr(CODE) })),
        "username": w.set_up.then_some("david"),
        "mailDomain": "commonty.org",
        "updateReady": w.update_ready.then_some("0.2"),
        "offline": w.offline && w.unlocked,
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
    let hour = 3600;
    vec![
        entry("m1", "lingyun", "lingyun@commonty.org", "david@commonty.org", "Photos from the weekend", hour / 2, true, false, 1),
        entry("m2", "Hardware Store", "orders@store.example", "shopping.k7d2@commonty.org", "Your order has shipped", hour, false, false, 0),
        entry("m3", "sam", "sam@commonty.org", "david@commonty.org", "Box is plugged in", 26 * hour, true, true, 0),
        entry("m4", "Bank", "notices@bank.example", "bank.p4x9@commonty.org", "Your statement is ready", 4 * 24 * hour, false, true, 0),
    ]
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
            json!([{ "index": 0, "name": "lake-sunset.jpg", "mime": "image/jpeg", "size": 4_200_000, "ext": "jpg" }]),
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
    // text mail as the inbox splits it: the page draws only these
    let mut parts = vec![];
    if html.is_none() {
        (parts, links) = message::text_parts(&text);
    }
    Ok(json!({
        "entry": e, "text": text, "html": html, "links": links, "parts": parts, "attachments": files, "blocked": blocked,
        "note": null, "noReply": (!member).then_some(commonty_mail::summary::NO_REPLY),
    }))
}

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
    let answer = answer(invoke.message.command(), &args);
    match answer {
        Ok(v) => invoke.resolver.resolve(v),
        Err(e) => invoke.resolver.reject(e),
    }
    true
}

/// The made-up account set up and open, as the frame test starts it
pub(crate) fn signed_in() {
    let mut w = world();
    (w.set_up, w.unlocked, w.needs_pin) = (true, true, false);
}

/// A command answered from the made-up account
pub(crate) fn answer(command: &str, args: &Value) -> Result<Value, String> {
    let text = |k: &str| args[k].as_str().unwrap_or_default().to_string();
    match command {
        "status" => Ok(status()),
        "list_things" => Ok(list_things()),
        "open_thing" => open_thing(text("name")),
        "unlock" => unlock(args["pin"].as_str().map(String::from)).map(|_| Value::Null),
        "lock" => {
            lock();
            Ok(Value::Null)
        }
        "activity" => Ok(Value::Null),
        "sign_in" => sign_in(args["way"].clone()),
        "manage" => manage(args["action"].clone()),
        "mail" => mail(args["action"].clone()),
        "admin" => admin(args["action"].clone()),
        "my_boxes" => Ok(boxes().clone().into()),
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
                crate::devkey::check_new_pin(&new).map(|_| Value::Null)
            }
        }
        "try_now" => {
            world().offline = false;
            if let Some(app) = APP.get() {
                crate::online::tell(app, false);
            }
            Ok(json!({ "offline": false }))
        }
        other => Err(format!("no command {other}")),
    }
}

fn status() -> Value {
    LOADED.store(true, Ordering::SeqCst);
    status_now()
}

fn list_things() -> Value {
    things()
}

fn open_thing(name: String) -> Result<Value, String> {
    match name.as_str() {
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

fn lock() {
    let mut w = world();
    w.unlocked = false;
    // an update came while it was open
    w.update_ready = true;
}

fn sign_in(way: Value) -> Result<Value, String> {
    let mut w = world();
    match way["way"].as_str().unwrap_or_default() {
        "join" => {
            w.joining = true;
            Ok(json!({ "joining": { "name": "david", "code": CODE, "qr": crate::signin::qr(CODE) }, "done": false }))
        }
        "poll" => Ok(json!({ "done": false })),
        "hold" => {
            w.holding = Some(way["name"].as_str().unwrap_or_default().to_string());
            Ok(json!({ "done": false }))
        }
        "create" => {
            let pin = way["pin"].as_str().unwrap_or_default();
            if w.needs_pin {
                crate::devkey::check_new_pin(pin)?;
            }
            w.set_up = true;
            w.unlocked = true;
            w.holding = None;
            Ok(json!({ "recovery": "CRK1-ABCDE-FGHJK-MNPQR-STVWX-YZ012-34567-89ABC", "done": true }))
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
        // a made-up key in the shape sign-up shows
        "newRecovery" => Ok(json!({ "recovery": "CRK1-QW3RT-Y7UPA-SDF2G-HJK9L-ZXC4V-BNM8Q-W2E5R-T6YU7-IOP0A-SDF3G-HJ", "done": false })),
        _ => Ok(json!({ "done": true })),
    }
}

fn mail(action: Value) -> Result<Value, String> {
    match action["do"].as_str().unwrap_or_default() {
        "list" => {
            let f = &action["filter"];
            let text = f["text"].as_str().unwrap_or_default().to_lowercase();
            let list: Vec<Value> = entries()
                .into_iter()
                .filter(|_| f["sent"] != true && f["spam"] != true)
                .filter(|e| f["unread"] != true || e["read"] == false)
                .filter(|e| f["membersOnly"] != true || e["member"] == true)
                .filter(|e| text.is_empty() || e["subject"].as_str().unwrap_or_default().to_lowercase().contains(&text))
                .collect();
            let unread = entries().iter().filter(|e| e["read"] == false).count();
            Ok(json!({ "entries": list, "unread": unread, "addresses": ["david", "shopping.k7d2", "bank.p4x9"] }))
        }
        "open" => opened(action["id"].as_str().unwrap_or_default()),
        "aliases" => Ok(json!([{ "name": "shopping.k7d2", "on": true }, { "name": "bank.p4x9", "on": true }, { "name": "newsletter.m2c8", "on": false }])),
        "attach" | "unattach" => Ok(json!([])),
        _ => Ok(json!({ "ok": true })),
    }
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
        "remove" => {
            members.retain(|m| m["key"] != key);
            Ok(json!({ "ok": true }))
        }
        _ => Ok(json!({ "ok": true })),
    }
}

static BOXES: Mutex<Vec<Value>> = Mutex::new(Vec::new());

fn boxes() -> std::sync::MutexGuard<'static, Vec<Value>> {
    let mut b = BOXES.lock().unwrap_or_else(|e| e.into_inner());
    if b.is_empty() {
        b.push(json!({ "id": "box-7f3a", "name": "home1", "added": 1_796_000_000, "up": true }));
        b.push(json!({ "id": "box-c21e", "name": "cabin", "added": 1_796_100_000, "up": false }));
    }
    b
}

fn rename_box(id: &str, name: &str) -> Result<Value, String> {
    let mut b = boxes();
    let found = b.iter_mut().find(|x| x["id"] == id).ok_or("no such box")?;
    found["name"] = json!(name);
    Ok(found.clone())
}

fn set_setting(name: String, value: Value) -> Result<Value, String> {
    if name == "walk" {
        verdict(&value);
    }
    if name == "walk-world" {
        let mut w = world();
        w.empty = value["empty"].as_bool().unwrap_or(w.empty);
        w.needs_pin = value["needsPin"].as_bool().unwrap_or(w.needs_pin);
        w.update_ready = value["updateReady"].as_bool().unwrap_or(w.update_ready);
        if let Some(off) = value["offline"].as_bool() {
            w.offline = off;
            // as the app tells it when a service stops answering
            if let Some(app) = APP.get() {
                crate::online::tell(app, off);
            }
        }
        return Ok(json!({}));
    }
    Ok(json!({ "background": true, "autostart": true, "idleMinutes": 15 }))
}

// One step: what to do in the page, the screenshot's name, and what must be
// on the page after
struct Step {
    name: &'static str,
    act: &'static str,
    expect: &'static str,
}

const fn s(name: &'static str, act: &'static str, expect: &'static str) -> Step {
    Step { name, act, expect }
}

// small page helpers the steps use: click by text or selector, type, and the world changed
const HELPERS: &str = "window.__w = {\
  click(sel, text) { const all = [...document.querySelectorAll(sel)]; const e = text ? all.find((x) => x.textContent.trim() === text) || all.find((x) => x.textContent.includes(text)) : all[0];\
    if (!e) { window.__errors.push('walk: nothing to click: ' + sel + ' ' + (text || '')); return; } e.click(); },\
  type(sel, v) { const e = document.querySelector(sel); if (!e) { window.__errors.push('walk: no field ' + sel); return; }\
    e.value = v; e.dispatchEvent(new Event('input', { bubbles: true })); },\
  world(v) { return window.__TAURI__.core.invoke('set_setting', { name: 'walk-world', value: v }); },\
  menu(item) { this.click('c-header .me'); this.click('c-header [role=menuitem]', item); },\
};";

fn desktop() -> Vec<Step> {
    vec![
        s("Login", "", "c-field#name"),
        s("SecurityKey", "__w.click('.gate .out .link', 'Use a security key')", "c-field#key-pin"),
        s("Recovery", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => __w.click('.gate .out .link', 'Use your recovery key'), 300)", "c-field#recovery"),
        s("Approve", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => { __w.type('#name input', 'david'); __w.type('#signin-pin input', '123456'); __w.click('.gate .out .link', 'Approve from another device'); }, 300)", ".approve-card canvas"),
        s("Join", "__w.click('.gate .out .link', 'Back to sign in'); setTimeout(() => __w.click('.gate .out .link', 'Join with an invite'), 300)", "c-field#invite"),
        s("PickName", "__w.type('#invite input', 'K7D2P-4X9M2-C8QRT'); __w.click('.gate c-button button')", "c-field#new-name"),
        s("DevicePin", "__w.type('#new-name input', 'david'); __w.click('.gate c-button button')", "c-pin#create-pin"),
        s("PinSix", "__w.type('#create-pin input', '12a34567')", "=document.querySelector('#create-pin input').value === '123456' && document.querySelectorAll('#create-pin .cell').length === 6 && document.querySelectorAll('#create-pin .cell.on').length === 6"),
        s("PinShort", "__w.type('#create-pin input', '12345'); __w.click('.gate c-button button')", "=document.querySelector('c-pin#create-pin') && !document.querySelector('c-codebox') && document.querySelectorAll('#create-pin .cell').length === 6"),
        s("RecoveryShow", "__w.type('#create-pin input', '123456'); __w.click('.gate c-button button')", "c-codebox code"),
        s("Home", "__w.click('.gate c-button button', \"I've saved it\")", ".home-page .apps"),
        s("Mail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        s("MailRead", "__w.click('.mail .msg')", ".reader .text-body"),
        s("MailHtml", "__w.click('.mail .msg', 'Your order has shipped')", ".html-body iframe#mail-html"),
        s("MailLink", "__w.click('.mail .msg', 'Box is plugged in'); setTimeout(() => __w.click('.text-body .link'), 600)", ".ask-open"),
        s("MailCompose", "__w.click('.cmd.new')", ".compose textarea"),
        s("MailAddresses", "__w.click('.compose-bar .ghost', 'Discard'); setTimeout(() => __w.click('.folder.manage'), 600)", ".addresses .addr-row"),
        s("Files", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".ftable .frow"),
        s("FilesFolder", "__w.click('.ftable .frow', 'Photos')", ".ftable .frow"),
        s("FileViewer", "__w.click('.files-top .up', 'Files'); setTimeout(() => __w.click('.ftable .frow', 'notes.txt'), 500)", ".viewer .page"),
        s("Search", "__w.type('c-header .search input', 'lake'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", ".results .hit"),
        s("StateOffline", "__w.world({ offline: true })", "#offline:not([hidden]) c-button"),
        s("OfflineTryNow", "__w.click('#offline c-button button', 'Try now')", "#offline[hidden]"),
        s("SettingsAccount", "__w.menu('Settings')", "c-tabs"),
        s("SettingsRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsAdmin", "__w.click('c-row .act', 'Keep'); __w.click('c-tabs button', 'Admin')", ".invite-form"),
        s("StateToast", "__w.click('c-row .act', 'Make admin')", "#toast:not([hidden])"),
        s("AdminInvites", "", "=[...document.querySelectorAll('.open-invites c-row')].some((r) => r.textContent.includes('sam@example.com') && r.querySelector('.meta')?.textContent.startsWith('Sent '))"),
        s("CancelInvite", "__w.click('.open-invites c-row .act', 'Cancel invite')", ".open-invites c-row .ask"),
        s("InviteCancelled", "__w.click('.open-invites c-row .act.danger')", "=!document.querySelector('.open-invites c-row')"),
        s("MakeMember", "__w.click('c-row .act', 'Make member')", "=[...document.querySelectorAll('c-row')].some((r) => r.textContent.startsWith('lingyun') && !r.querySelector('c-badge') && r.textContent.includes('Make admin'))"),
        s("RemoveMember", "__w.click('c-row .act', 'Remove')", "c-row .ask"),
        s("MemberRemoved", "[...document.querySelectorAll('c-row')].find((r) => r.querySelector('.ask')).querySelector('.act.danger').click()", "=![...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'lingyun')"),
        s("SettingsHardware", "__w.click('c-tabs button', 'Hardware')", ".storage:not([hidden]) .meter"),
        s("HardwareRename", "__w.click('c-row .act', 'Rename')", "c-row input.rename"),
        s("HardwareRenamed", "__w.type('c-row input.rename', 'garage'); __w.click('c-row .act.save')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'garage')"),
        s("AddBox", "__w.click('c-button button', 'Add a box')", "c-field#box-name"),
        s("BoxAdded", "__w.type('#box-name input', 'box-9b1c'); __w.click('.flow c-button button', 'Add box')", "=[...document.querySelectorAll('c-row .title .text')].some((t) => t.textContent === 'box-9b1c')"),
        s("HardwareRemove", "__w.click('c-row .act', 'Remove')", "c-row .act.danger"),
        s("SettingsDevice", "__w.click('c-row .act', 'Keep'); __w.click('c-tabs button', 'This device')", "c-toggle"),
        s("ChangePin", "__w.click('c-row .act', 'Change')", "c-pin#pin-new"),
        s("PinChanged", "__w.type('#pin-now input', '123456'); __w.type('#pin-new input', '654321'); __w.click('.flow c-button button', 'Save PIN')", "=!document.querySelector('#toast').hidden && document.querySelector('c-toggle')"),
        s("AddDevice", "__w.click('c-tabs button', 'Account'); setTimeout(() => __w.click('c-button button', 'Add a device'), 300)", "c-field#approve-code"),
        s("AddKey", "__w.click('.back-link'); setTimeout(() => __w.click('c-button button', 'Add a security key'), 300)", "c-field#manage-key-pin"),
        s("AddPasskey", "__w.click('.back-link'); setTimeout(() => __w.click('c-button button', 'Add a passkey'), 300)", "c-pin#again"),
        s("ChangePassword", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Change'), 300)", "c-field#new-password"),
        s("ReplaceRecovery", "__w.click('.back-link'); setTimeout(() => __w.click('c-row .act', 'Replace'), 300)", "c-field#current-recovery"),
        s("ReplaceRecoveryShown", "__w.type('#current-recovery input', 'CRK1-AAAAA'); __w.type('#again input', '123456'); __w.click('.flow c-button button', 'Continue')", ".flow c-codebox.print-this"),
        s("RecoveryReplaced", "__w.click('.flow c-button button', \"I've saved it\")", "=!document.querySelector('#toast').hidden && document.querySelector('c-tabs')"),
        s("Locked", "__w.menu('Lock')", ".locked c-pin#pin"),
        s("StateUpdate", "__w.type('#pin input', '123456'); __w.click('.locked c-button button')", "#banner:not([hidden])"),
        s("MailEmpty", "__w.world({ empty: true }).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Mail'), 300); })", ".list .nothing"),
        s("FilesEmpty", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300)", ".no-files"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneHome", "__w.world({ empty: false, needsPin: false }).then(() => __w.click('c-header .home'))", ".home-page .apps"),
        s("PhoneMail", "__w.click('.home-page .app', 'Mail')", ".mail .msg"),
        s("PhoneMessage", "__w.click('.mail .msg')", ".mail.reading .reader-in"),
        s("PhoneBack", "__w.click('c-header .home')", ".mail:not(.reading) .msg"),
        s("PhoneFiles", "__w.click('c-header .home'); setTimeout(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Files'), 300); }, 300)", ".ftable .frow"),
        s("PhoneSettings", "__w.menu('Settings')", "c-tabs"),
        s("PhoneLocked", "__w.menu('Lock')", ".locked c-button"),
        s("PhoneUnlocked", "__w.click('.locked c-button button')", ".home-page .apps"),
    ]
}

fn shot(name: &str) {
    if let Ok(cmd) = std::env::var("WALK_SHOT") {
        let _ = std::process::Command::new("sh").arg("-c").arg(format!("{cmd} {name}")).status();
    }
}

/// After the window is set up: the steps, then the page's report
pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    let _ = APP.set(app.clone());
    std::thread::spawn(move || {
        let start = std::time::Instant::now();
        while !LOADED.load(Ordering::SeqCst) {
            if start.elapsed() > Duration::from_secs(60) {
                eprintln!("walk: the page never called status (a script did not load)");
                std::process::exit(1);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(1));
        let Some(w) = app.get_webview_window("main") else {
            eprintln!("walk: no main window");
            std::process::exit(1);
        };
        // what goes wrong in the page is kept for the report
        let _ = w.eval(format!(
            "window.__errors = []; window.__steps = [];\
             window.addEventListener('error', (e) => window.__errors.push('error: ' + e.message + ' at ' + e.filename + ':' + e.lineno));\
             window.addEventListener('unhandledrejection', (e) => window.__errors.push('rejected: ' + String(e.reason)));\
             document.addEventListener('securitypolicyviolation', (e) => window.__errors.push('content policy: ' + e.violatedDirective + ' ' + e.blockedURI));\
             for (const k of ['error', 'warn']) {{ const f = console[k]; console[k] = (...a) => {{ window.__errors.push('console.' + k + ': ' + a.join(' ')); f.apply(console, a); }}; }}\
             {HELPERS}"
        ));
        let _ = w.set_size(tauri::LogicalSize::new(1280.0, 800.0));
        std::thread::sleep(Duration::from_millis(800));
        let walk = |steps: Vec<Step>| {
            for st in steps {
                if !st.act.is_empty() {
                    let _ = w.eval(st.act);
                }
                std::thread::sleep(Duration::from_millis(1400));
                // a selector that must match, or after "=" an expression that must hold
                let check = match st.expect.strip_prefix('=') {
                    Some(js) => js.to_string(),
                    None => format!("document.querySelector({:?})", st.expect),
                };
                let _ = w.eval(format!("window.__steps.push([{:?}, Boolean({check})]);", st.name));
                eprintln!("walk: {}", st.name);
                shot(st.name);
            }
        };
        walk(desktop());
        let _ = w.set_size(tauri::LogicalSize::new(390.0, 844.0));
        std::thread::sleep(Duration::from_millis(800));
        walk(phone());
        let _ = w.eval(
            "document.fonts.ready.then(() => {\
               if (!document.fonts.check(\"15px 'Public Sans'\")) window.__errors.push('Public Sans did not load');\
               if (!document.fonts.check(\"16px 'IBM Plex Mono'\")) window.__errors.push('IBM Plex Mono did not load');\
               window.__TAURI__.core.invoke('set_setting', { name: 'walk', value: { steps: window.__steps, errors: window.__errors } });\
             });",
        );
    });
}

fn verdict(value: &Value) {
    let mut bad = Vec::new();
    let steps = value["steps"].as_array().cloned().unwrap_or_default();
    if steps.len() != desktop().len() + phone().len() {
        bad.push(format!("{} of {} steps reported", steps.len(), desktop().len() + phone().len()));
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
        std::process::exit(0);
    }
    for b in &bad {
        eprintln!("walk: {b}");
    }
    std::process::exit(1);
}

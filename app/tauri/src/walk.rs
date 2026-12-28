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
pub(crate) use files::{files_apps, held_by_a_sync, of_a_space};
use git::{GIT_ERROR, walk_git};
pub(crate) use mail::entry;
use movies::far_seeks;
#[cfg(not(target_os = "android"))]
use movies::{player_part, walk_player};
use photos::{LAST_EDIT, walk_pictures};
pub(crate) use photos::{photo, video};
#[cfg(not(target_os = "android"))]
use photos::EDITOR;
#[cfg(target_os = "linux")]
use photos::PINCHES;
use shell::text_export;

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
fn adding(state: &str) -> Value {
    let shows = state == "waiting";
    let asks = !shows && state != "expired";
    json!({ "adding": {
        "state": state,
        "code": if shows { SHORT } else { "" },
        "qr": if shows { commonty_app_device::signin::qr(&format!("{}{SHORT}", commonty_app_core::commands::ADD_LINK)) } else { Vec::new() },
        "name": if asks { "Pixel 9" } else { "" },
        "kind": if asks { "phone" } else { "" },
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
        "account": (w.set_up && w.unlocked && !w.no_account).then(|| json!({ "username": "david", "ways": ways(&w), "reminder": false, "admin": true, "removals": [], "vouched": true, "deviceChangesLeft": 10 })),
        "holding": w.holding.as_ref().map(|n| json!({ "name": n, "until": now() + 1800 })),
        "joining": w.joining.then(|| joining(&w)),
        "username": w.set_up.then_some("david"),
        "mailDomain": "commonty.org",
        "updateReady": w.update_ready.then_some("0.2"),
        "offline": w.offline && w.unlocked,
        "clockWrong": w.clock_wrong && w.unlocked,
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
    commonty_app_core::apps::BUILT.to_vec()
}

/// Home's apps by name, in the catalog's order (apps.js): every one, always,
/// but those the person turned off in Settings, Apps. The steps that look at
/// Home hold to these names (window.__home), so an app the build or Home
/// leaves out is a walk that fails
pub(crate) const HOME: [&str; 12] = ["Mail", "Files", "Photos", "Movies", "Music", "Pages", "Git", "Projects", "AI", "Games", "Computers", "Passwords"];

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
pub(crate) fn empty() -> bool { world().empty }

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
    PARTS.iter().any(|(_, part)| (part.on_device)(command, what))
}

pub(crate) fn answer(command: &str, args: &Value) -> Result<Value, String> {
    let slow = world().net_slow_ms;
    // what the app answers from the device alone is not slowed
    if slow > 0 && !from_device(command, args) {
        std::thread::sleep(Duration::from_millis(slow));
    }
    PARTS.iter().map(|(_, part)| (part.answers)(command, args)).find(|said| !matches!(said, Err(e) if e == NOT_MINE))
        .unwrap_or_else(|| Err(format!("no command {command}")))
}

fn status() -> Value {
    LOADED.store(true, Ordering::SeqCst);
    status_now()
}

/// Whether the walk's app is unlocked
pub(crate) fn unlocked() -> bool {
    world().unlocked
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
        w.compared = value["compared"].as_bool().unwrap_or(w.compared);
        for (_, part) in PARTS {
            if let Some(said) = (part.set)(&value)? {
                return Ok(said);
            }
        }
        if let Some(ms) = value["gitSlow"].as_u64() {
            w.git_slow_ms = ms;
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
  world(v) { return window.__TAURI__.core.invoke('set_setting', { name: 'walk-world', value: v }); },\
  import(path) { return import(new URL(path, location.href).href); },\
  kept(name) { window.__kept = null; const poll = setInterval(async () => { if (![...document.querySelectorAll('.c-toast .words')].some((t) => t.textContent === 'Saved ' + name)) return;\
      clearInterval(poll); window.__kept = await window.__TAURI__.core.invoke('passwords', { action: { do: 'walk_saved' } }); }, 100); },\
  menu(item) { this.click('c-header .me'); this.click('c-header [role=menuitem]', item); },\
  popped(title) { return document.querySelector('.c-veil .c-popup h2')?.textContent === title; },\
};";

/// What a section gives the walk: its file here (walk/<section>.rs), found
/// from the folder (build.rs), so that nothing lists the sections. Its steps
/// with their places in the walk, its helpers on the page (`__w`), its answers
/// to the page's commands (`NOT_MINE` where a command is not its own), those
/// the real app answers from the device alone, and what a step sets of its
/// world (`__w.world({...})`)
struct Part {
    desktop: Places,
    phone: Places,
    helpers: &'static [&'static str],
    answers: fn(&str, &Value) -> Result<Value, String>,
    on_device: fn(&str, &str) -> bool,
    set: fn(&Value) -> Result<Option<Value>, String>,
}
/// Steps come in the order of their places; between two there is always room
type Places = &'static [(u32, fn() -> Vec<Step>)];

impl Part {
    const NONE: Part = Part { desktop: &[], phone: &[], helpers: &[], answers: |_, _| Err(NOT_MINE.into()), on_device: |_, _| false, set: |_| Ok(None) };
}
const NOT_MINE: &str = "no command of this section";

include!(concat!(env!("OUT_DIR"), "/walk_parts.rs"));

/// Every section's steps in the walk's order
fn placed(of: fn(&Part) -> Places) -> Vec<(&'static str, Vec<Step>)> {
    let mut all: Vec<_> = PARTS.iter().flat_map(|(name, part)| of(part).iter().map(move |(at, steps)| (*at, *name, *steps))).collect();
    all.sort_by_key(|(at, name, _)| (*at, *name));
    all.into_iter().map(|(_, name, steps)| (name, steps())).collect()
}

// as the phone itself walks them: without the organisations, which only the
// computer's walk has
#[cfg(any(target_os = "android", test))]
fn without_orgs(of: fn(&Part) -> Places) -> Vec<Step> {
    placed(of).into_iter().filter(|(section, _)| *section != "org").flat_map(|(_, steps)| steps).collect()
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
    // from the invite to Home the screens and their steps are the computer's
    steps.extend(without_orgs(|p| p.desktop).into_iter().skip_while(|st| st.name != "PickName").take_while(|st| st.name != "Mail"));
    steps.extend(without_orgs(|p| p.phone));
    steps.push(s("PhoneAddDevice", "__w.world({ camera: true, compared: false }).then(() => { __w.menu('Settings'); setTimeout(() => { __w.click('c-sidenav button', 'Account'); setTimeout(() => __w.click('c-button button', 'Add a device'), 300); }, 600); })", ".adding canvas"));
    // the other direction, from that screen: the phone reads a new device's code
    steps.push(s("ScanCode", "__w.click('.flow c-button button', 'Scan its code')", "=document.querySelector('.adding c-notice')?.textContent.includes('is asking')"));
    steps
}

#[cfg(not(target_os = "android"))]
fn desktop_all() -> Vec<Step> {
    player_part(in_sections(placed(|p| p.desktop)), &walk_player())
}

#[cfg(not(target_os = "android"))]
fn phone_all() -> Vec<Step> {
    player_part(in_sections(placed(|p| p.phone)), &walk_player())
}

/// What a section's steps find left by another's: walked with it, in the
/// walk's order. The organisations' steps start from Settings (the phone's
/// from its side list) and expect Home as Settings' steps arranged it
const NEEDS: &[(&str, &str)] = &[("org", "settings")];

/// The walk's sections (docs/design/ci.md, The walk in sections): a short
/// shell (signing up, Home, locking) and one section a service, each a file
/// of walk/. `WALK_SECTIONS=photos,git` walks the shell and those sections,
/// with the sections they need, in the walk's order; unset, the whole walk
// what WALK_SECTIONS asks for, with what they need; None for all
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
fn in_sections(parts: Vec<(&'static str, Vec<Step>)>) -> Vec<Step> {
    let chosen = chosen();
    parts
        .into_iter()
        .filter(|(section, _)| chosen.as_ref().is_none_or(|c| c.contains(section)))
        .flat_map(|(_, steps)| steps)
        .collect()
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
        let of_sections: String = PARTS.iter().flat_map(|(_, part)| part.helpers.iter().copied()).collect();
        let _ = w.eval(format!(
            "window.__errors = []; window.__steps = []; window.__rtt = {rtt};\
             window.addEventListener('error', (e) => window.__errors.push('error: ' + e.message + ' at ' + e.filename + ':' + e.lineno));\
             window.addEventListener('unhandledrejection', (e) => window.__errors.push('rejected: ' + String(e.reason)));\
             document.addEventListener('securitypolicyviolation', (e) => window.__errors.push('content policy: ' + e.violatedDirective + ' ' + e.blockedURI));\
             for (const k of ['error', 'warn']) {{ const f = console[k]; console[k] = (...a) => {{ window.__errors.push('console.' + k + ': ' + a.join(' ')); f.apply(console, a); }}; }}\
             window.__home = {home:?};\
             {HELPERS}{of_sections}{LOOK}{LAYOUT}", home = HOME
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

#[cfg(all(test, not(target_os = "android")))]
mod sections {
    /// A way in that the computer's walk takes and the phone's does not would
    /// go unseen on the phone
    #[test]
    fn the_phone_takes_every_way_in_the_computer_does() {
        let phone: Vec<&str> = android().iter().map(|s| s.name).collect();
        for st in super::without_orgs(|p| p.desktop).into_iter().take_while(|st| st.name != "Mail") {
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
        let listed = commonty_app_core::apps::BUILT.iter().copied().collect();
        assert_eq!(walked, listed);
    }

    #[test]
    fn no_step_uses_the_names_the_walk_keeps() {
        let own = ["__before", "__check", "__heldBefore", "__look", "__shortDue", "__unwrapped"];
        let names = |js: &'static str| js.split(|c: char| !(c.is_alphanumeric() || c == '_'));
        for st in placed(|p| p.desktop).iter().chain(&placed(|p| p.phone)).flat_map(|(_, steps)| steps) {
            for n in names(st.act).chain(names(st.expect)) {
                assert!(!own.contains(&n), "{} uses {n}, the walk's own", st.name);
            }
        }
    }

    // every section has steps, each step is in one section, and the sections
    // together are the whole walk
    #[test]
    fn the_sections_split_the_whole_walk() {
        let (desktop, phone) = (placed(|p| p.desktop), placed(|p| p.phone));
        for walk in [&desktop, &phone] {
            assert_eq!(walk[0].0, "shell", "a walk starts in the shell");
            assert!(walk.iter().all(|(s, steps)| !steps.is_empty() && SECTIONS.contains(s)));
            let names: Vec<_> = walk.iter().flat_map(|(_, steps)| steps.iter().map(|st| st.name)).collect();
            let once: std::collections::BTreeSet<_> = names.iter().collect();
            assert_eq!(once.len(), names.len(), "two steps of one name");
        }
        // two parts in one place would be walked in the order of their names
        for of in [|p: &Part| p.desktop, |p: &Part| p.phone] {
            let mut at: Vec<u32> = PARTS.iter().flat_map(|(_, p)| of(p).iter().map(|(at, _)| *at)).collect();
            let all = at.len();
            at.sort_unstable();
            at.dedup();
            assert_eq!(at.len(), all, "two parts have one place");
        }
        for (s, n) in NEEDS {
            assert!(SECTIONS.contains(s) && SECTIONS.contains(n), "{s} needs {n}");
        }
        for s in SECTIONS {
            assert!(desktop.iter().chain(&phone).any(|(name, _)| name == s), "{s} has no steps");
        }
        let whole = || placed(|p| p.desktop).into_iter().flat_map(|(_, steps)| steps).collect::<Vec<_>>();
        let desktop = whole();
        // the player's window and the other one together too
        let names = |steps: Vec<Step>| steps.iter().map(|st| st.name).collect::<Vec<_>>();
        let (apart, only) = (names(player_part(whole(), "apart")), names(player_part(whole(), "only")));
        for st in &desktop {
            assert!(apart.contains(&st.name) != only.contains(&st.name) || !st.name.starts_with("Player"), "{} is walked in one of the two", st.name);
            assert!(apart.contains(&st.name) || only.contains(&st.name), "{} is walked", st.name);
        }
        assert!(only.contains(&"Movies") && only.last().is_some_and(|n| n.starts_with("Player")));
        assert_eq!(names(player_part(whole(), "")).len(), desktop.len());
        assert!(player_part(super::without_orgs(|p| p.phone), "only").is_empty() && !super::without_orgs(|p| p.phone).iter().any(|st| st.name.starts_with("Player")));
        // unset, nothing is left out
        assert!(std::env::var("WALK_PLAYER").is_err());
        assert!(std::env::var("WALK_SECTIONS").is_err());
        assert_eq!(desktop_all().len(), desktop.len());
        assert_eq!(phone_all().len(), phone.iter().map(|(_, steps)| steps.len()).sum::<usize>());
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

//! `--live-check=<signup|seed|reset|check>`: the test account (docs/internal/
//! test-account.md) driven in the real window against the real fleet, under
//! Xvfb only and in the account's own folders (headless.rs: COMMONTY_LIVE_HOME,
//! never the person's). The secrets come from files in COMMONTY_LIVE_SECRETS
//! (`pin`, `invite-code`; sign-up writes `recovery-key` and `password`, each
//! mode 600) and are never printed. The library is the folder make.sh builds
//! (COMMONTY_LIVE_LIBRARY). Each check prints one line, PASS or FAIL with what
//! it measured, and the run ends 0 only when every check passed; the lines
//! also go to COMMONTY_LIVE_REPORT as JSON when it is set.
//!
//! - signup: the app's own sign-up with the declared account's code: the
//!   username, the recovery key shown and typed back, the PIN; then a
//!   password as a second way in
//! - seed: what the recipe holds and the account lacks, added: the film by
//!   Movies' drop, the photos, the repository pushed with stock git through
//!   Developer settings
//! - reset: seed, then everything the recipe does not hold taken away:
//!   other titles, photos and repositories, every computer
//! - check: Movies (Play to first picture through a box, a far seek landing
//!   on its target with the film's own picture, smooth playback), Photos
//!   (scroll frame times, every picture drawn, raw files included, the map),
//!   Settings, Developer, and Computers (made, `commonty computer ssh`, Open
//!   terminal, Restart's feedback, then deleted)
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_device::device::Device;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tauri::Manager;
use zeroize::Zeroizing;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);
static MODE: OnceLock<String> = OnceLock::new();
// what the page answered, by question
static ANSWERS: (Mutex<BTreeMap<u64, Value>>, Condvar) = (Mutex::new(BTreeMap::new()), Condvar::new());
static NEXT: AtomicU64 = AtomicU64::new(1);

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

pub fn seen_status() {
    LOADED.store(true, Ordering::SeqCst);
}

pub fn start() {
    let Some(mode) = std::env::args().find_map(|a| a.strip_prefix("--live-check").map(|m| m.trim_start_matches('=').to_string())) else {
        return;
    };
    let mode = if mode.is_empty() { "check".to_string() } else { mode };
    if !["signup", "seed", "reset", "check"].contains(&mode.as_str()) {
        eprintln!("live-check: say --live-check=signup, seed, reset or check");
        std::process::exit(2);
    }
    let _ = MODE.set(mode);
    ON.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        // a seed carries a film of a gigabyte to the boxes
        std::thread::sleep(Duration::from_secs(4 * 3600));
        eprintln!("live-check: no verdict within four hours");
        crate::testexit::end(1);
    });
}

/// The device: its keys in a file store of its own, sealed with the PIN,
/// never the person's TPM or keyring
pub fn device(dir: &Path) -> Device {
    Device::with_store(dir, Box::new(commonty_app_keystore::FileStore::new(dir.join("keys"))))
}

/// The page's answers (`set_setting` named live-*): true when it was one
pub fn said(name: &str, value: &Value) -> bool {
    if !on() || name != "live-answer" {
        return false;
    }
    if let Some(id) = value["id"].as_u64() {
        ANSWERS.0.lock().unwrap_or_else(|e| e.into_inner()).insert(id, value.clone());
        ANSWERS.1.notify_all();
    }
    true
}

/// How far the picture the window shows is from the film's own frame (as
/// the walk's check, walk_movies::frame_psnr), the film being the recipe's
pub fn frame(action: &Value) -> Result<Value, String> {
    crate::walk_movies::frame_psnr_of(&film()?, action)
}

fn env_dir(name: &str) -> Result<PathBuf, String> {
    std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_dir()).ok_or_else(|| format!("set {name} to a folder"))
}

fn recipe() -> Result<Value, String> {
    let lib = env_dir("COMMONTY_LIVE_LIBRARY")?;
    let text = std::fs::read_to_string(lib.join("recipe.json")).map_err(|e| format!("the library's recipe.json: {e}"))?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn film() -> Result<PathBuf, String> {
    let r = recipe()?;
    Ok(env_dir("COMMONTY_LIVE_LIBRARY")?.join("movies").join(r["film"]["name"].as_str().ok_or("the recipe names no film")?))
}

fn secret(name: &str) -> Result<Zeroizing<String>, String> {
    let path = env_dir("COMMONTY_LIVE_SECRETS")?.join(name);
    let text = Zeroizing::new(std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?);
    Ok(Zeroizing::new(text.trim().to_string()))
}

// a new secret file, readable by this user alone; never over one kept
fn keep_secret(name: &str, value: &str) -> Result<(), String> {
    use std::io::Write;
    let path = env_dir("COMMONTY_LIVE_SECRETS")?.join(name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts.open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    writeln!(f, "{value}").map_err(|e| e.to_string())
}

struct Check {
    name: String,
    ok: bool,
    note: String,
}

struct T {
    app: tauri::AppHandle,
    path: std::ffi::OsString,
    checks: Mutex<Vec<Check>>,
    pin: Zeroizing<String>,
}

impl T {
    fn device(&self) -> tauri::State<'_, Device> {
        self.app.state::<Device>()
    }

    fn eval(&self, js: &str) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.eval(js);
        }
    }

    // a value from the page: `expr` is awaited there; an error is Err
    fn page(&self, expr: &str, secs: u64) -> Result<Value, String> {
        let id = NEXT.fetch_add(1, Ordering::SeqCst);
        self.eval(&format!(
            "(async () => {{ let r; try {{ r = {{ id: {id}, ok: true, v: await (async () => ({expr}))() }}; }} catch (e) {{ r = {{ id: {id}, ok: false, v: String(e) }}; }}\
               window.__TAURI__.core.invoke('set_setting', {{ name: 'live-answer', value: r }}); }})();"
        ));
        let until = Instant::now() + Duration::from_secs(secs);
        let mut got = ANSWERS.0.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = got.remove(&id) {
                return if v["ok"] == true { Ok(v["v"].clone()) } else { Err(v["v"].as_str().unwrap_or("the page threw").to_string()) };
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(format!("the page did not answer within {secs} s"));
            }
            got = ANSWERS.1.wait_timeout(got, left).map(|(g, _)| g).unwrap_or_else(|e| e.into_inner().0);
        }
    }

    // until `cond` holds in the page (checked every 0.3 s), or `secs` pass
    fn until(&self, cond: &str, secs: u64) -> bool {
        let t = Instant::now();
        loop {
            if self.page(&format!("Boolean({cond})"), 30).is_ok_and(|v| v == true) {
                return true;
            }
            if t.elapsed() > Duration::from_secs(secs) {
                return false;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
    }

    fn click(&self, sel: &str, text: &str) -> bool {
        self.page(
            &format!(
                "(() => {{ const all = [...document.querySelectorAll({sel:?})]; const e = {text:?} ? all.find((x) => x.textContent.trim() === {text:?}) || all.find((x) => x.textContent.includes({text:?})) : all[0];\
                   if (!e) return false; e.click(); return true; }})()"
            ),
            30,
        )
        .is_ok_and(|v| v == true)
    }

    fn typed(&self, sel: &str, value: &str) -> bool {
        self.page(
            &format!("(() => {{ const e = document.querySelector({sel:?}); if (!e) return false; e.value = {value:?}; e.dispatchEvent(new Event('input', {{ bubbles: true }})); return true; }})()"),
            30,
        )
        .is_ok_and(|v| v == true)
    }

    fn say(&self, name: &str, ok: bool, note: impl Into<String>) {
        let note = note.into();
        println!("live-check: {} {name}{}{note}", if ok { "PASS" } else { "FAIL" }, if note.is_empty() { "" } else { ": " });
        self.checks.lock().unwrap_or_else(|e| e.into_inner()).push(Check { name: name.into(), ok, note });
    }

    // a step every later one needs: its failure ends the run
    fn must(&self, name: &str, ok: bool, note: impl Into<String>) {
        self.say(name, ok, note);
        if !ok {
            self.finish();
        }
    }

    fn finish(&self) -> ! {
        let checks = self.checks.lock().unwrap_or_else(|e| e.into_inner());
        let failed = checks.iter().filter(|c| !c.ok).count();
        println!("live-check: {} of {} checks passed", checks.len() - failed, checks.len());
        if let Some(to) = std::env::var_os("COMMONTY_LIVE_REPORT") {
            let report = json!({ "mode": MODE.get(), "checks": checks.iter().map(|c| json!({ "name": c.name, "ok": c.ok, "note": c.note })).collect::<Vec<_>>() });
            let _ = std::fs::write(to, serde_json::to_vec_pretty(&report).unwrap_or_default());
        }
        crate::testexit::end(if failed == 0 { 0 } else { 1 });
    }

    // the question a program of the run's own put, answered Allow in the window
    fn allow_questions(&self, secs: u64, done: &AtomicBool) -> usize {
        let t = Instant::now();
        let mut allowed = 0;
        while !done.load(Ordering::SeqCst) && t.elapsed() < Duration::from_secs(secs) {
            let st = self.app.state::<crate::agent::Agent>().state(&self.app);
            if let Some(words) = st["question"]["words"].as_str() {
                if self.click("#agent-ask button", "Allow") {
                    allowed += 1;
                    eprintln!("live-check: allowed \"{words}\"");
                    std::thread::sleep(Duration::from_millis(800));
                }
            }
            std::thread::sleep(Duration::from_millis(200));
        }
        allowed
    }

    // a program of the run's own, on PATH with the agent's commands; while
    // it runs, its questions are allowed
    fn program(&self, what: &str, cmd: &mut Command, secs: u64) -> Result<String, String> {
        cmd.env("PATH", &self.path).env("GIT_TERMINAL_PROMPT", "0").stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let child = cmd.spawn().map_err(|e| format!("{what}: {e}"))?;
        let done = AtomicBool::new(false);
        let out = std::thread::scope(|s| {
            s.spawn(|| self.allow_questions(secs, &done));
            let out = child.wait_with_output();
            done.store(true, Ordering::SeqCst);
            out
        })
        .map_err(|e| format!("{what}: {e}"))?;
        let text = String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
        if out.status.success() { Ok(text) } else { Err(format!("{what} ({}): {}", out.status, text.trim())) }
    }

    // what the page says went wrong, if it says anything
    fn notice(&self) -> String {
        self.page("[...document.querySelectorAll('c-notice:not([hidden]), .c-toast.error:last-child:not([hidden])')].map((n) => n.textContent.trim()).filter(Boolean).join(' | ')", 10)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    fn go(&self, screen: &str) {
        self.eval(&format!("import('./app.js').then((m) => m.go({screen:?}))"));
    }

    fn unlock(&self) {
        let t = Instant::now();
        self.must("page", self.until("document.querySelector('.locked c-pin#pin input, .gate')", 90), "");
        if !self.until("document.querySelector('.locked c-pin#pin input')", 5) {
            self.must("unlock", false, "no lock screen: is this folder signed in? (run signup first)");
        }
        self.typed(".locked c-pin#pin input", &self.pin);
        self.click(".locked c-button button", "");
        let home = self.until("document.querySelector('.home-page .apps')", 120);
        self.must("unlock", home && self.device().session().is_some(), format!("{} ms to Home", t.elapsed().as_millis()));
    }

    // Developer settings on (the PIN asked again), the commands on PATH
    fn developer_on(&self) {
        let bin = commonty_agent::install::bin_dir().unwrap_or_default();
        if !self.device().settings().developer {
            self.eval("document.getElementById('header').dispatchEvent(new CustomEvent('settings'));");
            self.until("document.querySelector('c-sidenav')", 20);
            self.click("c-sidenav button", "Developer settings");
            self.until("document.querySelector('.tab.developer c-toggle button')", 20);
            self.click(".tab.developer c-toggle button", "");
            self.until("document.querySelector('#again input')", 20);
            self.typed("#again input", &self.pin);
            self.click(".flow c-button button", "Turn on");
        }
        let t = Instant::now();
        while !(self.device().settings().developer && bin.join("commonty").is_file()) && t.elapsed() < Duration::from_secs(60) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let shown = self.until("document.querySelector('.tab.developer') || true", 5);
        self.say("developer", self.device().settings().developer && bin.join("commonty").is_file() && shown, "Developer settings on, the commonty command on PATH");
    }
}

pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    std::thread::spawn(move || {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let bin = commonty_agent::install::bin_dir().unwrap_or_else(|_| home.join(".local/bin"));
        let mut paths = vec![bin, home.join("live-bin")];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let path = std::env::join_paths(paths).unwrap_or_default();
        let pin = match secret("pin") {
            Ok(p) if p.len() == commonty_app_device::devkey::PIN_LENGTH && p.bytes().all(|b| b.is_ascii_digit()) => p,
            Ok(_) => { eprintln!("live-check: the pin file does not hold a {}-digit PIN", commonty_app_device::devkey::PIN_LENGTH); crate::testexit::end(2) }
            Err(e) => { eprintln!("live-check: {e}"); crate::testexit::end(2) }
        };
        let t = T { app, path, checks: Mutex::new(Vec::new()), pin };
        let start = Instant::now();
        while !LOADED.load(Ordering::SeqCst) {
            if start.elapsed() > Duration::from_secs(90) {
                t.must("page", false, "the page never asked for its status");
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(1));
        if let Some(w) = t.app.get_webview_window("main") {
            let _ = w.set_size(tauri::LogicalSize::new(1280.0, 800.0));
        }
        match MODE.get().map(String::as_str) {
            Some("signup") => signup(&t),
            Some("seed") => {
                t.unlock();
                seed(&t);
            }
            Some("reset") => {
                t.unlock();
                seed(&t);
                trim(&t);
            }
            _ => {
                t.unlock();
                check(&t);
            }
        }
        t.finish();
    });
}

fn signup(t: &T) {
    let name = std::env::var("COMMONTY_LIVE_USERNAME").unwrap_or_else(|_| "test-account".into());
    let code = secret("invite-code").unwrap_or_else(|e| { t.must("signup", false, e); unreachable!() });
    t.must("page", t.until("document.querySelector('.gate')", 90), "");
    t.click(".gate .out .link", "Join with an invite");
    t.must("join", t.until("document.querySelector('#invite input')", 20), "the invite's field");
    t.typed("#invite input", &code);
    t.click(".gate c-button button", "");
    t.must("name", t.until("document.querySelector('#new-name input')", 60), "the code taken");
    t.typed("#new-name input", &name);
    t.click(".gate c-button button", "");
    let shown = t.until("document.querySelector('c-codebox')?.value || document.querySelector('c-codebox')?.getAttribute('value')", 60);
    t.must("recovery key shown", shown, if shown { format!("{name} held") } else { format!("the page says: {}", t.notice()) });
    let key = Zeroizing::new(
        t.page("document.querySelector('c-codebox').value || document.querySelector('c-codebox').getAttribute('value')", 30)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default(),
    );
    if let Err(e) = keep_secret("recovery-key", &key) {
        t.must("recovery key kept", false, e);
    }
    t.say("recovery key kept", true, "in the secrets folder, mode 600");
    t.click(".gate c-button button", "I've saved it");
    t.must("recovery check", t.until("document.querySelector('c-field[id^=group-]')", 30), "");
    let asked: Vec<usize> = t
        .page("[...document.querySelectorAll('c-field[id^=group-]')].map((f) => Number(f.id.slice(6)))", 30)
        .ok()
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default();
    let groups: Vec<&str> = key.split(|c: char| c.is_whitespace() || c == '-').filter(|g| !g.is_empty()).collect();
    for g in &asked {
        t.typed(&format!("#group-{g} input"), groups.get(g.wrapping_sub(1)).copied().unwrap_or_default());
    }
    t.typed("#create-pin input", &t.pin);
    t.click(".gate c-button button", "Create account");
    let home = t.until("document.querySelector('.home-page .apps')", 180);
    let note = if home { format!("{name}, groups {asked:?} typed back") } else { format!("the page says: {}", t.notice()) };
    t.must("signed up", home && t.device().session().is_some(), note);
    // a password, the second way in besides the recovery key
    let password: String = {
        const A: &[u8] = b"abcdefghijkmnpqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789";
        let mut b = [0u8; 28];
        let _ = getrandom::getrandom(&mut b);
        b.iter().map(|x| A[*x as usize % A.len()] as char).collect()
    };
    let set = t.device().manage(&commonty_app_core::commands::Manage::SetPassword { password: Zeroizing::new(password.clone()), pin: Some(t.pin.clone()) });
    match set.map_err(|e| e.to_string()).and_then(|_| keep_secret("password", &password)) {
        Ok(()) => t.say("password", true, "set, kept in the secrets folder"),
        Err(e) => t.say("password", false, e),
    }
}

// the library's photo files, as the recipe made them
fn library_photos() -> Result<Vec<PathBuf>, String> {
    let dir = env_dir("COMMONTY_LIVE_LIBRARY")?.join("photos");
    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))?.flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
    files.sort();
    Ok(files)
}

// every photo of the timeline, by id
fn photo_ids(d: &Device) -> Result<Vec<String>, String> {
    let months = d.photos(&json!({ "do": "summary", "view": "timeline" }))?;
    let mut ids = Vec::new();
    for m in months.as_array().into_iter().flatten() {
        let got = d.photos(&json!({ "do": "month", "view": "timeline", "month": m["month"] }))?;
        ids.extend(got.as_array().into_iter().flatten().filter_map(|e| e["id"].as_str().map(str::to_string)));
    }
    Ok(ids)
}

// the recipe's photos on the account: each added (one already there is
// found again by its bytes); their ids
fn seed_photos(t: &T) -> Result<Vec<String>, String> {
    let files = library_photos()?;
    let before = photo_ids(&t.device())?.len();
    let mut ids = Vec::new();
    for batch in files.chunks(16) {
        let ups = batch
            .iter()
            .map(|p| {
                let bytes = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
                Ok((p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(), bytes, 0))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let added = t.device().photos_add(ups)?;
        for a in added.as_array().into_iter().flatten() {
            match a["id"].as_str() {
                Some(id) => ids.push(id.to_string()),
                None => return Err(format!("a photo was not added: {}", a["error"])),
            }
        }
    }
    let after = photo_ids(&t.device())?.len();
    t.say("photos seeded", ids.len() == files.len(), format!("{} files, {} photos before, {after} after", files.len(), before));
    Ok(ids)
}

// files are dropped on a window on computers only; the live check runs under Xvfb
#[cfg(target_os = "android")]
fn seed_film(_: &T) -> Result<(), String> {
    Err("Movies takes dropped files on computers only".into())
}

// the film, by Movies' own drop and Add, unless a title of its name is there
#[cfg(not(target_os = "android"))]
fn seed_film(t: &T) -> Result<(), String> {
    let film = film()?;
    t.go("movies");
    t.must("movies", t.until("document.querySelector('.mv-head')", 60), "");
    let has = t.until("[...document.querySelectorAll('.mv-card .t')].some((c) => c.textContent === 'Sintel')", 15);
    if has {
        t.say("film seeded", true, "Sintel is in Movies already");
        return Ok(());
    }
    commonty_app_movies::movies::dropped(&t.app.state::<Device>(), vec![film]);
    t.eval("window.dispatchEvent(new CustomEvent('commonty-drop', { detail: 'dropped' }))");
    if !t.until("[...document.querySelectorAll('.mv-pop .c-popup-foot button')].some((b) => b.textContent.startsWith('Add'))", 120) {
        return Err("Movies did not offer to add the dropped film".into());
    }
    t.page("[...document.querySelectorAll('.mv-pop .c-popup-foot button')].find((b) => b.textContent.startsWith('Add')).click()", 30)?;
    let began = Instant::now();
    let done = t.until("!document.querySelector('.mv-shelf.adding') && [...document.querySelectorAll('.mv-card .t')].some((c) => c.textContent === 'Sintel')", 3 * 3600);
    t.say("film seeded", done, format!("added in {} s", began.elapsed().as_secs()));
    Ok(())
}

// the recipe's repository, pushed with stock git through Developer settings
fn seed_repo(t: &T) -> Result<(), String> {
    let r = recipe()?;
    let repo = r["git"]["repo"].as_str().ok_or("the recipe names no repository")?.to_string();
    let src = env_dir("COMMONTY_LIVE_LIBRARY")?.join("git").join(&repo);
    let d = t.device();
    let listed = d.git(commonty_app_git::git::action(json!({ "do": "repos" }))?)?;
    let has = listed.to_string().contains(&format!("\"{repo}\""));
    if !has {
        d.git(commonty_app_git::git::action(json!({ "do": "create", "repo": repo, "description": "The test account's repository" }))?)?;
    }
    let username = d.status().username.unwrap_or_else(|| "test-account".into());
    let remote = format!("commonty://{username}/{repo}");
    let pushed = t.program("git push", Command::new("git").arg("-C").arg(&src).args(["push", "--force", "--quiet", &remote, "main"]), 600);
    t.say("repository seeded", pushed.is_ok(), match &pushed { Ok(_) => format!("{repo} pushed"), Err(e) => e.clone() });
    Ok(())
}

fn seed(t: &T) {
    t.developer_on();
    if let Err(e) = seed_film(t) {
        t.say("film seeded", false, e);
    }
    let ids = seed_photos(t).unwrap_or_else(|e| {
        t.say("photos seeded", false, e);
        Vec::new()
    });
    let _ = KEEP.set(ids);
    if let Err(e) = seed_repo(t) {
        t.say("repository seeded", false, e);
    }
}

static KEEP: OnceLock<Vec<String>> = OnceLock::new();

// everything the recipe does not hold, taken away
fn trim(t: &T) {
    let d = t.device();
    // photos: the recipe's ids stay
    if let Some(keep) = KEEP.get().filter(|k| !k.is_empty()) {
        let extra: Vec<String> = photo_ids(&d).unwrap_or_default().into_iter().filter(|i| !keep.contains(i)).collect();
        let mut ok = true;
        for id in &extra {
            ok &= d.photos(&json!({ "do": "trash", "id": id })).is_ok();
        }
        ok &= d.photos(&json!({ "do": "emptyTrash" })).is_ok();
        t.say("photos reset", ok, format!("{} not in the recipe taken away", extra.len()));
    }
    // movies: only the film
    match d.movies(&json!({ "do": "open" })) {
        Ok(home) => {
            let mut gone = 0;
            let mut seen = std::collections::BTreeSet::new();
            let mut walk = vec![home];
            while let Some(v) = walk.pop() {
                match v {
                    Value::Object(m) => {
                        if let (Some(id), Some(name)) = (m.get("id").and_then(Value::as_str), m.get("name").and_then(Value::as_str)) {
                            if m.contains_key("kind") && name != "Sintel" && seen.insert(id.to_string()) && d.movies(&json!({ "do": "trash", "id": id })).is_ok() {
                                gone += 1;
                            }
                        }
                        walk.extend(m.into_iter().map(|(_, x)| x));
                    }
                    Value::Array(a) => walk.extend(a),
                    _ => {}
                }
            }
            t.say("movies reset", true, format!("{gone} other titles taken away"));
        }
        Err(e) => t.say("movies reset", false, e),
    }
    // repositories: only the recipe's
    let repo = recipe().ok().and_then(|r| r["git"]["repo"].as_str().map(str::to_string)).unwrap_or_default();
    match d.git(commonty_app_git::git::action(json!({ "do": "repos" })).unwrap_or(commonty_app_git::git::action(json!({ "do": "repos" })).expect("repos"))) {
        Ok(list) => {
            let names: Vec<String> = list.as_array().into_iter().flatten().filter_map(|r| r["name"].as_str().map(str::to_string)).filter(|n| *n != repo).collect();
            let ok = names.iter().all(|n| commonty_app_git::git::action(json!({ "do": "delete", "repo": n })).and_then(|a| d.git(a)).is_ok());
            t.say("repositories reset", ok, format!("{} others deleted", names.len()));
        }
        Err(e) => t.say("repositories reset", false, e),
    }
    // computers: none left running or kept
    t.say("computers reset", delete_computers(&d).is_ok(), "every computer deleted and purged");
}

fn computers(d: &Device) -> Vec<Value> {
    d.computers(&json!({ "do": "list" })).ok().and_then(|v| v["computers"].as_array().cloned()).unwrap_or_default()
}

fn delete_computers(d: &Device) -> Result<(), String> {
    for c in computers(d) {
        let id = c["id"].as_str().unwrap_or_default();
        let _ = d.computers(&json!({ "do": "delete", "id": id }));
        d.computers(&json!({ "do": "purge", "id": id }))?;
    }
    Ok(())
}

fn check(t: &T) {
    check_movies(t);
    check_photos(t);
    t.eval("document.getElementById('header').dispatchEvent(new CustomEvent('settings'));");
    let settings = t.until("document.querySelector('c-sidenav [aria-selected=true]')?.textContent === 'Account'", 30);
    let test = t.until("document.querySelector('.settings')", 5);
    t.say("settings", settings && test, "Settings opens on Account");
    t.developer_on();
    check_computers(t);
}

const MOVIE_HOOKS: &str = "window.__mv = { p: () => document.querySelector('.mv-player'), v: () => document.querySelector('.mv-player video'), b: (l) => document.querySelector(`.mv-player [aria-label=\"${l}\"]`) }";

fn check_movies(t: &T) {
    t.go("movies");
    if !t.until("[...document.querySelectorAll('.mv-card .t')].some((c) => c.textContent === 'Sintel')", 90) {
        t.say("movies play", false, "Sintel is not in Movies (run reset)");
        return;
    }
    t.eval(MOVIE_HOOKS);
    t.page("[...document.querySelectorAll('.mv-card')].find((c) => c.querySelector('.t')?.textContent === 'Sintel').click()", 30).ok();
    t.until("[...document.querySelectorAll('.mv-t-actions button')].some((b) => b.textContent === 'Play' || b.textContent.startsWith('Resume') || b.textContent === 'Start over')", 30);
    // Play to the first picture, nothing heard
    t.page("(() => { window.__movies.play = -1; window.__mvClick = performance.now(); const b = [...document.querySelectorAll('.mv-t-actions button')]; (b.find((x) => x.textContent === 'Start over') || b.find((x) => x.textContent === 'Play' || x.textContent.startsWith('Resume'))).click(); const mute = () => { const v = __mv.v(); if (v) v.muted = true; else setTimeout(mute, 20); }; mute(); return true; })()", 30).ok();
    let playing = t.until("window.__movies.play >= 0 && __mv.v()?.currentTime > 2 && !__mv.v().paused && __mv.v().videoWidth > 0", 120);
    let ms = t.page("Math.round(window.__movies.play)", 10).ok().and_then(|v| v.as_f64()).unwrap_or(-1.0);
    let size = t.page("`${__mv.v()?.videoWidth}x${__mv.v()?.videoHeight}`", 10).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
    t.say("movies play", playing && (0.0..5000.0).contains(&ms), format!("first picture {ms} ms after Play, {size}"));
    if !playing {
        return;
    }
    // a far seek: lands on or before its target, with the film's own picture there
    let seek = t.page(
        "(async () => { const v = __mv.v(), pause = (ms) => new Promise((r) => setTimeout(r, ms)); const to = Math.round(v.duration * 0.7); const bar = document.querySelector('.mv-player .mv-seek'); __mv.b('Pause').click(); const t0 = performance.now(); bar.value = String(to); bar.dispatchEvent(new Event('input', { bubbles: true }));\
           while ((v.seeking || v.readyState < 2 || Math.abs(v.currentTime - to) > 15) && performance.now() - t0 < 60000) await pause(50); const landed = v.currentTime, ms = Math.round(performance.now() - t0); await pause(300);\
           const w = v.videoWidth, h = v.videoHeight, cv = document.createElement('canvas'); cv.width = w; cv.height = h; const g = cv.getContext('2d'); g.drawImage(v, 0, 0, w, h); const d = g.getImageData(0, 0, w, h).data, y = new Uint8Array(w * h);\
           for (let i = 0; i < w * h; i++) y[i] = Math.round(0.299 * d[4 * i] + 0.587 * d[4 * i + 1] + 0.114 * d[4 * i + 2]); let s = ''; for (let i = 0; i < y.length; i += 8192) s += String.fromCharCode(...y.subarray(i, i + 8192));\
           const at = v.currentTime; const r = await window.__TAURI__.core.invoke('movies', { action: { space: null, do: 'liveFrame', gray: btoa(s), width: w, height: h, at } }); return { to, landed, ms, at, psnr: r.psnr, tried: r.tried }; })()",
        120,
    );
    match seek {
        Ok(s) => {
            let (to, landed, psnr) = (s["to"].as_f64().unwrap_or(0.0), s["landed"].as_f64().unwrap_or(-1.0), s["psnr"].as_f64().unwrap_or(0.0));
            t.say("movies seek", landed <= to + 0.5 && to - landed < 15.0 && psnr >= 30.0,
                format!("asked {to:.0} s, landed {landed:.2} s in {} ms, picture {psnr:.1} dB against the film", s["ms"]));
        }
        Err(e) => t.say("movies seek", false, e),
    }
    // played on for ten seconds: no wait for data, the clock keeps time
    t.page("(() => { __mv.b('Play').click(); return true; })()", 10).ok();
    std::thread::sleep(Duration::from_secs(2));
    let smooth = t.page(
        "(async () => { const v = __mv.v(), s = { at: v.currentTime, t: performance.now(), waiting: window.__mvStats?.waiting ?? 0, q: v.getVideoPlaybackQuality?.() }; await new Promise((r) => setTimeout(r, 10000));\
           const q = v.getVideoPlaybackQuality?.(); return { ran: (performance.now() - s.t) / 1000, went: v.currentTime - s.at, waits: (window.__mvStats?.waiting ?? 0) - s.waiting, frames: (q?.totalVideoFrames ?? 0) - (s.q?.totalVideoFrames ?? 0), dropped: (q?.droppedVideoFrames ?? 0) - (s.q?.droppedVideoFrames ?? 0) }; })()",
        60,
    );
    match smooth {
        Ok(s) => {
            let (ran, went, waits) = (s["ran"].as_f64().unwrap_or(0.0), s["went"].as_f64().unwrap_or(0.0), s["waits"].as_f64().unwrap_or(1.0));
            let (frames, dropped) = (s["frames"].as_f64().unwrap_or(0.0), s["dropped"].as_f64().unwrap_or(0.0));
            t.say("movies smooth", went > ran - 1.0 && waits == 0.0 && dropped <= frames * 0.05,
                format!("{went:.2} s played in {ran:.2} s, {waits} waits, {frames} frames, {dropped} dropped"));
        }
        Err(e) => t.say("movies smooth", false, e),
    }
    t.page("(() => { __mv.b('Pause')?.click(); document.querySelector('.mv-player .mv-p-top button')?.click(); return true; })()", 10).ok();
}

fn check_photos(t: &T) {
    let expected = library_photos().map(|f| f.len()).unwrap_or(0);
    t.eval("document.querySelector('c-header .home')?.click()");
    std::thread::sleep(Duration::from_millis(500));
    t.click(".home-page .app", "Photos");
    let open = t.until("document.querySelectorAll('.ph-tile :is(canvas, img)').length > 10 && window.__photos?.first >= 0", 90);
    let first = t.page("Math.round(window.__photos.first)", 10).ok().and_then(|v| v.as_f64()).unwrap_or(-1.0);
    let count = photo_ids(&t.device()).map(|i| i.len()).unwrap_or(0);
    t.say("photos open", open && count == expected, format!("first paint {first} ms, {count} photos ({expected} in the recipe)"));
    if !open {
        return;
    }
    // a scroll at a wheel's pace, then a fling: the frames' gaps
    let scroll = t.page(
        "(async () => { const sc = document.querySelector('.ph-scroll'); sc.scrollTop = 0; await new Promise((r) => setTimeout(r, 600)); const N = 240, gaps = []; let y = 0, n = 0, last = 0;\
           await new Promise((done) => { const step = (tt) => { if (n) gaps.push(tt - last); last = tt; n++; y += n <= N / 2 ? 30 : 90; sc.scrollTop = y; if (n < N && sc.scrollTop + sc.clientHeight < sc.scrollHeight) requestAnimationFrame(step); else done(); }; requestAnimationFrame(step); });\
           const g = [...gaps].sort((a, b) => a - b), q = (f) => g[Math.min(g.length - 1, Math.floor(g.length * f))]; return { n: gaps.length, p50: q(0.5), p95: q(0.95), max: g[g.length - 1], over50: g.filter((x) => x > 50).length }; })()",
        120,
    );
    match scroll {
        Ok(s) => {
            let (p95, over) = (s["p95"].as_f64().unwrap_or(999.0), s["over50"].as_f64().unwrap_or(999.0));
            t.say("photos scroll", p95 <= 34.0 && over <= 2.0,
                format!("{} frames, gaps p50 {:.1} p95 {p95:.1} max {:.1} ms, {over} over 50 ms", s["n"], s["p50"].as_f64().unwrap_or(0.0), s["max"].as_f64().unwrap_or(0.0)));
        }
        Err(e) => t.say("photos scroll", false, e),
    }
    // every picture drawn, the raw files' and HEIC's too: the whole library
    // a screen at a time, each screen given 4 s to draw
    let drawn = t.page(
        "(async () => { const sc = document.querySelector('.ph-scroll'), pause = (ms) => new Promise((r) => setTimeout(r, ms)); sc.scrollTop = 0; const seen = new Set(), blank = new Set();\
           for (let y = 0; y <= sc.scrollHeight; y += sc.clientHeight * 0.8) { sc.scrollTop = y; await pause(400); const v = sc.getBoundingClientRect(); let t0 = performance.now(), on;\
             do { on = [...sc.querySelectorAll('.ph-tile')].filter((t) => { const r = t.getBoundingClientRect(); return r.bottom > v.top && r.top < v.bottom; }); if (on.every((t) => !t.classList.contains('none') && (t.querySelector('canvas')?.width ?? t.querySelector('img')?.naturalWidth) > 0)) break; await pause(200); } while (performance.now() - t0 < 4000);\
             for (const t of on) { seen.add(t.dataset.id); if (t.classList.contains('none') || !((t.querySelector('canvas')?.width ?? t.querySelector('img')?.naturalWidth) > 0)) blank.add(t.dataset.id); else blank.delete(t.dataset.id); } }\
           return { seen: seen.size, blank: [...blank] }; })()",
        600,
    );
    let raw: Vec<String> = library_photos().unwrap_or_default().iter().filter(|p| p.extension().is_some_and(|e| ["nef", "cr3"].contains(&e.to_string_lossy().to_lowercase().as_str()))).map(|p| p.display().to_string()).collect();
    match drawn {
        Ok(d) => {
            let blank = d["blank"].as_array().map(Vec::len).unwrap_or(usize::MAX);
            t.say("photos drawn", blank == 0 && d["seen"].as_u64().unwrap_or(0) as usize >= expected,
                format!("{} tiles seen, {blank} without their picture; {} raw and the HEIC files among them", d["seen"], raw.len()));
        }
        Err(e) => t.say("photos drawn", false, e),
    }
    // the map, with the located photos on it
    t.click(".ph-nav button", "Map");
    let map = t.until("+document.querySelector('.ph-map')?.dataset.drawn >= 1", 60);
    let places = t.device().photos(&json!({ "do": "places" })).ok().and_then(|v| v.as_array().map(Vec::len)).unwrap_or(0);
    let drawn_n = t.page("document.querySelector('.ph-map')?.dataset.drawn ?? '0'", 10).ok().map(|v| v.to_string()).unwrap_or_default();
    t.say("photos map", map && places > 0, format!("{places} located photos, {drawn_n} marks drawn"));
    t.click(".ph-nav button", "Photos");
}

fn check_computers(t: &T) {
    let d = t.device();
    let spec = recipe().map(|r| r["computer"].clone()).unwrap_or_default();
    let name = spec["name"].as_str().unwrap_or("test-box").to_string();
    // one of its own per run: any left over goes first
    let _ = delete_computers(&d);
    let began = Instant::now();
    let made = d.computers(&json!({ "do": "create", "name": name, "cores": spec["cores"], "memory": spec["memoryGb"], "disk": spec["diskGb"], "where": "any" }));
    let id = match made {
        Ok(c) => c["id"].as_str().unwrap_or_default().to_string(),
        Err(e) => {
            t.say("computer made", false, e);
            return;
        }
    };
    t.go("computers");
    t.until(&format!("document.querySelector('.cp-card[data-id=\"{id}\"]')"), 60);
    t.click(".cp-card .cp-name", &name);
    let running = t.until("document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running')", 900);
    t.say("computer made", running, format!("{name} running after {} s", began.elapsed().as_secs()));
    if running {
        // `commonty computer ssh`, as a terminal runs it
        let ssh = t.program("commonty computer ssh", Command::new("commonty").args(["computer", "ssh", &name, "--", "echo", "live-check-ssh-ok"]), 300);
        t.say("computer ssh", ssh.as_ref().is_ok_and(|o| o.contains("live-check-ssh-ok")), match &ssh { Ok(_) => "a command ran in it".into(), Err(e) => e.clone() });
        // Open terminal: the run's own stand-in terminal ($TERMINAL) runs what the app hands it
        let log = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("live-terminal.log");
        let _ = std::fs::write(&log, "");
        let done = AtomicBool::new(false);
        let opened = std::thread::scope(|s| {
            s.spawn(|| t.allow_questions(120, &done));
            let clicked = t.click(".cp-connect button", "Open terminal");
            let start = Instant::now();
            while start.elapsed() < Duration::from_secs(90) && !std::fs::read_to_string(&log).unwrap_or_default().contains("live-terminal-ok") {
                std::thread::sleep(Duration::from_millis(300));
            }
            done.store(true, Ordering::SeqCst);
            clicked
        });
        let said = std::fs::read_to_string(&log).unwrap_or_default();
        let error = t.page("document.querySelector('.c-toast.error:last-child')?.hidden === false ? document.querySelector('.c-toast:last-child').textContent : ''", 10).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        t.say("computer terminal", opened && said.contains("live-terminal-ok") && error.is_empty(), if error.is_empty() { "the terminal reached the computer".into() } else { error });
        // Restart: the pill says Restarting…, the buttons wait, then Running again
        t.page("(() => { const pill = () => document.querySelector('.cp-one .cp-pill')?.textContent; window.__cp = { said: [pill()] }; new MutationObserver(() => { const p = pill(); if (p && p !== window.__cp.said.at(-1)) window.__cp.said.push(p); }).observe(document.querySelector('.cp-page'), { childList: true, subtree: true, characterData: true });\
               [...document.querySelectorAll('.cp-acts button')].find((b) => b.textContent.trim() === 'Restart').click(); window.__cp.clicked = pill(); return true; })()", 30).ok();
        let back = t.until("window.__cp.said.length > 2 && document.querySelector('.cp-one .cp-pill')?.textContent.startsWith('Running') && ![...document.querySelectorAll('.cp-acts > button')].some((b) => b.disabled)", 600);
        let said = t.page("window.__cp.said.join(' > ')", 10).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        let clicked = t.page("window.__cp.clicked", 10).ok().and_then(|v| v.as_str().map(str::to_string)).unwrap_or_default();
        t.say("computer restart", back && clicked == "Restarting…", format!("{clicked}; {said}"));
    }
    // never left running
    let gone = d.computers(&json!({ "do": "delete", "id": id })).and_then(|_| d.computers(&json!({ "do": "purge", "id": id })));
    t.say("computer deleted", gone.is_ok(), match gone { Ok(_) => "deleted and purged".into(), Err(e) => e });
}

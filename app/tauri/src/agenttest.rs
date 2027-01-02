//! `--agent-test`: Developer settings from end to end in the real window
//! engine, under Xvfb only (headless.rs), on a device of its own (keys in
//! a file store, two boxes that are folders, the account `ann`). Turned on
//! in the page with the PIN; then stock git, the `commonty` command and
//! programs of the test's own make requests, and the page answers the
//! questions by clicking Allow or Deny in the window. Passes (exit 0) only
//! when: a clone and pushes go through with one question for the program
//! that ran them, and none when it runs again; Deny refuses, and holds without asking again; a
//! force-push and a deleted file are asked about by name; account actions
//! answer "Do this in the Commonty app"; a locked app makes a command at a
//! terminal wait until the PIN is typed in the window, then go on; Stop
//! cuts a program off and forgets it; locking ends every connection, and a
//! program allowed before it is not asked again after the unlock; each
//! service's switch starts off and a level holds (cli.md); turning
//! it off takes the commands away. Before that, Files as a person uses it:
//! New, a file and a folder uploaded, both in the list at once, and opened; a
//! spreadsheet and a PDF renamed while open and saved. Run by the app check (app/package.nix).
#[allow(unused_imports)]
use crate::services::prelude::*;
use commonty_app_device::device::Device;
use commonty_agent::frame;
use commonty_agent::proto::{Answer, Hello, Service, VERSION};
use commonty_app_core::lock::Why;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);
const PIN: &str = "654321";

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

pub fn seen_status() {
    LOADED.store(true, Ordering::SeqCst);
}

pub fn start() {
    if !std::env::args().any(|a| a == "--agent-test") {
        return;
    }
    ON.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(900));
        eprintln!("agent test: no verdict within fifteen minutes");
        crate::testexit::end(1);
    });
}

/// What the system's dialog would answer, in this test alone: a file, or a
/// folder with folders in it (the phone has no such dialog)
#[cfg(not(target_os = "android"))]
pub fn picked(folders: bool) -> Option<Vec<PathBuf>> {
    let from = PathBuf::from(std::env::var_os("HOME").filter(|_| on())?).join("pick");
    Some(vec![from.join(if folders { "Trip" } else { "hello.md" })])
}

fn mark(what: &str) {
    eprintln!("agent test: {what}");
}

fn fail(why: String) -> ! {
    eprintln!("agent test: FAILED: {why}");
    crate::testexit::end(1);
}

/// The test's device in the app's data folder: storage with two folder
/// boxes, its master key in a file as before per-device keys (the first
/// unlock adds this device's own key, kept in a file store with the PIN),
/// and the account it belongs to, by name only (no users service is asked)
pub fn device(dir: &Path) -> Device {
    use commonty_storage::client::Client;
    use commonty_storage::keys::Keys;
    let storage = dir.join(commonty_app_device::device::STORAGE);
    if !storage.join("catalog").exists() {
        let keys = Keys::generate().unwrap_or_else(|e| fail(format!("keys: {e}")));
        let mut c = Client::create(&storage, "laptop", keys.clone()).unwrap_or_else(|e| fail(format!("storage: {e}")));
        for (i, b) in ["box1", "box2"].iter().enumerate() {
            c.add_box(&dir.join(b), &format!("r{i}"), &format!("h{i}"), b).unwrap_or_else(|e| fail(format!("a box: {e}")));
        }
        c.save().unwrap_or_else(|e| fail(format!("storage: {e}")));
        drop(c);
        for f in ["recovery-pending", "account", "ring", "device-key", "inbox-key"] {
            let _ = std::fs::remove_file(storage.join(f));
        }
        std::fs::write(storage.join("key"), keys.master()).unwrap_or_else(|e| fail(e.to_string()));
        let bound = commonty_app_device::signin::Bound { username: "ann".into(), account: String::new(), joining: false, guest: false };
        commonty_app_device::signin::write_bound(dir, &bound).unwrap_or_else(|e| fail(e));
    }
    let store = commonty_app_keystore::FileStore::new(dir.join("keys"));
    Device::with_store(dir, Box::new(store))
}

struct T {
    app: tauri::AppHandle,
    work: PathBuf,
    path: std::ffi::OsString,
    ordered: std::sync::Arc<commonty_app_git::gitworld::MemoryOrder>,
}

impl T {
    fn device(&self) -> tauri::State<'_, Device> {
        self.app.state::<Device>()
    }

    fn agent(&self) -> tauri::State<'_, crate::agent::Agent> {
        self.app.state::<crate::agent::Agent>()
    }

    fn eval(&self, js: &str) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = w.eval(js);
        }
    }

    // a click the person makes, once what it clicks is there (the page
    // looks for up to 60 s)
    fn click(&self, sel: &str, text: &str) {
        self.eval(&format!(
            "(async () => {{ for (let i = 0; i < 600; i++) {{\
               const e = [...document.querySelectorAll({sel:?})].find((x) => !{text:?} || x.textContent.trim() === {text:?});\
               if (e) {{ e.click(); return; }} await new Promise((r) => setTimeout(r, 100)); }} }})();"
        ));
    }

    fn typed(&self, sel: &str, value: &str) {
        self.eval(&format!(
            "(async () => {{ for (let i = 0; i < 600; i++) {{ const e = document.querySelector({sel:?});\
               if (e) {{ e.value = {value:?}; e.dispatchEvent(new Event('input', {{ bubbles: true }})); return; }}\
               await new Promise((r) => setTimeout(r, 100)); }} }})();"
        ));
    }

    fn wait(&self, what: &str, secs: u64, ok: impl Fn() -> bool) {
        let t = Instant::now();
        while !ok() {
            if t.elapsed() > Duration::from_secs(secs) {
                fail(format!("{what}: not within {secs} s"));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        mark(what);
    }

    fn question(&self) -> Option<String> {
        let st = self.agent().state(&self.app);
        st["question"]["words"].as_str().map(str::to_string)
    }

    fn asked_all(&self) -> Vec<String> {
        self.agent().asked()
    }

    fn asked(&self) -> usize {
        self.agent().asked().len()
    }

    // the question is up, in the window, and the person answers it there. A
    // dialog already answered may still be on the page, saying the same words
    // as the next one: it is marked, and never clicked again
    fn answer(&self, words: &str, allow: bool) {
        let t = Instant::now();
        while self.question().as_deref() != Some(words) {
            if t.elapsed() > Duration::from_secs(60) {
                fail(format!("asked \"{words}\": not within 60 s; showing {:?}, asked so far {:?}", self.question(), self.asked_all()));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        mark(&format!("asked \"{words}\""));
        self.eval(&format!(
            "(async () => {{ for (let i = 0; i < 600; i++) {{\
               const d = document.getElementById('agent-ask');\
               if (d && !d.dataset.answered && d.querySelector('.words')?.textContent === {words:?}) {{\
                 const b = [...d.querySelectorAll('button')].find((x) => x.textContent.trim() === {label:?} && !x.disabled); if (b) {{ d.dataset.answered = '1'; b.click(); return; }} }}\
               await new Promise((r) => setTimeout(r, 100)); }} }})();",
            label = if allow { "Allow" } else { "Deny" }
        ));
        self.wait(&format!("answered {}", if allow { "Allow" } else { "Deny" }), 30, || self.question().as_deref() != Some(words));
    }

    // the page shows `js`, looked at each frame for up to 60 s: how long after
    // this was asked
    fn shows(&self, what: &str, js: &str) -> u64 {
        static NTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let tag = format!("seen{}-", NTH.fetch_add(1, Ordering::SeqCst));
        self.eval(&format!(
            "(async () => {{ const t = performance.now(); while (performance.now() - t < 60000) {{ if ({js}) {{ history.replaceState(null, '', '#{tag}' + Math.round(performance.now() - t)); return; }}\
               await new Promise((r) => requestAnimationFrame(r)); }} }})();"
        ));
        let said = || {
            let url = self.app.get_webview_window("main")?.url().ok()?;
            url.fragment()?.strip_prefix(&tag)?.parse().ok()
        };
        self.wait(what, 60, || said().is_some());
        said().unwrap_or_default()
    }

    // a program of the test's: `timeout` running a shell's commands, so the
    // program asked about is that timeout, as a terminal would be
    fn spawn(&self, program: &[&str], script: &str) -> Child {
        let mut c = Command::new(program[0]);
        c.args(&program[1..])
            .arg(script)
            .current_dir(&self.work)
            .env("PATH", &self.path)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_AUTHOR_NAME", "Ann")
            .env("GIT_AUTHOR_EMAIL", "ann@example.org")
            .env("GIT_COMMITTER_NAME", "Ann")
            .env("GIT_COMMITTER_EMAIL", "ann@example.org")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        c.spawn().unwrap_or_else(|e| fail(format!("{program:?}: {e}")))
    }

    // `timeout`, copied to a file of that name: the program each step
    // starts, as a terminal would be (coreutils may be one file for all its
    // commands, which would name every program the same)
    // how questions name a program at `path`
    fn label(path: &Path) -> String {
        let path = std::fs::canonicalize(path).unwrap_or(path.to_path_buf());
        commonty_agent::peer::Program { path, digest: String::new(), process: None }.label()
    }

    fn term(&self) -> String {
        self.term_in("bin")
    }

    fn term_in(&self, dir: &str) -> String {
        Self::label(&self.work.join(dir).join("timeout"))
    }

    fn sh(&self, script: &str) -> Child {
        self.sh_in("bin", script)
    }

    // the same, from a copy of `timeout` in a folder of its own: another
    // program, the same bytes
    fn sh_in(&self, dir: &str, script: &str) -> Child {
        let own = self.work.join(dir).join("timeout");
        if !own.exists() {
            let real = std::env::split_paths(&self.path)
                .map(|d| d.join("timeout"))
                .find(|p| p.is_file())
                .and_then(|p| std::fs::canonicalize(p).ok())
                .unwrap_or_else(|| fail("no timeout on PATH".into()));
            let _ = std::fs::create_dir_all(own.parent().unwrap_or(&self.work));
            std::fs::copy(&real, &own).unwrap_or_else(|e| fail(format!("timeout: {e}")));
        }
        let own = own.display().to_string();
        self.spawn(&[&own, "300", "sh", "-c"], script)
    }

    fn finish(&self, what: &str, child: Child, ok: bool) -> String {
        let o = child.wait_with_output().unwrap_or_else(|e| fail(e.to_string()));
        let text = String::from_utf8_lossy(&o.stdout).into_owned() + &String::from_utf8_lossy(&o.stderr);
        if o.status.success() != ok {
            fail(format!("{what}: {} ({}): {text}", if ok { "failed" } else { "went through" }, o.status));
        }
        mark(&format!("{what}: {}", if ok { "done" } else { "refused" }));
        text
    }

    fn unlock_in_the_window(&self) {
        self.typed(".locked c-pin#pin input", PIN);
        self.click(".locked c-button button", "");
        self.wait("unlocked with the PIN in the window", 60, || self.device().session().is_some());
        // each lock takes it away
        let owner = self.device().with_client(|c| Ok(c.owner())).unwrap_or_else(|e| fail(e));
        commonty_git::order::set(&owner, Some(self.ordered.clone()));
    }

    // straight to the agent, as any program could: a hello, then one raw
    // request; its answer
    fn raw(&self, request: &str) -> Result<serde_json::Value, String> {
        raw(request)
    }
}

fn answer_of(s: &mut commonty_agent::ipc::Stream) -> Result<serde_json::Value, String> {
    loop {
        match frame::read_answer(s) {
            Ok(Answer::Wait(_)) => continue,
            Ok(Answer::Ok(v)) => return Ok(v),
            Ok(Answer::Error(e)) => return Err(e),
            Err(e) => return Err(format!("ended: {e}")),
        }
    }
}

fn hello() -> Result<commonty_agent::ipc::Stream, String> {
    let address = commonty_agent::ipc::default_address().map_err(|e| e.to_string())?;
    let mut s = commonty_agent::ipc::connect(&address).map_err(|e| e.to_string())?;
    frame::write_json(&mut s, &Hello { version: VERSION, service: Service::Git, interactive: false }).map_err(|e| e.to_string())?;
    answer_of(&mut s)?;
    Ok(s)
}

fn raw(request: &str) -> Result<serde_json::Value, String> {
    let mut s = hello()?;
    let v: serde_json::Value = serde_json::from_str(request).map_err(|e| e.to_string())?;
    frame::write_json(&mut s, &v).map_err(|e| e.to_string())?;
    answer_of(&mut s)
}

pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    std::thread::spawn(move || {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        let work = home.join("work");
        let _ = std::fs::create_dir_all(&work);
        let bin = commonty_agent::install::bin_dir().unwrap_or_else(|e| fail(e.to_string()));
        let mut paths = vec![bin.clone()];
        paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()));
        let path = std::env::join_paths(paths).unwrap_or_else(|e| fail(e.to_string()));
        let t = T { app, work, path, ordered: Default::default() };
        t.wait("the page loaded", 60, || LOADED.load(Ordering::SeqCst));
        std::thread::sleep(Duration::from_secs(1));
        steps(&t);
        println!("agent test: Developer settings from end to end, every step held");
        crate::testexit::end(0);
    });
}

// what is in a folder; none there is none in it
fn listed(dir: &Path) -> Vec<PathBuf> {
    match std::fs::read_dir(dir) {
        Ok(all) => all.map(|e| e.unwrap_or_else(|e| fail(e.to_string())).path()).collect(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Vec::new(),
        Err(e) => fail(format!("{}: {e}", dir.display())),
    }
}

// The photo leaves as it came: as a zip by the command, asked about with its
// folder's name, and by the Export page with a folder from the system's dialog
fn exports_photos(t: &T) {
    let photo = commonty_storage::kept::read(&t.work.join("pic.jpg")).unwrap_or_else(|e| fail(e.to_string())).unwrap_or_else(|| fail("no picture to look for".into()));
    // files are stored in a zip, not pressed: the photo lies in it byte for byte
    let holds = |dir: &Path| {
        let all: Vec<PathBuf> = listed(dir);
        let zips: Vec<&PathBuf> = all.iter().filter(|p| p.extension().is_some_and(|e| e == "zip")).collect();
        let whole = |z: &Path| commonty_storage::kept::read(z).unwrap_or_else(|e| fail(e.to_string())).is_some_and(|b| [&photo[..], b"library.json", b".xmp", b"photos.csv"].iter().all(|w| b.windows(w.len()).any(|x| x == *w)));
        zips.len() == 1 && whole(zips[0]) && !all.iter().any(|p| p.extension().is_some_and(|e| e == "part"))
    };
    let to = t.work.join("zips");
    std::fs::create_dir_all(&to).unwrap_or_else(|e| fail(e.to_string()));
    let words = format!("{} wants to export every photo you have, originals and all, as zips into {}", t.term(), to.display());
    let no = t.sh("commonty photos export --all --to zips");
    t.answer(&words, false);
    t.finish("the photos exported by a program that was told no", no, false);
    if !listed(&to).is_empty() {
        fail("an export that was refused wrote something".into());
    }
    let yes = t.sh("commonty photos export --all --to zips");
    t.answer(&words, true);
    let out = t.finish("the photos exported as a zip by the command", yes, true);
    if !holds(&to) { fail(format!("the command's zip: {out}")); }
    t.eval("import('./app.js').then((a) => a.go('photoExport'));");
    t.shows("the Export page, with the command's export", "document.querySelector('.ph-main')?.innerText.includes('1 of 1 photo exported and read back')");
    t.click(".ph-main button", "Choose");
    t.shows("the folder picked", "[...document.querySelectorAll('.ph-picked')].some((e) => e.textContent.endsWith('/pick/Trip'))");
    t.shows("Export can be pressed", "[...document.querySelectorAll('.ph-main button')].some((b) => b.textContent.trim() === 'Export' && !b.disabled)");
    t.click(".ph-main button", "Export");
    let trip = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("pick/Trip");
    t.wait("the photos exported as a zip by the page", 60, || holds(&trip));
    t.shows("the page says so", "document.querySelector('.ph-main')?.innerText.includes('1 of 1 photo exported and read back') && document.querySelector('.ph-main').innerText.includes('/pick/Trip')");
}

// Files with nothing in it: New, Upload files, New, Upload a folder; each is in
// the list at once, and opens
fn files_as_a_person(t: &T) {
    let from = PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join("pick");
    let made = || -> std::io::Result<()> {
        std::fs::create_dir_all(from.join("Trip/day one"))?;
        std::fs::write(from.join("hello.md"), "# Hello from my computer")?;
        std::fs::write(from.join("Trip/plan.txt"), "take the early train")?;
        std::fs::write(from.join("Trip/day one/notes.txt"), "rain")
    };
    made().unwrap_or_else(|e| fail(format!("the files to upload: {e}")));
    let row = |id: &str| format!("document.querySelector('.fs-body [data-id={id:?}]')");
    let upload = |label: &str, id: &str| {
        t.click(".fs c-sidebar c-button button", "New");
        t.shows("New offers both", "['Upload files', 'Upload a folder'].every((l) => [...document.querySelectorAll('.c-menu button')].some((b) => b.textContent === l))");
        t.click(".c-menu button", label);
        let ms = t.shows(&format!("{label}: in the list"), &row(id));
        if ms > 1000 { fail(format!("{label}: in the list after {ms} ms, not at once")); }
        mark(&format!("{label}: in the list {ms} ms after the click"));
    };
    let open = |id: &str| t.eval(&format!("{}.dispatchEvent(new MouseEvent('dblclick', {{ bubbles: true }}))", row(id)));
    t.click(".home-page .app", "Files");
    t.shows("Files, with its sidebar", "document.querySelector('.fs c-sidebar') && document.querySelector('.fs-body c-empty')");
    upload("Upload files", "hello.md");
    upload("Upload a folder", "Trip");
    t.shows("all of it is in", "document.querySelector('.fs-sending').hidden && !document.querySelector('.fs-body .fresh')");
    open("hello.md");
    t.shows("the file, open", "document.querySelector('.fv-page h1')?.textContent === 'Hello from my computer'");
    t.click(".fv-bar button", "");
    t.shows("back in the list", &row("Trip"));
    open("Trip");
    t.shows("the folder, open", &format!("{} && {}", row("Trip/day one"), row("Trip/plan.txt")));
    open("Trip/plan.txt");
    t.shows("a file in it, open", "document.querySelector('.fv-page')?.textContent.includes('take the early train')");
    t.click(".fv-bar button", "");
    t.shows("back in the folder", &row("Trip/plan.txt"));
    mark("Files: a file and a folder uploaded, seen at once and opened");
    arranges_as_a_person(t, &row);
}

// New folder, rename and move, on a real device: each is seen, and stored once
fn arranges_as_a_person(t: &T, row: &dyn Fn(&str) -> String) {
    let stored = |what: &str, names: &[&str], folders: &[&str]| t.wait(what, 60, || {
        t.device().read_copy().is_ok_and(|c| {
            let l: Vec<String> = c.list().into_iter().map(|l| l.name).filter(|n| n.ends_with(".md") || n.ends_with(".txt")).collect();
            l == names && c.folders() == folders
        })
    });
    let name = |v: &str| t.eval(&format!(
        "(async () => {{ for (let i = 0; i < 600; i++) {{ const f = document.querySelector('.fs-name');\
           if (f) {{ f.value = {v:?}; f.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'Enter', bubbles: true }})); return; }} await new Promise((r) => setTimeout(r, 100)); }} }})();"
    ));
    t.click(".fs-top .up", "My files");
    t.shows("My files again", &row("hello.md"));
    t.click(".fs c-sidebar c-button button", "New");
    t.click(".c-menu button", "Folder");
    name("Letters");
    t.shows("the new folder", &row("Letters"));
    stored("the new folder stored", &["Trip/day one/notes.txt", "Trip/plan.txt", "hello.md"], &["Letters"]);
    t.eval(&format!("{{ const r = {}; r.click(); r.focus(); r.dispatchEvent(new KeyboardEvent('keydown', {{ key: 'F2', bubbles: true }})); }}", row("hello.md")));
    name("greeting.md");
    t.shows("the file by its new name alone", &format!("{} && !{}", row("greeting.md"), row("hello.md")));
    stored("the rename stored", &["Trip/day one/notes.txt", "Trip/plan.txt", "greeting.md"], &["Letters"]);
    t.eval(&format!("{}.click()", row("greeting.md")));
    t.click(".fs-act button[aria-label=Move]", "");
    t.click(".fs-dir", "Letters");
    t.click(".fs-pane c-button button", "Move here");
    t.shows("moved out of this folder", &format!("!{}", row("greeting.md")));
    stored("the move stored", &["Letters/greeting.md", "Trip/day one/notes.txt", "Trip/plan.txt"], &["Letters"]);
    t.eval(&format!("{}.dispatchEvent(new MouseEvent('dblclick', {{ bubbles: true }}))", row("Letters")));
    t.shows("in its new folder", &row("Letters/greeting.md"));
    t.eval(&format!("{}.dispatchEvent(new MouseEvent('dblclick', {{ bubbles: true }}))", row("Letters/greeting.md")));
    t.shows("it opens there", "document.querySelector('.fv-page h1')?.textContent === 'Hello from my computer'");
    t.click(".fv-bar button", "");
    mark("Files: a folder made, a file renamed and moved into it, each stored once, and opened there");
}

// A spreadsheet and a PDF renamed while they are open and changed, the one by
// the window's own rename, the other as another device's comes in: Save goes
// into the renamed file, its new name is in the bar, and nothing has the old one
fn renamed_while_open(t: &T) {
    const SHEET: (&str, &str) = ("Budget.xlsx", "Budget 2027.xlsx");
    const PDF: (&str, &str) = ("lease.pdf", "Letters/lease 2027.pdf");
    let pdf = crate::walk_pdf::file(3);
    for (name, bytes) in [(SHEET.0, &include_bytes!("walk_files/budget.xlsx")[..]), (PDF.0, &pdf[..])] {
        t.device().save_file(name, bytes).unwrap_or_else(|e| fail(format!("{name}: {e}")));
    }
    let row = |id: &str| format!("document.querySelector('.fs-body [data-id={id:?}]')");
    let bar = |name: &str| format!("document.querySelector('.fv-bar .name')?.textContent === {name:?}");
    let once = |(old, new): (&str, &str), was: &[u8]| t.wait(&format!("{new}: the save is in it, and no {old}"), 60, || {
        t.device().read_copy().is_ok_and(|c| {
            let l: Vec<String> = c.list().into_iter().map(|l| l.name).collect();
            !l.iter().any(|n| n == old) && l.iter().filter(|n| *n == new).count() == 1 && c.heads_of(new).len() == 1 && c.get(new).is_ok_and(|b| b != was)
        })
    });
    let open = |id: &str| t.eval(&format!("{}.dispatchEvent(new MouseEvent('dblclick', {{ bubbles: true }}))", row(id)));

    t.click(".fs-top .up", "My files");
    t.shows("both in the list", &format!("{} && {}", row(SHEET.0), row(PDF.0)));
    open(SHEET.0);
    t.shows("the spreadsheet, open", "document.querySelector('.pv-sheet .over')?.textContent.includes('$1,250.00')");
    t.eval("(async () => { const wait = (ms) => new Promise((d) => setTimeout(d, ms)), o = document.querySelector('.pv-sheet .over'), c = [...o.querySelectorAll('.c')].find((x) => x.textContent === '$1,250.00').getBoundingClientRect();\
        o.focus(); o.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'pen', button: 0, clientX: c.left + 9, clientY: c.top + 9 })); await wait(600);\
        o.dispatchEvent(new KeyboardEvent('keydown', { key: '1', bubbles: true, cancelable: true })); const t = document.querySelector('.pv-sheet .room > textarea'); t.value = '1300'; t.dispatchEvent(new Event('input', { bubbles: true }));\
        t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })();");
    t.shows("a cell changed, not saved", "document.querySelector('.pv-sheet .over').textContent.includes('$1,300.00') && !document.querySelector('.pv-tools c-button button').disabled");
    t.eval(&format!("window.__TAURI__.core.invoke('files', {{ action: {{ do: 'rename', name: {:?}, to: {:?} }} }}).then(() => {{ window.__renamed = true; }});", SHEET.0, SHEET.1));
    t.shows("renamed while it is open", "window.__renamed === true");
    t.click(".pv-tools c-button button", "Save");
    t.shows("the spreadsheet's new name in the bar", &format!("{} && document.querySelector('.pv-tools c-button button').disabled", bar(SHEET.1)));
    once(SHEET, include_bytes!("walk_files/budget.xlsx"));
    t.click(".fv-bar button[aria-label=Back]", "");

    t.shows("the list by the new name", &format!("{} && !{}", row(SHEET.1), row(SHEET.0)));
    open(PDF.0);
    t.shows("the PDF, open", "document.querySelectorAll('.pdfv-pages > *').length === 3");
    // a button of the bar, or in its Arrange menu where the window is narrower
    t.eval("(async () => { const seen = (n) => [...document.querySelectorAll('.pdfv-tools button')].find((b) => b.offsetWidth && b.ariaLabel === n), one = seen('Pages'); if (one) { one.click(); return; }\
        seen('Arrange').click(); await new Promise((d) => setTimeout(d, 100)); [...document.querySelectorAll('.c-menu button')].find((b) => b.querySelector('.words')?.textContent === 'Pages').click(); })();");
    t.shows("its pages", "document.querySelectorAll('.pdfv-small').length === 3");
    t.eval("document.querySelectorAll('.pdfv-small')[0].click();");
    t.click(".pdfv-arrange c-button button", "Turn right");
    t.shows("a page turned, not saved", "document.querySelector('.pdfv-small').dataset.turn === '1'");
    t.device().with_client_mut(|c| c.rename(PDF.0, PDF.1).map(drop).map_err(|e| e.to_string())).unwrap_or_else(|e| fail(format!("the PDF's rename: {e}")));
    t.click(".pdfv-arrange c-button button", "Save");
    t.shows("the PDF's new name in the bar", &format!("{} && document.querySelector('.pdfv-said')?.textContent === 'Saved'", bar("lease 2027.pdf")));
    once(PDF, &pdf);
    t.click(".fv-bar button[aria-label=Back]", "");
    t.shows("the list again", &row(SHEET.1));
    mark("Files: a spreadsheet and a PDF renamed while open, each saved into the renamed file");
}

fn steps(t: &T) {
    let bin = commonty_agent::install::bin_dir().unwrap_or_else(|e| fail(e.to_string()));

    // unlocked with the PIN in the window, then turned on there with it again
    t.unlock_in_the_window();
    files_as_a_person(t);
    renamed_while_open(t);
    if Command::new("commonty").env("PATH", &t.path).arg("files").arg("list").output().is_ok_and(|o| o.status.success()) {
        fail("a command answered before Developer settings was on".into());
    }
    t.eval("document.getElementById('header').dispatchEvent(new CustomEvent('settings'));");
    t.click("c-sidenav button", "Developer settings");
    t.click(".tab.developer c-toggle button", "");
    t.typed("#again input", PIN);
    t.click(".flow c-button button", "Turn on");
    t.wait("turned on with the PIN; the commands on PATH", 60, || {
        t.device().settings().developer && ["commonty", "git-remote-commonty", "git-lfs-commonty"].iter().all(|c| bin.join(c).is_file())
    });

    // Snapshot only after the UI installs the helpers. Known keeps canonical
    // paths that exist, so an earlier snapshot cannot recognize these copies.
    // the build sandbox's own store is writable by the build user, so its
    // git and shell would count as the user's own files: in this test
    // alone, the git, shells and terminal stand-ins on PATH are trusted
    // as installed (the app's own rule stays fail-closed)
    let tools: Vec<PathBuf> = ["git", "sh", "bash", "script", "env"]
        .iter()
        .flat_map(|n| std::env::split_paths(&t.path).map(move |d| d.join(n)))
        .filter(|p| p.is_file())
        .collect();
    let exec = std::process::Command::new("git").arg("--exec-path").env("PATH", &t.path).output().ok()
        .map(|o| PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .into_iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten().map(|e| e.path()))
        .filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("git")));
    assert!(commonty_agent::peer::init_known(commonty_agent::peer::Known::system().with(tools.into_iter().chain(exec))), "peer identities must be initialized before the first agent connection");

    // every service's switch starts off (cli.md): refused, naming the
    // setting, nothing asked; then Git, Files and Photos switched on
    let before = t.asked();
    let off = t.sh("commonty files list");
    let out = t.finish("a service switched off", off, false);
    if !out.contains("Settings, Developer settings, Files") || t.asked() != before {
        fail(format!("Files while off: {out}"));
    }
    for name in ["git", "files", "photos"] {
        t.click(&format!(".tab.developer c-row[data-service='{name}'] c-toggle button"), "");
        t.wait(&format!("{name} switched on"), 60, || t.device().settings().service_on(name));
    }

    // a program pushes and clones: asked once, for all the git it runs
    let before = t.asked();
    let a = t.sh(
        "set -e; git init -q -b main w; cd w; echo one > a; git add a; git commit -qm one;\
         git push -q commonty://ann/garden main; cd ..; git clone -q commonty://ann/garden c; cd c;\
         echo two >> a; git commit -qam two; git push -q origin main; git push -q origin main:topic",
    );
    t.answer(&format!("{} wants to use Git", t.term()), true);
    t.finish("stock git clone and push through the app", a, true);
    if t.asked() != before + 1 {
        fail(format!("{} questions for one program's git, not one: {:?}", t.asked() - before, t.agent().asked()));
    }

    // run again, the same program is remembered: not asked
    let before = t.asked();
    let a = t.sh("git ls-remote commonty://ann/garden");
    t.finish("the same program run again, not asked", a, true);
    if t.asked() != before {
        fail(format!("asked again for a program already allowed: {:?}", t.agent().asked()));
    }

    // Deny, for another program: refused, and not asked again
    let before = t.asked();
    let b = t.sh_in("other", "git ls-remote commonty://ann/garden; echo again >&2; git ls-remote commonty://ann/garden");
    t.answer(&format!("{} wants to use Git", t.term_in("other")), false);
    let out = t.finish("a program said no to", b, false);
    if out.matches("you said no").count() != 2 || t.asked() != before + 1 {
        fail(format!("Deny did not hold without asking again: {out}"));
    }

    // a force-push and a deleted branch, each asked about by name
    let c = t.sh(
        "set -e; cd c; git reset -q --hard HEAD~1; echo three >> a; git commit -qam three;\
         git push -q --force origin main; git push -q origin :topic",
    );
    // allowed Git already, yet each risky step is asked about
    t.answer(&format!("{} wants to force-push main in garden, replacing 1 commit", t.term()), true);
    t.answer(&format!("{} wants to delete topic in garden", t.term()), true);
    t.finish("a force-push and a delete, allowed", c, true);

    // Files, a delete asked about
    let f = t.sh(
        "set -e; echo hello > f.txt; commonty files put f.txt notes/f.txt; commonty files put f.txt photos/f.txt; commonty files list;\
         commonty files get notes/f.txt back.txt; cat back.txt; commonty files get photos/f.txt - > back.txt; cmp f.txt back.txt;\
         if commonty files get .commonty/apps - 2>/dev/null; then exit 1; fi; commonty files delete notes/f.txt",
    );
    t.answer(&format!("{} wants to use Files", t.term()), true);
    t.answer(&format!("{} wants to delete notes/f.txt", t.term()), true);
    let out = t.finish("files put, list, get and delete", f, true);
    // a folder called like an app's is the person's (docs/design/files.md, Names)
    if !out.contains("notes/f.txt") || !out.contains(" photos/f.txt") || !out.contains("hello") {
        fail(format!("files: {out}"));
    }

    // Photos, scoped in the question (photos.md, Programs and services):
    // allowed as it first stands, read only, an import is refused; Stop;
    // allowed to read and add, a photo goes in, is listed and comes back
    // byte for byte
    std::fs::write(t.work.join("pic.jpg"), commonty_photos_render::sample(640, 480, 90)).unwrap_or_else(|e| fail(e.to_string()));
    let p = t.sh("commonty photos import pic.jpg");
    t.answer(&format!("{} wants to use Photos", t.term()), true);
    let out = t.finish("a photo imported by a program allowed only to read", p, false);
    if !out.contains("may only read Photos") {
        fail(format!("photos, read only: {out}"));
    }
    let stopped = t.agent().state(&t.app)["programs"].as_array().into_iter().flatten()
        .filter(|r| r["services"].as_array().is_some_and(|s| s.iter().any(|x| x == "Photos")) && r["allowed"] == true)
        .filter_map(|r| r["key"].as_str().map(str::to_string)).collect::<Vec<_>>();
    if stopped.is_empty() || !stopped.iter().all(|k| t.agent().stop(&t.app, k).unwrap_or(false)) {
        fail("photos: no program to Stop".into());
    }
    let p = t.sh("set -e; commonty photos import pic.jpg; id=$(commonty photos list | head -n 1 | cut -c1-64); commonty photos get $id back.jpg; cmp pic.jpg back.jpg; echo same");
    // the new question's own dialog: the last one may still be leaving the page
    t.eval("(async () => { for (let i = 0; i < 600; i++) { const d = document.getElementById('agent-ask'); const l = d && !d.dataset.answered && [...d.querySelectorAll('.ask-choice label')].find((x) => x.textContent.trim() === 'Read and add'); if (l) { l.click(); return; } await new Promise((r) => setTimeout(r, 100)); } })();");
    t.answer(&format!("{} wants to use Photos", t.term()), true);
    let out = t.finish("a photo imported, listed and fetched back by a program allowed to add", p, true);
    if !out.contains("1 added") || !out.contains("same") {
        fail(format!("photos: {out}"));
    }
    exports_photos(t);
    // similar photos for programs (photos-similar.md): a proposal moves nothing
    std::fs::write(t.work.join("second.jpg"), commonty_photos_render::sample(800, 480, 90)).unwrap_or_else(|e| fail(e.to_string()));
    let p = t.sh("set -e; commonty photos import second.jpg; commonty photos similar --limit 5; ids=$(commonty photos list | cut -c1-64); commonty photos compare $ids;\
         set -- $ids; commonty photos propose --keep $1 $2; echo \"$(commonty photos list | wc -l) still there\"");
    let out = t.finish("photos compared, and one proposed to go", p, true);
    if !out.contains("640x480") || !out.contains("800x480") || !out.contains("1 may go, once you approve it") || !out.contains("2 still there") {
        fail(format!("photos, proposed: {out}"));
    }

    // account actions are not on the list; another service's request is refused
    let me_name = commonty_agent::peer::program(std::process::id()).map(|p| p.label()).unwrap_or_default();
    let me = std::thread::spawn(|| raw(r#"{"do":"git.repos"}"#));
    t.answer(&format!("{me_name} wants to use Git"), true);
    let repos = me.join().unwrap_or_else(|_| fail("the raw client".into())).unwrap_or_else(|e| fail(e));
    if repos[0]["name"] != "garden" {
        fail(format!("git.repos: {repos}"));
    }
    for action in [
        r#"{"do":"manage","action":{"do":"revoke","key":"00"}}"#,
        r#"{"do":"revoke"}"#,
        r#"{"do":"addPasskey"}"#,
        r#"{"do":"recovery"}"#,
        r#"{"do":"isThisYou"}"#,
        r#"{"do":"changePin","pin":"1","newPin":"2"}"#,
        r#"{"do":"admin","action":{"do":"invite"}}"#,
        r#"{"do":"addBox","id":"box-1"}"#,
        r#"{"do":"unlock","pin":"654321"}"#,
        r#"{"do":"git.repos","sudo":true}"#,
    ] {
        match t.raw(action) {
            Err(e) if e == commonty_agent::proto::IN_THE_APP => {}
            other => fail(format!("{action} answered {other:?}")),
        }
    }
    match t.raw(r#"{"do":"files.list"}"#) {
        Err(e) if e.contains("for Git") => {}
        other => fail(format!("a Files request on a Git connection: {other:?}")),
    }
    mark("account actions answered \"Do this in the Commonty app\"");

    // locked: a command at a terminal waits, the window comes up on its
    // unlock screen, and after the PIN it goes on
    t.device().lock(Why::Asked);
    let shell = std::env::split_paths(&t.path).map(|d| d.join("sh")).find(|p| p.is_file()).unwrap_or_else(|| fail("no sh".into()));
    let mut d = Command::new("script");
    d.args(["-q", "-e", "-c", "git ls-remote commonty://ann/garden", "/dev/null"])
        .current_dir(&t.work)
        .env("PATH", &t.path)
        .env("SHELL", &shell)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut d = d.spawn().unwrap_or_else(|e| fail(format!("script: {e}")));
    let mut out = d.stdout.take().unwrap_or_else(|| fail("no output".into()));
    let seen = std::sync::Arc::new(std::sync::Mutex::new(String::new()));
    let s2 = seen.clone();
    let reader = std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = std::io::Read::read(&mut out, &mut buf) {
            if n == 0 {
                break;
            }
            s2.lock().unwrap_or_else(|e| e.into_inner()).push_str(&String::from_utf8_lossy(&buf[..n]));
        }
    });
    t.wait("a command at a terminal waits: \"Unlock Commonty to continue\"", 60, || {
        seen.lock().unwrap_or_else(|e| e.into_inner()).contains(commonty_agent::server::UNLOCK)
    });
    std::thread::sleep(Duration::from_secs(2));
    if d.try_wait().ok().flatten().is_some() {
        fail("the command did not wait while locked".into());
    }
    t.unlock_in_the_window();
    let script = std::env::split_paths(&t.path).map(|d| d.join("script")).find(|p| p.is_file()).unwrap_or_default();
    t.answer(&format!("{} wants to use Git", T::label(&script)), true);
    let status = d.wait().unwrap_or_else(|e| fail(e.to_string()));
    let _ = reader.join();
    let text = seen.lock().unwrap_or_else(|e| e.into_inner()).clone();
    if !status.success() || !text.contains("refs/heads/main") {
        fail(format!("after the unlock: {status}: {text}"));
    }
    mark("it went on after the PIN");

    // Stop: the program is cut off, and asked again
    let go = t.work.join("go");
    // the program is remembered from before the lock: its row is there
    // already, so wait for this run's own use, not just the row
    let since = commonty_agent::server::now();
    let e = t.sh(&format!(
        "git ls-remote commonty://ann/garden >/dev/null && echo first >&2; while [ ! -e {} ]; do sleep 0.2; done; git ls-remote commonty://ann/garden",
        go.display()
    ));
    let key = commonty_agent::peer::program(e.id()).map(|p| p.key()).unwrap_or_default();
    t.answer(&format!("{} wants to use Git", t.term()), true);
    t.wait("the program used Git", 60, || {
        t.agent().state(&t.app)["programs"].as_array().into_iter().flatten().any(|p| p["key"] == key.as_str() && p["allowed"] == true && p["last"].as_u64().is_some_and(|l| l >= since))
    });
    t.eval("document.getElementById('header').dispatchEvent(new CustomEvent('settings'));");
    t.click("c-sidenav button", "Developer settings");
    t.click(&format!(".tab.developer c-row.program[data-key='{key}'] .act"), "Stop");
    t.wait("Stop in Developer settings", 60, || {
        !t.agent().state(&t.app)["programs"].as_array().into_iter().flatten().any(|p| p["key"] == key.as_str() && p["allowed"] == true)
    });
    let _ = std::fs::write(&go, b"");
    t.answer(&format!("{} wants to use Git", t.term()), false);
    t.finish("stopped, then asked again and said no to", e, false);

    // typed in a draft, and the computer locks at once: the last words are
    // there after the unlock, from the window through its own save
    t.eval("import('./app.js').then((a) => a.go('compose'));");
    t.typed("#compose-body", "half a");
    let draft = || {
        let d = t.device();
        let kept = d.saves("mail");
        let names = kept.names("mail/drafts/").unwrap_or_default();
        names.iter().filter_map(|n| kept.read(n).ok()?).map(|x| String::from_utf8_lossy(&x.bytes).into_owned()).collect::<String>()
    };
    t.wait("a draft typed in the window is saved", 60, || draft().contains("half a"));
    t.eval("(() => { const e = document.querySelector('#compose-body'); e.value = 'half a sentence'; e.dispatchEvent(new Event('input', { bubbles: true })); })();");
    let began = Instant::now();
    crate::leaving::lock(&t.app, Why::SystemLocked);
    let took = began.elapsed();
    if t.device().session().is_some() {
        fail("the computer locked and the app did not".into());
    }
    t.unlock_in_the_window();
    if !draft().contains("half a sentence") {
        fail(format!("the last words before the lock are gone (it took {took:?}): {}", draft()));
    }
    mark(&format!("the last words typed before the computer locked are kept (the lock took {} ms)", took.as_millis()));

    // locking ends every connection and approval
    let app = t.app.clone();
    let held = std::thread::spawn(move || {
        let mut s = hello()?;
        // connected and allowed: the lock comes now
        app.state::<Device>().lock(Why::SystemLocked);
        std::thread::sleep(Duration::from_secs(1));
        let _ = frame::write_json(&mut s, &serde_json::json!({ "do": "git.repos" }));
        match frame::read_answer(&mut s) {
            Err(_) => Ok(()),
            other => Err(format!("served after the lock: {other:?}")),
        }
    });
    // allowed before the earlier lock, and remembered (agent.md, Remembered): not asked
    held.join().unwrap_or_else(|_| fail("the held connection".into())).unwrap_or_else(|e| fail(e));
    if t.agent().state(&t.app)["programs"].as_array().into_iter().flatten().any(|p| p["allowed"] == true) {
        fail("an approval outlived the lock".into());
    }
    mark("the lock ended the connection and every approval");
    t.unlock_in_the_window();
    // remembered across the lock: two calls, no question (David, 2026-12-15)
    let before = t.asked();
    for _ in 0..2 {
        raw(r#"{"do":"git.repos"}"#).unwrap_or_else(|e| fail(e));
    }
    if t.asked() != before {
        fail(format!("a remembered program asked again after the lock: {:?}", t.agent().asked()));
    }
    mark("remembered across the lock, not asked again");
    // Stop forgets it: asked again
    last_words(t);
    let me_key = commonty_agent::peer::program(std::process::id()).map(|p| p.key()).unwrap_or_default();
    if !t.agent().stop(&t.app, &me_key).unwrap_or(false) {
        fail("Stop found nothing remembered".into());
    }
    let again = std::thread::spawn(|| raw(r#"{"do":"git.repos"}"#));
    t.answer(&format!("{me_name} wants to use Git"), true);
    again.join().unwrap_or_else(|_| fail("the raw client".into())).unwrap_or_else(|e| fail(e));
    mark("Stop forgot it: asked again");

    // a level set in Developer settings (cli.md, Levels): Read refuses a
    // change unasked, reads go on; the switch off refuses everything
    let me_key2 = commonty_agent::peer::program(std::process::id()).map(|p| p.key()).unwrap_or_default();
    t.agent().set_level(&t.app, &me_key2, "git", "read").unwrap_or_else(|e| fail(e));
    let before = t.asked();
    raw(r#"{"do":"git.repos"}"#).unwrap_or_else(|e| fail(e));
    match raw(r#"{"do":"git.describe","repo":"garden","description":"no"}"#) {
        Err(e) if e.contains("may only read") => {}
        other => fail(format!("a change at Read: {other:?}")),
    }
    if t.asked() != before {
        fail("Read asked about a read or a change".into());
    }
    t.agent().set_service(&t.app, "git", false).unwrap_or_else(|e| fail(e));
    match raw(r#"{"do":"git.repos"}"#) {
        Err(e) if e.contains("Settings, Developer settings, Git") => {}
        other => fail(format!("Git switched off: {other:?}")),
    }
    mark("levels and switches held");

    // turned off: the commands are gone, and nothing answers
    t.eval("document.getElementById('header').dispatchEvent(new CustomEvent('settings'));");
    t.click("c-sidenav button", "Developer settings");
    t.click(".tab.developer c-toggle button", "");
    t.wait("turned off; the commands taken away", 60, || !t.device().settings().developer && !bin.join("commonty").exists());
    if commonty_agent::ipc::connect(&commonty_agent::ipc::default_address().unwrap_or_default()).is_ok() {
        fail("something answered after turning it off".into());
    }
}

// Someone types in Pages, a letter every few milliseconds, and the computer
// locks: every letter that stood in the page is there after the unlock, at
// whatever point of a save the lock comes. The same for a table's cell
fn last_words(t: &T) {
    let pages = |a: serde_json::Value| commonty_app_pages::PagesExt::pages(&*t.device(), &a).unwrap_or_else(|e| fail(format!("{a}: {e}")));
    let made = |a: serde_json::Value| pages(a)["id"].as_str().unwrap_or_else(|| fail("no page".into())).to_string();
    let page = made(serde_json::json!({ "do": "add_page", "section": "private" }));
    let table = made(serde_json::json!({ "do": "add_page", "section": "private", "kind": "database" }));
    pages(serde_json::json!({ "do": "db_edit", "page": table, "edits": [{ "do": "add_row", "row": "r1" }] }));
    let mut lost = vec![];
    for (id, field) in [(&page, ".blocks .txt"), (&table, ".dbtable tbody tr input[type=text]")] {
        for round in 0..20u64 {
            // what stands in the field when the lock comes goes into the address
            t.eval(&format!(
                "(async () => {{ history.replaceState(null, '', '#'); const {{ go }} = await import('./app.js'); go('pages', {{ page: {id:?} }});\
                   let f; for (let i = 0; i < 600 && !(f = document.querySelector('.pages-screen ' + {field:?})); i++) await new Promise((r) => setTimeout(r, 50));\
                   f.focus(); let n = 0, all = 'r{round}-';\
                   const stop = () => {{ clearInterval(typing); history.replaceState(null, '', '#' + all); }};\
                   const typing = setInterval(() => {{ if (document.body.inert || !f.isConnected) return; all += n++ % 10; if ('value' in f) f.value = all; else f.textContent = all; f.dispatchEvent(new InputEvent('input', {{ bubbles: true }})); if (n === 5) history.replaceState(null, '', '#typing'); }}, 3);\
                   window.addEventListener('commonty-ending', () => {{ if (!document.body.classList.contains('covered')) all += '-in-sight'; }}, {{ once: true }});\
                   window.addEventListener('commonty-locked', stop, {{ once: true }}); }})();"
            ));
            let at = || t.app.get_webview_window("main").and_then(|w| w.url().ok()).and_then(|u| u.fragment().map(str::to_string)).unwrap_or_default();
            t.wait("typing", 60, || at() == "typing");
            std::thread::sleep(Duration::from_millis(30 + round * 7));
            crate::leaving::lock(&t.app, Why::SystemLocked);
            t.wait("locked in the middle of it", 60, || at().starts_with(&format!("r{round}-")));
            let typed = at();
            t.unlock_in_the_window();
            let there = pages(if id == &page { serde_json::json!({ "do": "read", "page": id }) } else { serde_json::json!({ "do": "db_read", "page": id }) }).to_string();
            if !there.contains(&format!("\"{typed}\"")) {
                let kept = there.split('"').find(|s| s.starts_with(&format!("r{round}-"))).unwrap_or("nothing of it");
                lost.push(format!("{field} {round}: typed {} letters, there {}", typed.len(), if kept.starts_with('r') { kept.len().to_string() } else { kept.into() }));
            }
        }
    }
    if !lost.is_empty() {
        fail(format!("{} of 40 locks lost what was typed last: {}", lost.len(), lost.join("; ")));
    }
    mark("40 locks in the middle of typing: every letter is there");
}

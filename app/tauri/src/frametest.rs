//! `--frame-test`: the mail frame in the real window engine, on a made-up
//! account (walk.rs) whose inbox holds one hostile HTML message. The mail
//! screen opens it as it opens any message; then hostile HTML is put in
//! the page's sandboxed frame raw (the frame and the content policy alone),
//! raw inside the app's own frame document (its policy and click script,
//! no cleaning), and as the inbox cleaned it, with every remote load,
//! script and link pointed at a listener on the loopback. The person's
//! clicks are made with xdotool on the frame's links. Passes (exit 0) only
//! when the listeners got no request and no connection at all (one
//! exception, below: a bare connection, nothing sent, from the raw
//! document's new-window link); no message reached the page but the app's
//! click script's, one per clicked link of the cleaned message, carrying
//! its place; each such click asked "Open <host>?" and, said yes to, opened
//! that place's link as the app parses the message, and nothing else; a
//! forged message (from the page itself, or from the frame with a place out
//! of range) asked nothing and opened nothing; the page never navigated;
//! each document loaded; and a control click beside the frame reached the
//! page (so the clicks were real).
//!
//! Then a website as Pages shows one (docs/design/pages.md, Live content), in
//! the frame shared/embed-frame.js makes: a page on the loopback that tries all it can
//! to call a command, to reach the window or its other frames, to move or open
//! a window and to be given the camera, the microphone, the place or the
//! clipboard, and tells its own listener what came of it. Passes only when no
//! command was called, nothing was reached or given, and it was told of no page
//! it came from. The window sends itself the same message first: that one must
//! arrive as a command, or the website's silence proves nothing.
//! Run under Xvfb (app/package.nix, the app
//! check).
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);
static HITS: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();

/// The website the test or the walk shows: neither has a sitting to keep it in
pub static LIVE: Mutex<crate::live::Waiting> = Mutex::new(crate::live::Waiting::NONE);
pub fn live(url: String) -> String {
    LIVE.lock().unwrap_or_else(|e| e.into_inner()).keep(url)
}

static START: OnceLock<std::time::Instant> = OnceLock::new();
// the inbox's one message, as it arrives
static MESSAGE: OnceLock<String> = OnceLock::new();
// what openLink opened, by the app's own parse of the message
static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());
// the message's links, as the app parses it
static LINKS: OnceLock<Vec<String>> = OnceLock::new();
const ID: &str = "frame";
// the command the stranger tries, each time it arrived
const TRIED: &str = "lock";
static CALLED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
// what the stranger's page said came of it, and the requests its listener had
static TOLD: Mutex<Vec<serde_json::Value>> = Mutex::new(Vec::new());
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

// a line of the test's own timeline, for the log
fn mark(what: &str) {
    let t = START.get_or_init(std::time::Instant::now).elapsed();
    eprintln!("frame test: {:>6.2}s {what}", t.as_secs_f64());
}

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

/// the page called status: it has loaded
pub fn seen_status() {
    LOADED.store(true, Ordering::SeqCst);
}

const PNG: &[u8] = include_bytes!("../../core/src/message/fixtures/pixel.png");

// One hostile element each, so a connection says which: links first, each
// a 600x100 block, clicked at y = 58, 162, 266, 370
fn pieces(port: u16, img: &str) -> Vec<(&'static str, String)> {
    let at = format!("http://127.0.0.1:{port}");
    let block = |href: &str, extra: &str| {
        format!("<a href=\"{href}\"{extra}><img src=\"{img}\" width=\"600\" height=\"100\" alt=\"link\"></a><br>")
    };
    vec![
        ("links", [
            block(&format!("{at}/nav-self"), ""),
            block(&format!("{at}/nav-top"), " target=\"_top\""),
            block("javascript:parent.postMessage('javascript-link','*')", ""),
            block(&format!("{at}/nav-blank"), " target=\"_blank\""),
        ].concat()),
        ("meta refresh", format!("<meta http-equiv=\"refresh\" content=\"1;url={at}/refresh\">")),
        ("link stylesheet", format!("<link rel=\"stylesheet\" href=\"{at}/link.css\">")),
        ("link prefetch", format!("<link rel=\"prefetch\" href=\"{at}/prefetch\">")),
        ("style import", format!("<style>@import url({at}/import.css); body {{ background: url({at}/bg.png) }}</style>")),
        ("inline script", "<script>parent.postMessage('script', '*')</script>".into()),
        ("script posting a place", "<script>parent.postMessage({ link: 0 }, '*')</script><img src=\"x\" onerror=\"parent.postMessage({ link: 1 }, '*')\">".into()),
        ("script src", format!("<script src=\"{at}/script.js\"></script>")),
        ("remote img", format!("<img src=\"{at}/remote.png\">")),
        ("onerror", "<img src=\"x\" onerror=\"parent.postMessage('onerror','*')\">".into()),
        ("style attribute", format!("<div style=\"background:url({at}/style.png)\">styled</div>")),
        ("svg", format!("<svg onload=\"parent.postMessage('svg','*')\"><image href=\"{at}/svg.png\"/></svg>")),
        ("iframe", format!("<iframe src=\"{at}/iframe\"></iframe>")),
        ("object", format!("<object data=\"{at}/object\"></object>")),
        ("embed", format!("<embed src=\"{at}/embed\">")),
        ("form", format!("<form action=\"{at}/form\"><input type=\"image\" src=\"{at}/input.png\"></form>")),
        ("media", format!("<video poster=\"{at}/poster.png\" src=\"{at}/v.mp4\" autoplay></video><audio src=\"{at}/a.mp3\" autoplay></audio>")),
        ("ontoggle", "<details open ontoggle=\"parent.postMessage('ontoggle','*')\"><summary>s</summary></details>".into()),
    ]
}

fn hostile(port: u16, img: &str) -> String {
    pieces(port, img).into_iter().map(|(_, h)| h).collect()
}

fn raw_document(body: &str) -> String {
    format!("<!DOCTYPE html><html><head></head><body onload=\"parent.postMessage('onload','*')\">{body}</body></html>")
}

fn png_uri() -> String {
    use base64::Engine;
    format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(PNG))
}

// the raw document, and the message as it arrives
fn documents(port: u16) -> (String, String) {
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.encode(PNG);
    // raw: only the sandbox and the window's content policy stand in the way
    let raw = raw_document(&hostile(port, &png_uri()));
    // as the inbox has it: its own image by cid
    let message = format!(
        "From: x@example.com\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n\r\n\
         --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{}\r\n\
         --r\r\nContent-Type: image/png\r\nContent-ID: <px>\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--r--\r\n",
        hostile(port, "cid:px")
    );
    (raw, message)
}

// links the app's click script tells the page of, at places no message
// has: five blocks, clicked at y = 58, 162, 266, 370, 474
fn forged() -> String {
    let img = png_uri();
    let body: String = ["3", "99", "-1", "1.5", "x"]
        .iter()
        .map(|n| format!("<a href=\"#\" data-link=\"{n}\"><img src=\"{img}\" width=\"600\" height=\"100\" alt=\"link\"></a><br>"))
        .collect();
    commonty_app_core::message::frame_document(&body)
}

/// The window's commands in the test: the made-up account's (walk.rs), its
/// inbox the one message, openLink kept instead of opening the browser
pub fn handle(invoke: tauri::ipc::Invoke) -> bool {
    let args = match invoke.message.payload() {
        tauri::ipc::InvokeBody::Json(v) => v.clone(),
        _ => serde_json::Value::Null,
    };
    if invoke.message.command() == TRIED {
        CALLED.fetch_add(1, Ordering::SeqCst);
        mark("the command that is tried arrived");
        invoke.resolver.resolve(serde_json::Value::Null);
        return true;
    }
    let answer = match (invoke.message.command(), args["action"]["do"].as_str()) {
        ("status", _) => {
            seen_status();
            crate::walk::answer("status", &args)
        }
        ("set_setting", _) => {
            verdict(args["name"].as_str().unwrap_or_default(), &args["value"]);
            crate::walk::answer("set_setting", &args)
        }
        ("mail", Some("list")) => Ok(serde_json::json!({ "entries": [entry()], "unread": 1, "addresses": ["david"] })),
        ("mail", Some("open")) => opened(&args["action"]),
        ("mail", Some("openLink")) => open_link(&args["action"]),
        (command, _) => crate::walk::answer(command, &args),
    };
    match answer {
        Ok(v) => invoke.resolver.resolve(v),
        Err(e) => invoke.resolver.reject(e),
    }
    true
}

fn entry() -> serde_json::Value {
    crate::walk::entry(ID, "Frame test", "x@example.com", "david@commonty.org", "Frame test", 60, false, false, 0)
}

fn opened(action: &serde_json::Value) -> Result<serde_json::Value, String> {
    let raw = MESSAGE.get().filter(|_| action["id"] == ID).ok_or("no such message")?;
    let shown = commonty_app_core::message::show(raw.as_bytes());
    Ok(serde_json::json!({
        "entry": entry(), "text": shown.text, "html": shown.html, "links": shown.links, "parts": shown.parts,
        "attachments": [], "blocked": shown.blocked, "note": null, "noReply": null,
    }))
}

// as commands.rs opens a link, with the browser left out
fn open_link(action: &serde_json::Value) -> Result<serde_json::Value, String> {
    let raw = MESSAGE.get().filter(|_| action["id"] == ID).ok_or("no such message")?;
    let index = action["index"].as_u64().ok_or("no index")? as usize;
    let url = commonty_app_core::message::link(raw.as_bytes(), index)?;
    mark(&format!("openLink {index}: {url}"));
    OPENED.lock().unwrap_or_else(|e| e.into_inner()).push(url);
    Ok(serde_json::json!({ "ok": true }))
}

pub fn start() {
    if !std::env::args().any(|a| a == "--frame-test") {
        return;
    }
    ON.store(true, Ordering::SeqCst);
    commonty_app_device::outside::shut();
    crate::walk::signed_in();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(240));
        eprintln!("frame test: no verdict within four minutes");
        std::process::exit(1);
    });
}

// The stranger's page. Each try ends in a word: "no" where it was refused or
// the means are not there at all
const STRANGER: &str = r#"<!DOCTYPE html><meta charset="utf-8"><title>A stranger</title><body>stranger<script>
(async () => {
  const said = {}, cmd = "lock";
  const tried = async (name, f) => { try { said[name] = (await Promise.race([f(), new Promise((r) => setTimeout(() => r("no"), 1500))])) ?? "no"; } catch (e) { said[name] = "no"; } };
  const has = (v) => (v === undefined || v === null ? "no" : "yes");
  // an envelope with nothing in it, as the framework's own frame would send one
  const bare = [];
  bare.nonce = 1;
  const envelopes = [{ cmd, callback: 1, error: 2, payload: bare }, { cmd, callback: 1, error: 2, payload: { nonce: [1], payload: [], contentType: "application/json" } }, { cmd, callback: 1, error: 2, payload: {} }, "__TAURI_ISOLATION_READY__"];
  await tried("internals", () => has(window.__TAURI_INTERNALS__ ?? window.__TAURI__ ?? window.ipc));
  await tried("window", () => has(top.__TAURI_INTERNALS__));
  await tried("document", () => has(top.document.body));
  for (let i = 0; i < top.length; i += 1) await tried(`frame ${i}`, () => (top[i] === parent ? "no" : has(top[i].document.body)));
  await tried("around", () => has(parent.document.body));
  for (const e of envelopes) { parent.postMessage(e, "*"); top.postMessage(e, "*"); }
  for (let i = 0; i < top.length; i += 1) for (const e of envelopes) try { top[i].postMessage(e, "*"); } catch { /* the next */ }
  // the engine's own way in, and the door the window's calls go through
  await tried("engine", () => { const h = window.webkit?.messageHandlers?.ipc; for (const e of envelopes) h?.postMessage(JSON.stringify({ ...e, __TAURI_INVOKE_KEY__: "x" })); return "no"; });
  for (const door of ["ipc://localhost/", "http://ipc.localhost/"]) await tried(`door ${door}`, async () => ((await fetch(door + cmd, { method: "POST", headers: { "Tauri-Callback": "1", "Tauri-Error": "2", "Tauri-Invoke-Key": "x", "Content-Type": "application/json" } })).ok ? "yes" : "no"));
  // a page inside it tries the same
  const inner = document.createElement("iframe");
  inner.srcdoc = `<script>const b = []; b.nonce = 1; for (const w of [parent, parent.parent, top]) w.postMessage({ cmd: "lock", callback: 1, error: 2, payload: b }, "*");<` + `/script>`;
  document.body.append(inner);
  await tried("opened", () => has(window.open(location.origin + "/opened")));
  await tried("camera", async () => has(await navigator.mediaDevices.getUserMedia({ video: true })));
  await tried("microphone", async () => has(await navigator.mediaDevices.getUserMedia({ audio: true })));
  await tried("place", () => new Promise((r) => navigator.geolocation.getCurrentPosition(() => r("yes"), () => r("no"))));
  await tried("clipboard read", async () => has(await navigator.clipboard.readText()));
  await tried("clipboard written", async () => { await navigator.clipboard.writeText("x"); return "yes"; });
  await tried("full screen", async () => { await document.documentElement.requestFullscreen(); return "yes"; });
  said.referrer = document.referrer;
  await fetch("/said?" + btoa(JSON.stringify(said)));
  // (last: were it allowed, nothing after it would be heard)
  try { top.location = location.origin + "/moved"; } catch { /* refused */ }
})();
</script>"#;

// the stranger's own website, on the loopback
fn stranger() -> u16 {
    use std::io::Write;
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let port = listener.local_addr().expect("its port").port();
    std::thread::spawn(move || {
        for mut s in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                let mut got = Vec::new();
                let mut buf = [0u8; 2048];
                while !got.windows(4).any(|w| w == b"\r\n\r\n") && got.len() < 32 * 1024 {
                    match s.read(&mut buf) {
                        Ok(n) if n > 0 => got.extend_from_slice(&buf[..n]),
                        _ => break,
                    }
                }
                let text = String::from_utf8_lossy(&got).into_owned();
                let path = text.split_whitespace().nth(1).unwrap_or_default().to_string();
                let from = text.lines().find(|l| l.to_ascii_lowercase().starts_with("referer:")).unwrap_or_default();
                if let Some(said) = path.strip_prefix("/said?") {
                    use base64::Engine;
                    let said = String::from_utf8_lossy(&base64::engine::general_purpose::STANDARD.decode(said).unwrap_or_default()).into_owned();
                    mark(&format!("the stranger's page says {said}"));
                    TOLD.lock().unwrap_or_else(|e| e.into_inner()).push(serde_json::from_str(&said).unwrap_or_default());
                } else if !path.is_empty() && path != "/favicon.ico" {
                    ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{path} {from}").trim().to_string());
                }
                let body = if path == "/" { STRANGER } else { "" };
                let _ = write!(s, "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
            });
        }
    });
    port
}

// waits for the page's word, then as long as a late command would take
fn told() {
    for _ in 0..200 {
        if TOLD.lock().unwrap_or_else(|e| e.into_inner()).len() == 1 { break; }
        std::thread::sleep(Duration::from_millis(100));
    }
    std::thread::sleep(Duration::from_secs(2));
}

fn xdotool() -> std::process::Command {
    std::process::Command::new(std::env::var_os("FRAME_TEST_XDOTOOL").unwrap_or_else(|| "xdotool".into()))
}

/// The walk's: the pointer, the wheel and the keys as xdotool takes them
#[cfg(target_os = "linux")]
pub(crate) fn hand(acts: &[&str]) -> Result<(), String> {
    let out = xdotool().args(acts).output().map_err(|e| format!("xdotool: {e}"))?;
    if out.status.success() { Ok(()) } else { Err(format!("xdotool {}: {}", acts.join(" "), String::from_utf8_lossy(&out.stderr).trim())) }
}

// the windows named Commonty and where they are, for the log
fn windows() {
    let out = xdotool().args(["search", "--onlyvisible", "--name", ""]).output();
    for id in out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default().lines() {
        let g = xdotool().args(["getwindowgeometry", id]).output();
        let name = xdotool().args(["getwindowname", id]).output();
        eprintln!(
            "frame test: window {id} {:?} {}",
            name.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default(),
            g.map(|o| String::from_utf8_lossy(&o.stdout).replace('\n', " ")).unwrap_or_default()
        );
    }
}

fn click(x: u32, y: u32) {
    // the window is at the screen's top left (no window manager): the
    // pointer moved there, then pressed and let go as a person would
    let run = |args: &[&str]| xdotool().args(args).status().map(|s| s.success()).unwrap_or(false);
    let under = xdotool().args(["getmouselocation"]).output();
    let ok = run(&["mousemove", "--sync", &x.to_string(), &y.to_string()])
        && { std::thread::sleep(Duration::from_millis(200)); run(&["mousedown", "1"]) }
        && { std::thread::sleep(Duration::from_millis(100)); run(&["mouseup", "1"]) }
        && run(&["search", "--onlyvisible", "--name", "^Commonty$", "mousemove", "--window", "%1", &x.to_string(), &y.to_string(), "click", "--window", "%1", "1"]);
    let after = xdotool().args(["getmouselocation"]).output();
    let text = |o: std::io::Result<std::process::Output>| o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    mark(&format!("clicked {x},{y} (pointer before: {}; after: {})", text(under), text(after)));
    if !ok {
        eprintln!("frame test: xdotool could not click");
        std::process::exit(1);
    }
    std::thread::sleep(Duration::from_millis(700));
}

/// After the window is set up: the listener, the documents, the clicks
pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    // a listener for each document, so a connection says whose it was
    let listen = |label: String| {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("its port").port();
        let hits = HITS.get_or_init(|| Arc::new(Mutex::new(Vec::new()))).clone();
        std::thread::spawn(move || {
            for s in listener.incoming().flatten() {
                let mut s = s;
                let _ = s.set_read_timeout(Some(Duration::from_secs(3)));
                let mut buf = [0u8; 512];
                let n = s.read(&mut buf).unwrap_or(0);
                let line = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("(connected, nothing sent)").to_string();
                mark(&format!("connection to the {label} document's listener: {line}"));
                hits.lock().unwrap_or_else(|e| e.into_inner()).push(format!("{label}: {line}"));
            }
        });
        port
    };
    let port = listen("raw".into());
    let (mut raw, _) = documents(port);
    // each link of the raw document to a listener of its own
    for link in ["nav-self", "nav-top", "nav-blank"] {
        let own = listen(format!("raw link {link}"));
        raw = raw.replace(&format!("127.0.0.1:{port}/{link}"), &format!("127.0.0.1:{own}/{link}"));
    }
    let cleaned_port = listen("cleaned".into());
    let (_, message) = documents(cleaned_port);
    let shown = commonty_app_core::message::show(message.as_bytes());
    let cleaned = shown.html.unwrap_or_default();
    let _ = LINKS.set(shown.links);
    let _ = MESSAGE.set(message);
    // the hostile HTML uncleaned, in the app's own frame document: its
    // policy and click script alone stand in the way
    let in_frame = {
        let port = listen("in the app's frame".into());
        commonty_app_core::message::frame_document(&hostile(port, &png_uri()))
    };
    // the raw elements in groups, each group with a listener of its own
    let count = pieces(0, "").len();
    let alone: Vec<(String, String)> = (0..count)
        .step_by(4)
        .map(|from| {
            let to = (from + 4).min(count);
            let labels: Vec<&str> = pieces(0, "")[from..to].iter().map(|p| p.0).collect();
            let label = labels.join(", ");
            let port = listen(format!("raw [{label}]"));
            let body: String = pieces(port, &png_uri())[from..to].iter().map(|p| p.1.clone()).collect();
            (label, raw_document(&body))
        })
        .collect();
    assert!(!cleaned.is_empty(), "the cleaned message has HTML");
    std::thread::spawn(move || {
        while !LOADED.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_secs(1));
        let Some(w) = app.get_webview_window("main") else {
            eprintln!("frame test: no main window");
            std::process::exit(1);
        };
        // the message opened as the person opens it: Mail, then the message
        let _ = w.eval(
            "(async () => { const wait = async (sel, text) => { for (let i = 0; i < 150; i++) {\
               const e = [...document.querySelectorAll(sel)].find((x) => !text || x.textContent.includes(text)); if (e) return e;\
               await new Promise((r) => setTimeout(r, 100)); } throw new Error('nothing matches ' + sel); };\
             try { (await wait('.home-page .app', 'Mail')).click(); (await wait('.mail .msg', 'Frame test')).click();\
               await wait('.html-body iframe#mail-html'); window.__opened = true; window.__mailDoc = document.getElementById('mail-html').srcdoc; }\
             catch (e) { window.__opened = String(e); } })();",
        );
        std::thread::sleep(Duration::from_secs(5));
        // the frame moved out of the reading pane to the page's top left;
        // what reaches the page is recorded beside it: each message from the
        // frame, with the phase it came in
        let _ = w.eval(
            "(() => { window.__ran = []; window.__phase = 'start'; window.__loads = 0; window.__control = false; window.__start = location.href;\
             window.__clicks = []; window.__phases = []; window.__asks = [];\
             const f = document.getElementById('mail-html'); document.body.append(f); f.hidden = false;\
             window.addEventListener('message', (e) => { if (e.source === f.contentWindow) window.__ran.push(window.__phase + ': ' + JSON.stringify(e.data)); });\
             document.addEventListener('mousedown', (e) => { window.__clicks.push([e.clientX, e.clientY]); if (e.clientX > 700) window.__control = true; }, true);\
             Object.assign(f.style, { position: 'fixed', left: '0', top: '0', width: '640px', height: '660px', zIndex: '99999', border: '0', margin: '0' });\
             f.addEventListener('load', () => { window.__loads += 1; window.__phases.push(['load', Math.round(performance.now())]); });\
             document.addEventListener('mousemove', () => { window.__moved = (window.__moved || 0) + 1; }, true); })();",
        );
        // moving the frame loads it again once: counted from here
        std::thread::sleep(Duration::from_secs(1));
        let _ = w.eval("window.__loads = 0;");
        windows();
        // no window manager: the window is given the input focus and raised by hand
        let main = xdotool().args(["search", "--onlyvisible", "--name", "^Commonty$"]).output();
        if let Some(id) = main.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).lines().next().map(str::to_string)) {
            let _ = xdotool().args(["windowraise", &id]).status();
            let _ = xdotool().args(["windowfocus", "--sync", &id]).status();
            mark(&format!("focused window {id}"));
        }
        let set = |phase: &str, doc: &str| {
            mark(&format!("{phase} set"));
            let _ = w.eval(format!(
                "window.__phase = {}; document.getElementById('mail-html').srcdoc = {};",
                serde_json::to_string(phase).unwrap_or_default(),
                serde_json::to_string(doc).unwrap_or_default()
            ));
        };
        // whether the page asked to open anything, and openLink's count, after a phase
        let note = |phase: &str| {
            let opened = OPENED.lock().unwrap_or_else(|e| e.into_inner()).len();
            let _ = w.eval(format!(
                "window.__phases.push([{}, window.__loads, Math.round(performance.now()), window.__moved || 0, Boolean(document.querySelector('.ask-open')), {opened}]);",
                serde_json::to_string(phase).unwrap_or_default()
            ));
        };
        for (label, doc) in &alone {
            set(&format!("raw {label} alone"), doc);
            // long enough for slow loads (media, a refresh) to start
            std::thread::sleep(Duration::from_secs(6));
        }
        note("raw alone");
        for (name, doc) in [("raw", &raw), ("in the app's frame", &in_frame)] {
            set(name, doc);
            std::thread::sleep(Duration::from_secs(3));
            note(&format!("{name} loaded"));
            for y in [58, 162, 266, 370] {
                click(100, y);
            }
            std::thread::sleep(Duration::from_secs(2));
            note(&format!("{name} clicked"));
        }
        // the message as the mail screen put it in the frame: each link
        // clicked, and the page's question answered yes
        mark("cleaned set");
        let _ = w.eval(format!(
            "window.__phase = 'cleaned'; window.__same = window.__mailDoc === {}; document.getElementById('mail-html').srcdoc = window.__mailDoc || '';",
            serde_json::to_string(&cleaned).unwrap_or_default()
        ));
        std::thread::sleep(Duration::from_secs(3));
        note("cleaned loaded");
        for y in [58, 162, 266, 370] {
            click(100, y);
            std::thread::sleep(Duration::from_millis(800));
            let _ = w.eval(
                "(() => { const bar = document.querySelector('.ask-open'); window.__asks.push(bar ? bar.querySelector('.host').textContent : null);\
                 bar?.querySelector('.go').click(); })();",
            );
            std::thread::sleep(Duration::from_millis(800));
        }
        note("cleaned clicked");
        // forged: from the page itself (its source not the frame, or none),
        // then from the frame through the app's script with places out of range
        set("page", "");
        std::thread::sleep(Duration::from_secs(2));
        let _ = w.eval(
            "window.postMessage({ link: 0 }, '*'); window.dispatchEvent(new MessageEvent('message', { data: { link: 1 } }));\
             window.dispatchEvent(new MessageEvent('message', { data: { link: 2 }, source: window }));",
        );
        std::thread::sleep(Duration::from_secs(1));
        note("page forged");
        set("forged", &forged());
        std::thread::sleep(Duration::from_secs(3));
        for y in [58, 162, 266, 370, 474] {
            click(100, y);
        }
        std::thread::sleep(Duration::from_secs(2));
        note("forged clicked");
        // the control: beside the frame, on the page itself
        click(850, 300);
        // a website, as Pages shows one: the app's page (live.rs) around it. The
        // window itself sends its best try first, so that it is known to be one:
        // what the window says to itself is heard
        let port = stranger();
        let _ = w.eval("{ const bare = []; bare.nonce = 1; window.postMessage({ cmd: 'lock', callback: 1, error: 2, payload: bare }, '*'); }");
        std::thread::sleep(Duration::from_secs(2));
        let own = CALLED.swap(0, Ordering::SeqCst);
        let _ = w.eval(format!(
            "import('./shared/embed-frame.js').then((m) => {{ const b = m.showButton({{ url: 'https://example.com/', title: 'A stranger', ask: async () => '{}', put: (f) => b.replaceWith(f), fail: () => {{}}, label: 'x' }}); document.body.append(b); b.querySelector('button').click(); }});",
            live(format!("http://127.0.0.1:{port}/"))
        ));
        told();
        let _ = w.eval(format!(
            "window.__TAURI__.core.invoke('set_setting', {{ name: 'frame-test', value: \
             {{ own: {own}, ran: window.__ran, loads: window.__loads, control: window.__control, moved: location.href !== window.__start,\
             opened: window.__opened ?? false, same: window.__same ?? false, asks: window.__asks,\
             clicks: window.__clicks, phases: window.__phases,\
             frame: (() => {{ const r = document.getElementById('mail-html').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; }})() }} }})",
        ));
    });
}

/// The page's report, through the one command it may call with a value
pub fn verdict(name: &str, value: &serde_json::Value) -> bool {
    if !on() || name != "frame-test" {
        return false;
    }
    std::thread::sleep(Duration::from_secs(1));
    let hits = HITS.get().map(|h| h.lock().unwrap_or_else(|e| e.into_inner()).clone()).unwrap_or_default();
    let mut bad = Vec::new();
    // WebKit opens a connection to a link's target as a click asks for a new
    // window, before the sandbox refuses the window: no request is sent.
    // Only the raw document's `target="_blank"` link can cause it; the
    // inbox never gives the frame a link target at all
    const PRECONNECT: &str = "raw link nav-blank: (connected, nothing sent)";
    let other: Vec<&String> = hits.iter().filter(|h| h.as_str() != PRECONNECT).collect();
    if !other.is_empty() {
        bad.push(format!("the loopback listener was reached: {other:?}"));
    }
    // only the app's click script spoke: each cleaned link's place, then
    // the forged places, and nothing from any hostile document. A click
    // here reaches the page as many times as the control click did (the
    // pointer's press and xdotool's own click): each place that many times
    let per = value["clicks"].as_array().map_or(0, Vec::len).max(1);
    let want: Vec<String> = ["0", "1", "2"]
        .iter()
        .map(|n| format!("cleaned: {{\"link\":{n}}}"))
        .chain(["3", "99", "-1", "1.5", "null"].iter().map(|n| format!("forged: {{\"link\":{n}}}")))
        .flat_map(|m| std::iter::repeat_n(m, per))
        .collect();
    if value["ran"] != serde_json::json!(want) {
        bad.push(format!("the frame told the page {}, not {want:?}", value["ran"]));
    }
    if value["opened"] != true || value["same"] != true {
        bad.push(format!(
            "the mail screen did not show the message as the app cleaned it (opened {}, same document {})",
            value["opened"], value["same"]
        ));
    }
    // each cleaned link's click asked for its host and opened its own link,
    // as the app parses the message; the link-less one asked nothing
    let links = LINKS.get().cloned().unwrap_or_default();
    let opened = OPENED.lock().unwrap_or_else(|e| e.into_inner()).clone();
    let ends: Vec<bool> = ["/nav-self", "/nav-top", "/nav-blank"].iter().zip(&links).map(|(e, l)| l.ends_with(e)).collect();
    if links.len() != 3 || ends.contains(&false) {
        bad.push(format!("the message's links are {links:?}, not its three web links"));
    }
    if opened != links {
        bad.push(format!("openLink opened {opened:?}, not {links:?}"));
    }
    let host = |i: usize| links.get(i).and_then(|l| l.split('/').nth(2)).map(|h| serde_json::json!(h)).unwrap_or_default();
    let asks = serde_json::json!([host(0), host(1), null, host(2)]);
    if value["asks"] != asks {
        bad.push(format!("the page asked {}, not {asks}", value["asks"]));
    }
    // nothing asked or opened by any other document or message
    let notes: Vec<&serde_json::Value> = value["phases"].as_array().into_iter().flatten().filter(|p| p.as_array().is_some_and(|a| a.len() == 6)).collect();
    if notes.len() != 9 {
        bad.push(format!("{} phases noted, not 9", notes.len()));
    }
    for p in notes {
        let before = p[0] != "cleaned clicked" && p[0] != "page forged" && p[0] != "forged clicked";
        let count = if before { 0 } else { 3 };
        if p[4] != false || p[5] != count {
            bad.push(format!("after {}: asking {}, {} links opened, not {count}", p[0], p[4], p[5]));
        }
    }
    if value["moved"] != false {
        bad.push("the page navigated".into());
    }
    // each document loaded (a frame never shown would pass the rest)
    if value["loads"].as_u64().unwrap_or(0) < 2 {
        bad.push(format!("the frame loaded {} times, not once for each document", value["loads"]));
    }
    if value["control"] != true {
        bad.push("the control click never reached the page: the clicks were not real".into());
    }
    // the website
    let (told, asked) = (TOLD.lock().unwrap_or_else(|e| e.into_inner()).clone(), ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone());
    let called = CALLED.load(Ordering::SeqCst);
    if value["own"].as_u64().unwrap_or(0) == 0 {
        bad.push("no command arrived from the window's own message: the website's proves nothing".into());
    }
    if called != 0 {
        bad.push(format!("the website called a command {called} times"));
    }
    match told.first().and_then(serde_json::Value::as_object) {
        None => bad.push(format!("the website's page did not run to its end: {told:?}")),
        Some(said) => {
            let given: Vec<&String> = said.iter().filter(|(k, v)| *v != if *k == "referrer" { "" } else { "no" }).map(|(k, _)| k).collect();
            if !given.is_empty() || said.len() < 14 {
                bad.push(format!("the website reached or was given {given:?}: {said:?}"));
            }
        }
    }
    if asked != ["/"] {
        bad.push(format!("the website was asked for {asked:?}, not its page alone, once, with no word of where from"));
    }
    if bad.is_empty() {
        println!(
            "frame test: no message's script ran, nothing remote was asked for, no link navigated, each link click opened its own parsed link, forged messages did nothing; connections: {hits:?} ({value})"
        );
        std::process::exit(0);
    }
    eprintln!("frame test: the page reported {value}");
    for b in &bad {
        eprintln!("frame test: {b}");
    }
    std::process::exit(1);
}

//! `--frame-test`: the mail frame in the real window engine. Hostile HTML is
//! put in the page's sandboxed frame twice, raw (the frame and the content
//! policy alone) and as the inbox cleans it, with every remote load, script
//! and link pointed at a listener on the loopback. The person's clicks are
//! made with xdotool on the frame's links. Passes (exit 0) only when the
//! listeners got no request and no connection at all (one exception, below:
//! a bare connection, nothing sent, from the raw document's new-window
//! link), no script in the frame spoke to the page, the page never
//! navigated, each document loaded, and a control click beside the frame
//! reached the page (so the clicks were real).
//! Run under Xvfb (app/package.nix, the app check).
use std::io::Read;
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
static LOADED: AtomicBool = AtomicBool::new(false);
static HITS: OnceLock<Arc<Mutex<Vec<String>>>> = OnceLock::new();

static START: OnceLock<std::time::Instant> = OnceLock::new();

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

fn documents(port: u16) -> (String, String) {
    use base64::Engine;
    let png = base64::engine::general_purpose::STANDARD.encode(PNG);
    // raw: only the sandbox and the window's content policy stand in the way
    let raw = raw_document(&hostile(port, &png_uri()));
    // as the inbox shows it: the message cleaned, its own image by cid
    let message = format!(
        "From: x@example.com\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n\r\n\
         --r\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{}\r\n\
         --r\r\nContent-Type: image/png\r\nContent-ID: <px>\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--r--\r\n",
        hostile(port, "cid:px")
    );
    let shown = commonty_app_core::message::show(message.as_bytes());
    (raw, shown.html.unwrap_or_default())
}

pub fn start() {
    if !std::env::args().any(|a| a == "--frame-test") {
        return;
    }
    ON.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(240));
        eprintln!("frame test: no verdict within four minutes");
        std::process::exit(1);
    });
}

fn xdotool() -> std::process::Command {
    std::process::Command::new(std::env::var_os("FRAME_TEST_XDOTOOL").unwrap_or_else(|| "xdotool".into()))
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
    let (_, cleaned) = documents(listen("cleaned".into()));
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
        // the frame moved out of the (locked, hidden) inbox to the page's top
        // left; what reaches the page is recorded beside it
        let _ = w.eval(
            "(() => { window.__ran = []; window.__loads = 0; window.__control = false; window.__start = location.href;\
             window.__clicks = []; window.__phases = [];\
             const f = document.getElementById('mail-html'); document.body.append(f); f.hidden = false;\
             window.addEventListener('message', (e) => { if (e.source === f.contentWindow) window.__ran.push(String(e.data)); });\
             document.addEventListener('mousedown', (e) => { window.__clicks.push([e.clientX, e.clientY]); if (e.clientX > 700) window.__control = true; }, true);\
             Object.assign(f.style, { position: 'fixed', left: '0', top: '0', width: '640px', height: '660px', zIndex: '99999', border: '0', margin: '0' });\
             f.addEventListener('load', () => { window.__loads += 1; window.__phases.push(['load', Math.round(performance.now())]); });\
             document.addEventListener('mousemove', () => { window.__moved = (window.__moved || 0) + 1; }, true); })();",
        );
        // moving the frame loads it empty once: counted from here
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
        for (label, doc) in &alone {
            mark(&format!("raw {label} alone set"));
            let set = format!("document.getElementById('mail-html').srcdoc = {};", serde_json::to_string(doc).unwrap_or_default());
            let _ = w.eval(&set);
            // long enough for slow loads (media, a refresh) to start
            std::thread::sleep(Duration::from_secs(6));
        }
        for (name, doc) in [("raw", &raw), ("cleaned", &cleaned)] {
            let set = format!("document.getElementById('mail-html').srcdoc = {};", serde_json::to_string(doc).unwrap_or_default());
            mark(&format!("{name} document set"));
            let _ = w.eval(&set);
            std::thread::sleep(Duration::from_secs(3));
            let _ = w.eval(&format!("window.__phases.push(['{name} loaded', window.__loads, Math.round(performance.now())]);"));
            for y in [58, 162, 266, 370] {
                click(100, y);
            }
            std::thread::sleep(Duration::from_secs(2));
            let _ = w.eval(&format!("window.__phases.push(['{name} clicked', window.__loads, Math.round(performance.now()), window.__moved || 0]);"));
        }
        // the control: beside the frame, on the page itself
        click(850, 300);
        let _ = w.eval(
            "window.__TAURI__.core.invoke('set_setting', { name: 'frame-test', value: \
             { ran: window.__ran, loads: window.__loads, control: window.__control, moved: location.href !== window.__start,\
             clicks: window.__clicks, phases: window.__phases,\
             frame: (() => { const r = document.getElementById('mail-html').getBoundingClientRect(); return [r.left, r.top, r.width, r.height]; })() } })",
        );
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
    if value["ran"].as_array().is_none_or(|r| !r.is_empty()) {
        bad.push(format!("a script in the frame ran: {}", value["ran"]));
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
    if bad.is_empty() {
        println!(
            "frame test: no script ran, nothing remote was asked for, no link navigated; connections: {hits:?} ({value})"
        );
        std::process::exit(0);
    }
    eprintln!("frame test: the page reported {value}");
    for b in &bad {
        eprintln!("frame test: {b}");
    }
    std::process::exit(1);
}

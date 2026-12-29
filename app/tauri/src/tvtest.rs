//! `--tv-test`: the app started as on a TV (docs/design/tv.md), in the real
//! window with the real isolation frame, capabilities and commands, under
//! Xvfb only (headless.rs), in folders of its own and reaching no network:
//!
//! - it opens the TV's page, and that page's own calls are answered;
//! - every other command of the app (doortest.rs has them all) is refused;
//! - the address of pictures and films gives nothing that no list names, and
//!   nothing of what it serves on a phone or computer.
use crate::{doortest, testexit};
use serde_json::{json, Value};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use tauri::Manager;

static ON: AtomicBool = AtomicBool::new(false);
const MOST: Duration = Duration::from_secs(30);

pub fn on() -> bool {
    ON.load(Ordering::SeqCst)
}

fn fail(why: String) -> ! {
    eprintln!("tv test: FAILED: {why}");
    testexit::end(1);
}

pub fn start() {
    if !std::env::args().any(|a| a == "--tv-test") {
        return;
    }
    ON.store(true, Ordering::SeqCst);
    commonty_app_device::outside::shut();
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(90));
        fail("no verdict within ninety seconds".into());
    });
}

/// What `script` gives in the page
fn look(w: &tauri::WebviewWindow, script: &str) -> Option<Value> {
    let (tell, told) = mpsc::channel();
    w.eval_with_callback(script, move |v| drop(tell.send(v))).ok()?;
    serde_json::from_str(&told.recv_timeout(Duration::from_secs(5)).ok()?).ok()
}

fn until(what: &str, mut there: impl FnMut() -> Option<Value>) -> Value {
    let end = Instant::now() + MOST;
    loop {
        if let Some(v) = there() {
            return v;
        }
        if Instant::now() > end {
            fail(format!("never: {what}"));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// What a promise in the page comes to: whether it was kept, and its words
fn ask(w: &tauri::WebviewWindow, what: &str, promise: &str) -> (bool, String) {
    let script = format!(
        "window.__tvtest = null; (async () => {{ try {{ const v = await ({promise}); window.__tvtest = [true, JSON.stringify(v) ?? '']; }} \
         catch (e) {{ window.__tvtest = [false, String(e && e.message || e)]; }} }})();"
    );
    if w.eval(script).is_err() {
        fail(format!("{what}: the page took no script"));
    }
    let v = until(what, || look(w, "window.__tvtest").filter(Value::is_array));
    (v[0] == true, v[1].as_str().unwrap_or_default().to_string())
}

pub fn run(app: tauri::AppHandle) {
    if !on() {
        return;
    }
    std::thread::spawn(move || {
        let Some(w) = app.get_webview_window("main") else { fail("no window".into()) };
        // its page, which stands on two calls answered: what is shown, and a step
        until("the TV's page says what it waits for", || {
            look(&w, "document.body.innerText").filter(|t| t.as_str().is_some_and(|t| t.contains("Waiting for a connection")))
        });
        let mut bad = Vec::new();
        // made one after another in the page, which tells those not refused
        let calls: Vec<Value> = doortest::calls().into_iter().filter(|c| c.0 != "tv").map(|(command, args)| json!([command, args])).collect();
        let n = calls.len();
        let (all, told) = ask(
            &w,
            "every other command",
            &format!(
                "(async () => {{ let n = 0; const other = []; for (const [c, a] of {}) {{ n++; \
                   try {{ other.push([c, a, await window.__TAURI__.core.invoke(c, a)]); }} \
                   catch (e) {{ if (e !== 'not on a TV') other.push([c, a, String(e)]); }} }} return [n, other]; }})()",
                Value::from(calls)
            ),
        );
        if !all || told != format!("[{n},[]]") {
            bad.push(format!("of {n} calls: {told}"));
        }
        let shows = ask(&w, "shows", "window.__TAURI__.core.invoke('tv', { action: { do: 'shows' } })");
        if !shows.0 {
            bad.push(format!("shows: {shows:?}"));
        }
        // a letter it has not, so no list: no film, no picture, and no thing
        for path in ["p/5a5a", "v/5a5a", "5a5a", "thing/5a5a", "map/0/0/0", "p/../5a5a"] {
            let got = ask(&w, path, &format!("fetch('photo://localhost/{path}').then(async (r) => [r.status, (await r.arrayBuffer()).byteLength])"));
            if !(got.0 && ["[404,0]", "[416,0]"].contains(&got.1.as_str())) {
                bad.push(format!("the address {path}: {got:?}"));
            }
        }
        if app.try_state::<crate::device::Device>().is_some() {
            bad.push("a person's device stands behind the window".into());
        }
        for b in &bad {
            eprintln!("tv test: {b}");
        }
        if !bad.is_empty() {
            fail(format!("{} not so", bad.len()));
        }
        println!("tv test: {n} calls refused, a TV answers its own page alone");
        testexit::end(0);
    });
}

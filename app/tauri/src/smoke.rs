//! `--smoke`: start, and exit 0 once the bundled page has loaded under its
//! content policy and called a command through the isolation frame, and a
//! worker of the app's goes by that policy too (policy.rs), and the window
//! stays usable while Monty's sealed box does all it may; exit 1 if not
//! within a minute. `--audit`: check the configuration and
//! pages built into this binary. Both for CI on each system
#[allow(unused_imports)]
use crate::services::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::{Duration, Instant};
use tauri::Manager;

static SMOKE: AtomicBool = AtomicBool::new(false);
static BEGAN: OnceLock<Instant> = OnceLock::new();

/// The app's first moment, for the start-up time `--smoke` says
pub fn began() {
    BEGAN.get_or_init(Instant::now);
}

pub fn on() -> bool {
    SMOKE.load(Ordering::SeqCst)
}

pub fn start() {
    if !std::env::args().any(|a| a == "--smoke") {
        return;
    }
    SMOKE.store(true, Ordering::SeqCst);
    std::thread::spawn(|| {
        std::thread::sleep(Duration::from_secs(60));
        eprintln!("smoke: the page never called status, or its worker never answered");
        std::process::exit(1);
    });
}

/// The web process ended once already (SMOKE_WEB_PROCESS_ENDS, Linux)
#[cfg(target_os = "linux")]
static ENDED: AtomicBool = AtomicBool::new(false);

pub fn seen_status(app: &tauri::AppHandle) {
    if !on() {
        return;
    }
    // SMOKE_WEB_PROCESS_ENDS: the page's process is killed once the page has
    // asked, and the check passes only when a page asks again: the window
    // comes back by itself (webprocess.rs), never stays a blank one
    #[cfg(target_os = "linux")]
    if std::env::var_os("SMOKE_WEB_PROCESS_ENDS").is_some() {
        if !ENDED.swap(true, Ordering::SeqCst) {
            println!("smoke: the web process ended: {}", crate::webprocess::end_it());
            return;
        }
        println!("smoke: the page came back after its web process ended");
        held(app);
        return;
    }
    // SMOKE_WEB_PROCESS_HANGS: likewise, its process alive but stopped
    #[cfg(target_os = "linux")]
    if std::env::var_os("SMOKE_WEB_PROCESS_HANGS").is_some() {
        if !ENDED.swap(true, Ordering::SeqCst) {
            println!("smoke: the web process hangs: {}", crate::webprocess::hang_it());
            return;
        }
        println!("smoke: the page came back after its web process hung");
        held(app);
        return;
    }
    // said, not judged: a runner's speed is not the app's
    let ms = BEGAN.get().map(|b| b.elapsed().as_millis()).unwrap_or_default();
    println!("smoke: the page loaded and called status, {ms} ms after the start");
    held(app);
}

/// Monty's sealed box with as much to do as it allows, and how long the page stood still meanwhile
pub const HEAVY: &str = include_str!("box_heavy.js");

// the last of it: a worker started in the page, and then the box Monty's own
// things run in, each asked for what it says until it is there
fn held(app: &tauri::AppHandle) {
    static ONCE: AtomicBool = AtomicBool::new(false);
    if ONCE.swap(true, Ordering::SeqCst) {
        return;
    }
    let Some(w) = app.get_webview_window("main") else {
        eprintln!("smoke: no window");
        std::process::exit(1);
    };
    std::thread::spawn(move || {
        let ask = |script: &str, name: &str| -> String {
            let _ = w.eval(script);
            let (tell, told) = std::sync::mpsc::channel();
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let tell = tell.clone();
                let _ = w.eval_with_callback(format!("window.{name} ?? ''"), move |v| {
                    let _ = tell.send(serde_json::from_str::<String>(&v).unwrap_or_default());
                });
                if let Some(said) = told.try_iter().find(|s| !s.is_empty()) {
                    return said;
                }
            }
        };
        let policy = ask(crate::policy::TRY, "__held");
        println!("smoke: a worker of the app's tried what the policy forbids: {policy}");
        let heavy = ask(HEAVY, "__heavy");
        println!("smoke: Monty's box with all it may do: {heavy}");
        std::process::exit(i32::from(policy != crate::policy::HOLDS || !heavy.starts_with("usable")));
    });
}

/// Problems with the configuration built in, for `--audit`
pub fn audit(config: &tauri::Config) -> Vec<String> {
    let conf = match serde_json::to_value(config) {
        Ok(c) => c,
        Err(e) => return vec![format!("the configuration does not serialise: {e}")],
    };
    let parse = |name: &str, text: &str| {
        serde_json::from_str(text).map_err(|e| format!("{name}: {e}"))
    };
    let caps = match parse("capabilities/main.json", include_str!("../capabilities/main.json")) {
        Ok(c) => vec![("main.json".to_string(), c)],
        Err(e) => return vec![e],
    };
    let fleet = match parse("fleet.json", commonty_app_device::signin::BUILT_IN) {
        Ok(f) => f,
        Err(e) => return vec![e],
    };
    let mut problems = commonty_app_core::audit::audit(&conf, &caps, &fleet);
    // the pages built in: the mail frame sandboxed, nothing loosening it,
    // in any of the page's scripts
    problems.extend(commonty_app_core::audit::audit_page(include_str!("../../web/index.html"), web::SCRIPTS));
    problems
}

/// Whether this build is one for members, for `--audit`: it has every address
/// it was built with, which a build for tests is refused (signin.rs)
pub fn shipped() -> Vec<String> {
    let built: serde_json::Value = serde_json::from_str(commonty_app_device::signin::BUILT_IN).unwrap_or_default();
    let has = commonty_app_device::signin::fleet();
    let mut problems = Vec::new();
    if built["usersUrl"].as_str().is_none() || has != built {
        problems.push("a build for tests: it is refused the live services' addresses".to_string());
    }
    if commonty_app_device::signin::Config::from_fleet().users_url.as_deref() != built["usersUrl"].as_str() {
        problems.push("the users service's address is not the one built in".to_string());
    }
    problems
}

pub(crate) mod web {
    include!(concat!(env!("OUT_DIR"), "/web_scripts.rs"));
}

// what `--audit` checks, from the tests' own build: CI needs no second
// build of the app for it
#[cfg(test)]
mod tests {
    #[test]
    fn the_configuration_and_pages_built_in_pass_the_audit() {
        let context = crate::context::<tauri::Wry>();
        assert_eq!(super::audit(context.config()), Vec::<String>::new());
    }

    // and a build for tests, as this one is, never passes for a member's
    #[test]
    fn a_build_for_tests_does_not_pass_the_audit() {
        assert_eq!(super::shipped().len(), 2, "{:?}", super::shipped());
    }
}

//! What a UI test (--walk, --frame-test and the others) may ask on the
//! network: this machine alone. The app calls `shut` as one starts; what
//! would ask another host after that is refused before a name is looked up,
//! noted, and turns the test red (app/tauri/src/testexit.rs).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static SHUT: AtomicBool = AtomicBool::new(false);
static ASKED: Mutex<Vec<String>> = Mutex::new(Vec::new());

pub fn shut() {
    SHUT.store(true, Ordering::SeqCst);
}

pub fn is_shut() -> bool {
    SHUT.load(Ordering::SeqCst)
}

/// The hosts outside that were asked for since
pub fn asked() -> Vec<String> {
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

/// `url` refused where only this machine may be asked
pub fn may_ask(url: &str) -> Result<(), String> {
    if !is_shut() || is_here(url) {
        return Ok(());
    }
    eprintln!("outside: a test asked for {url}");
    ASKED.lock().unwrap_or_else(|e| e.into_inner()).push(url.to_string());
    Err("only this machine is reached here".into())
}

fn is_here(url: &str) -> bool {
    let Ok(u) = url.parse::<ureq::http::Uri>() else { return false };
    matches!(u.host(), Some("localhost" | "127.0.0.1" | "::1" | "[::1]"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_this_machine_is_here() {
        for here in ["http://127.0.0.1:9/x", "http://localhost:80", "https://[::1]:4/"] {
            assert!(is_here(here), "{here}");
        }
        for away in ["https://cdn.cloudflare.steamstatic.com/a.jpg", "http://127.0.0.1@example.org/", "http://localhost.example.org/", "http://127.0.0.10/", "nothing"] {
            assert!(!is_here(away), "{away}");
        }
    }
}

//! A website shown inside a page (docs/design/pages.md, Live content), after the
//! person pressed "Show here" on its card.
//!
//! The window's own policy lets no frame load a website: mail's frame has that
//! policy too, and must not be able to leave for one. What the window may load is
//! a page of ours, served here under an address made for that one press and good
//! once. It has no script and holds one frame, the website's; its policy alone
//! names `https:`. So nothing but this command opens a way out, and only for the
//! address the person pressed on.
//!
//! The website keeps its own origin, never one of the app's, and scripts, and gets
//! nothing else: no permission, no window of its own, no referrer. That no message
//! of it reaches the window's code is shared/embed-frame.js's part.
use commonty_app_device::device::Device;
use commonty_app_device::sitting::OfSitting;
use std::time::{Duration, Instant};
use tauri::http::Response;
use tauri::utils::config::Csp;
use tauri::{AppHandle, Manager, Pattern};

/// The scheme the page with the website's frame comes from
pub const SCHEME: &str = "live";
/// From the press to the window's asking for it
const GOOD: Duration = Duration::from_secs(20);
const MOST: usize = 16;

/// The websites pressed for that the window has not asked for yet, under their
/// one-time names; gone with the sitting
#[derive(Default)]
pub struct Waiting(Vec<(String, String, Instant)>);

impl OfSitting for Waiting {
    const APP: &'static str = "pages";
}

/// Not on Android until `--frame-test` passes there: its engine runs the framework's
/// start scripts in every frame, a website's too
const HERE: bool = shown_on(std::env::consts::OS);
const fn shown_on(os: &str) -> bool {
    !matches!(os.as_bytes(), b"android")
}

const SANDBOX: &str = "allow-scripts allow-same-origin";
const NONE: &str = "camera 'none'; microphone 'none'; geolocation 'none'; clipboard-read 'none'; clipboard-write 'none'; display-capture 'none'; fullscreen 'none'; payment 'none'; autoplay 'none'";

fn origin() -> String {
    // as Tauri has a scheme's pages: http on these two
    if cfg!(any(windows, target_os = "android")) { format!("http://{SCHEME}.localhost") } else { format!("{SCHEME}://localhost") }
}

/// What the window's policy names beside the isolation frame: nothing where none is shown
fn framed(here: bool) -> String {
    if here { origin() } else { String::new() }
}

/// The website's address as the frame is to load it, if it may be shown
pub fn asked(url: &str) -> Result<String, String> {
    asked_on(HERE, url)
}
fn asked_on(here: bool, url: &str) -> Result<String, String> {
    if !here { return Err("Websites open in the browser on this device".into()); }
    Ok(Some(url).filter(|u| u.starts_with("https://") && commonty_app_pages::web_address(u)).and_then(commonty_app_pages::preview::at).ok_or("Only a website over https can be shown here")?)
}

/// The person pressed for `url`: what the window's frame is to load
pub fn open(device: &Device, url: &str) -> Result<serde_json::Value, String> {
    let url = asked(url)?;
    let src = device.this_sitting().and_then(|s| s.memory(|w: &mut Waiting| w.keep(url))).ok_or("locked")?;
    Ok(serde_json::json!({ "src": src }))
}

/// What the window asked for under the scheme
pub fn answer<R: tauri::Runtime>(app: &AppHandle<R>, path: &str) -> Response<Vec<u8>> {
    if !HERE { return page(None); }
    // (those two have no account, so no sitting)
    if crate::frametest::on() || crate::walk::on() {
        return page(crate::frametest::LIVE.lock().unwrap_or_else(|e| e.into_inner()).take(path));
    }
    page(app.state::<Device>().this_sitting().and_then(|s| s.memory(|w: &mut Waiting| w.take(path))).flatten())
}

impl Waiting {
    pub const NONE: Waiting = Waiting(Vec::new());

    pub fn keep(&mut self, url: String) -> String {
        let mut b = [0u8; 16];
        getrandom::getrandom(&mut b).expect("the system's random numbers");
        let once = hex::encode(b);
        let src = format!("{}/{once}", origin());
        self.0.retain(|(_, _, at)| at.elapsed() < GOOD);
        if self.0.len() >= MOST { self.0.remove(0); }
        self.0.push((once, url, Instant::now()));
        src
    }

    /// Once; nothing for any other name
    fn take(&mut self, path: &str) -> Option<String> {
        self.0.retain(|(_, _, at)| at.elapsed() < GOOD);
        let i = self.0.iter().position(|(once, _, _)| path.strip_prefix('/') == Some(once))?;
        Some(self.0.remove(i).1)
    }
}

fn escaped(url: &str) -> String {
    url.replace('&', "&amp;").replace('"', "&quot;").replace('\'', "&#39;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The page with the website's frame
fn page(url: Option<String>) -> Response<Vec<u8>> {
    let (status, body) = match &url {
        None => (404, String::new()),
        Some(url) => (200, format!(
            "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>html, body {{ height: 100%; margin: 0; overflow: hidden; }} iframe {{ display: block; width: 100%; height: 100%; border: 0; }}</style></head>\
             <body><iframe src=\"{}\" sandbox=\"{SANDBOX}\" allow=\"{NONE}\" referrerpolicy=\"no-referrer\"></iframe></body></html>",
            escaped(url)
        )),
    };
    // the frame test's stranger is on the loopback, which has no certificate; the
    // walk asks no website for anything
    let from = if crate::frametest::on() { "https: http://127.0.0.1:*" } else if crate::walk::on() { "'none'" } else { "https:" };
    Response::builder()
        .status(status)
        .header("content-type", "text/html; charset=utf-8")
        .header("content-security-policy", format!("default-src 'none'; style-src 'unsafe-inline'; frame-src {from}; base-uri 'none'; form-action 'none'"))
        .header("referrer-policy", "no-referrer")
        .header("cache-control", "no-store")
        .header("x-content-type-options", "nosniff")
        .body(body.into_bytes())
        .expect("a page")
}

/// What a frame in the window may load, put into its policy as the app starts:
/// the origin of Tauri's isolation frame is new in every build, so
/// tauri.conf.json cannot name it (core's `frame_src`)
pub fn allow<R: tauri::Runtime>(context: &mut tauri::Context<R>) {
    let Pattern::Isolation { schema, .. } = context.pattern() else {
        // the audit refuses such a build; no frame is let in
        return;
    };
    let isolation = if cfg!(any(windows, target_os = "android")) { format!("http://{schema}.localhost") } else { format!("{schema}://localhost") };
    let line = commonty_app_core::audit::frame_src(&isolation, &framed(HERE));
    if let Some(Csp::Policy(p)) = &mut context.config_mut().app.security.csp {
        p.push_str(&line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_frames_load_the_apps_two_pages_and_no_website() {
        let mut context = crate::context::<tauri::Wry>();
        let before = context.config().app.security.csp.as_ref().expect("a policy").to_string();
        allow(&mut context);
        let after = context.config().app.security.csp.as_ref().expect("a policy").to_string();
        let added = after.strip_prefix(&before).expect("the policy the audit read, and a line more");
        let from: Vec<&str> = added.trim_start_matches(';').split_whitespace().collect();
        assert_eq!(from.len(), 3, "{added}");
        assert_eq!(from[0], "frame-src");
        assert!(from[1].contains("isolation") && from[1].contains("localhost"), "{added}");
        assert_eq!(from[2], origin());
        assert!(!from.contains(&"https:"), "{added}");
    }

    #[test]
    fn android_shows_no_website_and_lets_no_frame_in_for_one() {
        assert!(!shown_on("android") && ["linux", "windows", "macos"].iter().all(|os| shown_on(os)));
        assert_eq!(HERE, !cfg!(target_os = "android"));
        assert!(asked_on(false, "https://example.com/").is_err() && asked_on(true, "https://example.com/").is_ok());
        assert_eq!(commonty_app_core::audit::frame_src("http://i.localhost", &framed(false)).split_whitespace().collect::<Vec<_>>(), [";", "frame-src", "http://i.localhost"]);
    }

    #[test]
    fn an_address_is_good_once_and_only_for_a_website() {
        for no in ["http://example.com/", "https://127.0.0.1/", "https://localhost/", "https://box.local/", "https://nas.lan/", "javascript:alert(1)", "tauri://localhost/", "https://example.com/a b", "example.com", ""] {
            assert!(asked(no).is_err(), "{no}");
        }
        let mut waiting = Waiting::default();
        let src = waiting.keep(asked("https://example.com/?a=1&b=\"><script>").expect("a website"));
        let path = src.strip_prefix(&origin()).expect("of the app's own scheme").to_string();
        assert_eq!(page(waiting.take("/")).status(), 404);
        assert_eq!(page(waiting.take(&format!("{path}0"))).status(), 404);
        let r = page(waiting.take(&path));
        assert_eq!(r.status(), 200);
        let policy = r.headers()["content-security-policy"].to_str().unwrap().to_string();
        assert!(policy.contains("default-src 'none'") && policy.contains("frame-src https:;") && !policy.contains("script-src"), "{policy}");
        let html = String::from_utf8(r.into_body()).unwrap();
        assert!(html.contains("src=\"https://example.com/?a=1&amp;b=&quot;&gt;&lt;script&gt;\""), "{html}");
        assert!(html.contains("sandbox=\"allow-scripts allow-same-origin\"") && html.contains("referrerpolicy=\"no-referrer\"") && html.contains("camera 'none'; microphone 'none'; geolocation 'none'; clipboard-read 'none'"), "{html}");
        assert_eq!(html.matches('<').count(), html.matches('>').count());
        assert_eq!(page(waiting.take(&path)).status(), 404, "a second time");
    }
}

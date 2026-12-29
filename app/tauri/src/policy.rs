//! Scripts carry the window's policy too (docs/design/app.md, Must hold), and
//! the check of it: `--smoke` on each system, and the walk (`ScriptPolicy`)
use std::borrow::Cow;
use tauri::http::header::{HeaderMap, HeaderValue, CONTENT_SECURITY_POLICY, CONTENT_TYPE};
use tauri::http::{Request, Response};

/// The window's policy, as the configuration has it
pub fn of(config: &tauri::Config) -> Option<HeaderValue> {
    config.app.security.csp.as_ref().and_then(|p| HeaderValue::from_str(&p.to_string()).ok())
}

/// What the window loads of the app's own, before it has it
pub fn on_answer(asked: &Request<Vec<u8>>, answer: &mut Response<Cow<'static, [u8]>>, policy: Option<&HeaderValue>) {
    with_policy(answer.headers_mut(), policy);
    if asked.uri().query() == Some("held") && (crate::smoke::on() || crate::walk::on()) {
        *answer.body_mut() = Cow::Borrowed(HELD);
    }
}

// not a picture, whose own styles it would stop
fn with_policy(headers: &mut HeaderMap, policy: Option<&HeaderValue>) {
    let script = headers.get(CONTENT_TYPE).and_then(|t| t.to_str().ok()).is_some_and(|t| t.contains("javascript"));
    if let (true, Some(p)) = (script, policy) {
        headers.entry(CONTENT_SECURITY_POLICY).or_insert_with(|| p.clone());
    }
}

// in a check alone, in place of the script asked for: says what the policy let it do
const HELD: &[u8] = br#"let made = "made";
try { new Function("return 1")(); } catch { made = "refused"; }
fetch("data:,a").then(() => "taken", () => "refused").then((taken) => postMessage(`${made}, ${taken}`));
"#;

/// Starts a worker of the app's in the page, as its screens do; `window.__held` is then what it said
pub const TRY: &str = "window.__held = ''; { const w = new Worker(new URL('shared/preview/sheets-worker.js?held', location.href), { type: 'module' }); \
    const end = (said) => { window.__held = said; w.terminate(); }; \
    w.addEventListener('message', (e) => end(String(e.data))); w.addEventListener('error', (e) => end(`it did not start: ${e.message}`)); }";
/// what it says where the policy holds
pub const HOLDS: &str = "refused, refused";

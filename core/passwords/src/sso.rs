//! Signing a Bitwarden app in (passwords.md, Keys and unlock): the SSO
//! hand-off with the PIN step, one-use codes bound to PKCE and the redirect
//! address, and the tokens the apps carry

use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::time::{Duration, Instant};

/// How long a code is good for
pub const CODE_LIFE: Duration = Duration::from_secs(60);
/// How long a sign-in waits for the person's PIN step
pub const ASK_LIFE: Duration = Duration::from_secs(300);

/// The apps that sign in, by the client id each sends
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum App {
    Browser,
    Desktop,
    Cli,
    Mobile,
}

impl App {
    pub fn from_id(id: &str) -> Option<App> {
        Some(match id {
            "browser" => App::Browser,
            "desktop" => App::Desktop,
            "cli" => App::Cli,
            "mobile" => App::Mobile,
            _ => return None,
        })
    }

    pub fn id(self) -> &'static str {
        match self {
            App::Browser => "browser",
            App::Desktop => "desktop",
            App::Cli => "cli",
            App::Mobile => "mobile",
        }
    }

    /// In words, for "Bitwarden in … wants to open your passwords"
    pub fn words(self) -> &'static str {
        match self {
            App::Browser => "the browser extension",
            App::Desktop => "the desktop app",
            App::Cli => "the command line",
            App::Mobile => "the Android app",
        }
    }
}

/// Whether `redirect` is a form the pinned clients use for `app`
/// (checked against their source, 2026-12-20)
pub fn redirect_ok(app: App, redirect: &str, base: &str) -> bool {
    let localhost = || {
        redirect.strip_prefix("http://localhost:").is_some_and(|rest| {
            let port: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
            let after = &rest[port.len()..];
            matches!(port.parse::<u16>(), Ok(8065..=8070)) && (after.is_empty() || after.starts_with('/'))
        })
    };
    match app {
        App::Browser => redirect == format!("{base}/sso-connector.html"),
        App::Desktop => redirect == "bitwarden://sso-callback" || localhost(),
        App::Cli => localhost(),
        App::Mobile => redirect == "bitwarden://sso-callback",
    }
}

/// PKCE S256: the challenge is the verifier's SHA-256, base64url without padding
pub fn pkce_ok(verifier: &str, challenge: &str) -> bool {
    // RFC 7636: 43 to 128 unreserved characters
    let ok_chars = verifier.bytes().all(|c| c.is_ascii_alphanumeric() || b"-._~".contains(&c));
    if !(43..=128).contains(&verifier.len()) || !ok_chars {
        return false;
    }
    let want = B64URL.encode(Sha256::digest(verifier.as_bytes()));
    crate::crypto::same(want.as_bytes(), challenge.as_bytes())
}

/// A sign-in waiting for the person's PIN step in the Commonty app
#[derive(Debug, Clone)]
pub struct Ask {
    pub app: App,
    pub redirect: String,
    pub challenge: String,
    pub state: String,
    pub made: Instant,
    /// set when the PIN step was done for it: the code to hand over
    pub code: Option<String>,
    pub refused: bool,
}

struct Code {
    app: App,
    redirect: String,
    challenge: String,
    made: Instant,
}

/// The sign-ins under way and the codes not yet used
#[derive(Default)]
pub struct Signins {
    asks: HashMap<String, Ask>,
    codes: HashMap<String, Code>,
}

fn token() -> String {
    B64URL.encode(crate::crypto::random::<32>())
}

#[derive(Debug, PartialEq, Eq)]
pub enum CodeError {
    Unknown,
    Late,
    Verifier,
    Redirect,
    Client,
}

impl Signins {
    /// A new sign-in from the authorize page: its id, for the page to wait on
    pub fn ask(&mut self, app: App, redirect: &str, challenge: &str, state: &str, now: Instant) -> String {
        self.asks.retain(|_, a| now.duration_since(a.made) < ASK_LIFE);
        let id = token();
        self.asks.insert(id.clone(), Ask { app, redirect: redirect.into(), challenge: challenge.into(), state: state.into(), made: now, code: None, refused: false });
        id
    }

    pub fn pending(&self, now: Instant) -> Vec<(String, App)> {
        self.asks.iter().filter(|(_, a)| a.code.is_none() && !a.refused && now.duration_since(a.made) < ASK_LIFE).map(|(id, a)| (id.clone(), a.app)).collect()
    }

    pub fn get(&self, id: &str) -> Option<&Ask> {
        self.asks.get(id)
    }

    /// The PIN step done for a sign-in: a one-use code for it
    pub fn approve(&mut self, id: &str, now: Instant) -> Option<String> {
        let a = self.asks.get_mut(id)?;
        if a.refused || now.duration_since(a.made) >= ASK_LIFE {
            return None;
        }
        let code = token();
        self.codes.insert(code.clone(), Code { app: a.app, redirect: a.redirect.clone(), challenge: a.challenge.clone(), made: now });
        a.code = Some(code.clone());
        Some(code)
    }

    pub fn refuse(&mut self, id: &str) {
        if let Some(a) = self.asks.get_mut(id) {
            a.refused = true;
        }
    }

    /// Spends a code: once, within its life, with the verifier and the
    /// redirect it was made for
    pub fn spend(&mut self, code: &str, client: &str, verifier: &str, redirect: &str, now: Instant) -> Result<App, CodeError> {
        // gone at the first try, whatever the outcome
        let c = self.codes.remove(code).ok_or(CodeError::Unknown)?;
        self.asks.retain(|_, a| a.code.as_deref() != Some(code));
        if now.duration_since(c.made) >= CODE_LIFE {
            return Err(CodeError::Late);
        }
        if App::from_id(client) != Some(c.app) {
            return Err(CodeError::Client);
        }
        if redirect != c.redirect {
            return Err(CodeError::Redirect);
        }
        if !pkce_ok(verifier, &c.challenge) {
            return Err(CodeError::Verifier);
        }
        Ok(c.app)
    }

    /// Everything forgotten: Passwords closed
    pub fn clear(&mut self) {
        self.asks.clear();
        self.codes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: &str = "https://127.0.0.1:9/abc";

    fn challenge(verifier: &str) -> String {
        B64URL.encode(Sha256::digest(verifier.as_bytes()))
    }

    #[test]
    fn redirects() {
        assert!(redirect_ok(App::Browser, "https://127.0.0.1:9/abc/sso-connector.html", BASE));
        assert!(!redirect_ok(App::Browser, "https://evil.example/sso-connector.html", BASE));
        assert!(redirect_ok(App::Desktop, "bitwarden://sso-callback", BASE));
        assert!(redirect_ok(App::Desktop, "http://localhost:8065", BASE));
        assert!(redirect_ok(App::Cli, "http://localhost:8070/", BASE));
        for bad in ["http://localhost:8064", "http://localhost:8071", "http://localhost:8065.evil.example", "http://localhost:80650", "https://localhost:8065", "http://127.0.0.1:8065"] {
            assert!(!redirect_ok(App::Cli, bad, BASE), "{bad}");
        }
        assert!(redirect_ok(App::Mobile, "bitwarden://sso-callback", BASE));
        assert!(!redirect_ok(App::Mobile, "http://localhost:8065", BASE));
    }

    // passwords.md, Threats: a replayed or stolen SSO code (`sso_code_rules`):
    // reuse, a late code, a wrong verifier, another client and a changed
    // redirect are refused
    #[test]
    fn sso_code_rules() {
        let v = "a".repeat(43);
        let redirect = "http://localhost:8065";
        let t = Instant::now();
        let mut s = Signins::default();
        let mint = |s: &mut Signins, at: Instant| {
            let id = s.ask(App::Cli, redirect, &challenge(&v), "st", at);
            s.approve(&id, at).unwrap()
        };
        let code = mint(&mut s, t);
        assert_eq!(s.spend(&code, "cli", &v, redirect, t), Ok(App::Cli));
        assert_eq!(s.spend(&code, "cli", &v, redirect, t), Err(CodeError::Unknown), "once");
        let code = mint(&mut s, t);
        assert_eq!(s.spend(&code, "cli", &v, redirect, t + CODE_LIFE), Err(CodeError::Late));
        let code = mint(&mut s, t);
        assert_eq!(s.spend(&code, "cli", &"b".repeat(43), redirect, t), Err(CodeError::Verifier));
        assert_eq!(s.spend(&code, "cli", &v, redirect, t), Err(CodeError::Unknown), "a failed try spends it");
        let code = mint(&mut s, t);
        assert_eq!(s.spend(&code, "cli", &v, "http://localhost:8066", t), Err(CodeError::Redirect));
        let code = mint(&mut s, t);
        assert_eq!(s.spend(&code, "browser", &v, redirect, t), Err(CodeError::Client));
        assert!(!pkce_ok("short", &challenge("short")));
        // a refused or stale sign-in gives no code
        let id = s.ask(App::Cli, redirect, &challenge(&v), "st", t);
        s.refuse(&id);
        assert!(s.approve(&id, t).is_none());
        let id = s.ask(App::Cli, redirect, &challenge(&v), "st", t);
        assert!(s.approve(&id, t + ASK_LIFE).is_none());
        let id = s.ask(App::Cli, redirect, &challenge(&v), "st", t);
        assert_eq!(s.pending(t).iter().filter(|(i, _)| *i == id).count(), 1);
        s.clear();
        assert!(s.pending(t).is_empty());
    }
}

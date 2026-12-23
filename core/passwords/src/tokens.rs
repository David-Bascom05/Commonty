//! The tokens the Bitwarden apps carry (passwords.md, Keys and unlock):
//! access tokens as JWTs the apps read but never check (signed here with
//! the device's token key all the same), refresh tokens as random strings,
//! and the sessions behind both, all in memory. Passwords closing ends
//! every one of them

use crate::sso::App;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD as B64URL, Engine};
use hmac::{Hmac, KeyInit, Mac};
use sha2::Sha256;
use std::collections::HashMap;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How long an access token is good for; the apps refresh five minutes
/// before it ends
pub const ACCESS_LIFE: Duration = Duration::from_secs(3600);

/// Who a token speaks for
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    pub id: String,
    pub app: App,
    /// the Bitwarden app's own device id and name, as it sent them
    pub device: String,
    pub device_name: String,
}

/// The claims an access token carries (checked against the pinned clients'
/// readers: sub, exp, email, email_verified, premium, amr, name, client_id)
pub struct Claims<'a> {
    pub user: &'a str,
    pub email: &'a str,
    pub name: &'a str,
    pub session: &'a str,
    pub client: &'a str,
    pub device: &'a str,
    pub stamp: &'a str,
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn sign(key: &[u8; 32], data: &[u8]) -> Vec<u8> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

/// An HS256 JWT for the claims, ending `life` from now
pub fn access_token(key: &[u8; 32], c: &Claims, life: Duration) -> String {
    let now = now_secs();
    let head = B64URL.encode(br#"{"alg":"HS256","typ":"JWT"}"#);
    let body = serde_json::json!({
        "nbf": now,
        "exp": now + life.as_secs(),
        "iss": "commonty-passwords",
        "sub": c.user,
        "email": c.email,
        "email_verified": true,
        "name": c.name,
        "premium": true,
        "amr": ["external"],
        "client_id": c.client,
        "device": c.device,
        "sstamp": c.stamp,
        "jti": c.session,
        "scope": ["api", "offline_access"],
    });
    let body = B64URL.encode(body.to_string());
    let sig = B64URL.encode(sign(key, format!("{head}.{body}").as_bytes()));
    format!("{head}.{body}.{sig}")
}

/// The session id (jti) of a token this key signed and that has not ended
pub fn check(key: &[u8; 32], token: &str) -> Option<String> {
    let mut parts = token.split('.');
    let (head, body, sig) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let want = sign(key, format!("{head}.{body}").as_bytes());
    let got = B64URL.decode(sig).ok()?;
    if got.len() != want.len() || got.iter().zip(&want).fold(0u8, |a, (x, y)| a | (x ^ y)) != 0 {
        return None;
    }
    let claims: serde_json::Value = serde_json::from_slice(&B64URL.decode(body).ok()?).ok()?;
    if claims["exp"].as_u64()? <= now_secs() {
        return None;
    }
    claims["jti"].as_str().map(str::to_string)
}

/// The sessions open now and their refresh tokens
#[derive(Default)]
pub struct Sessions {
    sessions: HashMap<String, Session>,
    refresh: HashMap<String, String>,
}

fn random_token() -> String {
    B64URL.encode(crate::crypto::random::<32>())
}

impl Sessions {
    /// A new session: its id and its refresh token
    pub fn open(&mut self, app: App, device: &str, device_name: &str) -> (Session, String) {
        let s = Session { id: random_token(), app, device: device.to_string(), device_name: device_name.to_string() };
        let refresh = random_token();
        self.refresh.insert(refresh.clone(), s.id.clone());
        self.sessions.insert(s.id.clone(), s.clone());
        (s, refresh)
    }

    pub fn get(&self, id: &str) -> Option<&Session> {
        self.sessions.get(id)
    }

    /// A refresh token spent for a new one (each is good once)
    pub fn refresh(&mut self, token: &str) -> Option<(Session, String)> {
        let id = self.refresh.remove(token)?;
        let s = self.sessions.get(&id)?.clone();
        let next = random_token();
        self.refresh.insert(next.clone(), id);
        Some((s, next))
    }

    pub fn list(&self) -> Vec<Session> {
        let mut v: Vec<Session> = self.sessions.values().cloned().collect();
        v.sort_by(|a, b| a.device_name.cmp(&b.device_name));
        v
    }

    /// One session ended (Settings, Passwords, Sign out)
    pub fn end(&mut self, id: &str) {
        self.sessions.remove(id);
        self.refresh.retain(|_, s| s != id);
    }

    /// Every session ended: Passwords closed
    pub fn clear(&mut self) {
        self.sessions.clear();
        self.refresh.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims<'a>(session: &'a str) -> Claims<'a> {
        Claims { user: "u", email: "ana@commonty.org", name: "Ana", session, client: "browser", device: "d", stamp: "s" }
    }

    #[test]
    fn tokens_check() {
        let key = crate::crypto::random::<32>();
        let t = access_token(&key, &claims("abc"), ACCESS_LIFE);
        assert_eq!(check(&key, &t).as_deref(), Some("abc"));
        let body: serde_json::Value = serde_json::from_slice(&B64URL.decode(t.split('.').nth(1).unwrap()).unwrap()).unwrap();
        for field in ["sub", "exp", "email", "email_verified", "premium", "amr", "client_id"] {
            assert!(!body[field].is_null(), "{field}");
        }
        // another key, an altered body, an ended token: refused
        assert!(check(&crate::crypto::random::<32>(), &t).is_none());
        let mut parts: Vec<String> = t.split('.').map(str::to_string).collect();
        parts[1] = B64URL.encode(br#"{"jti":"abc","exp":99999999999}"#);
        assert!(check(&key, &parts.join(".")).is_none());
        assert!(check(&key, &access_token(&key, &claims("abc"), Duration::ZERO)).is_none());
        assert!(check(&key, "a.b").is_none());
    }

    #[test]
    fn refresh_once() {
        let mut s = Sessions::default();
        let (session, r1) = s.open(App::Browser, "dev", "Firefox");
        let (again, r2) = s.refresh(&r1).unwrap();
        assert_eq!(again, session);
        assert!(s.refresh(&r1).is_none(), "each refresh token is good once");
        s.end(&session.id);
        assert!(s.refresh(&r2).is_none() && s.get(&session.id).is_none());
    }
}

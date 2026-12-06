//! Installed-client transport for unlinkable ownership/anonymous quota work.
//! Arti builds a fresh isolated client for each HTTP request. Only an encrypted
//! Tor stream reaches the users host; this module has no direct HTTP fallback,
//! cookie jar, account authentication header or redirect following.
use crate::transport::{Answer, Transport};
use arti_client::TorClient;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{body::Bytes, Request};
use hyper_util::rt::TokioIo;
use std::{path::Path, sync::{Arc, mpsc}, time::Duration};
use tokio_util::compat::FuturesAsyncReadCompatExt;
use tor_rtcompat::PreferredRuntime;

const ANSWER_MAX: usize = 64 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(180);
const WINDOW_SECONDS: u64 = 30;
fn window_delay(seconds: u64) -> u64 { (WINDOW_SECONDS - seconds % WINDOW_SECONDS) % WINDOW_SECONDS }
struct ConnectionTask(tokio::task::JoinHandle<()>);
impl Drop for ConnectionTask { fn drop(&mut self) { self.0.abort(); } }
pub const ENROLLMENT_PAD: usize = 600_000;

struct Work { host: String, method: String, path: String, body: Vec<u8>, answer: mpsc::SyncSender<Result<Answer, String>> }

pub struct Anonymous {
    sender: tokio::sync::mpsc::Sender<Work>,
    host: String,
}

fn host(base: &str) -> Result<String, String> {
    let uri: hyper::Uri = base.parse().map_err(|_| "invalid privacy destination")?;
    if uri.scheme_str() != Some("https") || uri.port_u16().is_some_and(|p| p != 443)
        || uri.path_and_query().is_some_and(|p| p.as_str() != "/") {
        return Err("privacy destination must be an HTTPS origin on port 443".into());
    }
    let authority = uri.authority().ok_or("privacy destination has no host")?;
    let h = uri.host().ok_or("privacy destination has no host")?;
    if authority.as_str().contains('@') || h.parse::<std::net::IpAddr>().is_ok() || h == "localhost" || !h.contains('.') {
        return Err("privacy transport requires the pinned public service hostname".into());
    }
    Ok(h.into())
}

fn path_allowed(method: &str, path: &str) -> bool {
    // Keep named account/admin operations on their separately authenticated
    // transport. No caller-supplied absolute URL can escape the pinned host.
    if method == "GET" { return path.starts_with("/v1/log?") && !path.contains('#'); }
    method == "POST" && matches!(path, "/v1/fleet/parameters" | "/v1/fleet/checkpoint" | "/v1/fleet/challenge" |
        "/v1/fleet/apply" | "/v1/fleet/authorize" | "/v1/fleet/box-authorize" | "/v1/fleet/lifecycle" | "/v1/fleet/quota/keys" | "/v1/fleet/quota/redeem" | "/v1/fleet/quota/refund")
}

fn ci_body(method: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let cap = match (method, path) {
        ("POST", "/v2/client") => 64 * 1024,
        ("GET", "/v1/ci/transport") if body.is_empty() => return Ok(Vec::new()),
        ("POST", "/v1/ci/stage" | "/v1/ci/blob-store" | "/v1/ci/blob-read") => 4 * 1024 * 1024,
        _ => return Err("unknown anonymous CI operation".into()),
    };
    if body.len() > cap { return Err("anonymous CI request exceeds route capacity".into()); }
    // Stage is an authenticated ciphertext, whose bytes must not be changed.
    if path == "/v1/ci/stage" { return Ok(body.to_vec()); }
    serde_json::from_slice::<serde_json::Value>(body).map_err(|_| "anonymous CI request must be JSON")?;
    let size = body.len().max(1).div_ceil(4096) * 4096;
    if size > cap { return Err("anonymous CI padding exceeds route capacity".into()); }
    let mut out = body.to_vec(); out.resize(size, b' '); Ok(out)
}

fn ci_body(method: &str, path: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let cap = match (method, path) {
        ("POST", "/v2/client") => 64 * 1024,
        ("GET", "/v1/ci/transport") if body.is_empty() => return Ok(Vec::new()),
        ("POST", "/v1/ci/stage" | "/v1/ci/blob-store" | "/v1/ci/blob-read") => 4 * 1024 * 1024,
        _ => return Err("unknown anonymous CI operation".into()),
    };
    if body.len() > cap { return Err("anonymous CI request exceeds route capacity".into()); }
    // Stage is an authenticated ciphertext, whose bytes must not be changed.
    if path == "/v1/ci/stage" { return Ok(body.to_vec()); }
    serde_json::from_slice::<serde_json::Value>(body).map_err(|_| "anonymous CI request must be JSON")?;
    let size = body.len().max(1).div_ceil(4096) * 4096;
    if size > cap { return Err("anonymous CI padding exceeds route capacity".into()); }
    let mut out = body.to_vec(); out.resize(size, b' '); Ok(out)
}

fn padded(path: &str, body: &[u8]) -> Result<Vec<u8>, String> {
    let size = if matches!(path, "/v1/fleet/apply" | "/v1/enroll") { ENROLLMENT_PAD } else { body.len().max(1).div_ceil(4096) * 4096 };
    let cap = if path.starts_with("/v1/fleet/quota/") { commonty_accounts_worker::quota::REQUEST_MAX } else { ENROLLMENT_PAD };
    if body.len() > cap || size > cap { return Err("anonymous request exceeds its fixed capacity".into()); }
    let mut out = body.to_vec(); out.resize(size, b' '); Ok(out)
}

impl Anonymous {
    /// State and caches live only under this app data directory. Construction
    /// never contacts Tor; bootstrap happens on the first requested operation.
    pub fn new(base: &str, app_data: &Path) -> Result<Self, String> {
        let host = host(base)?;
        let state = app_data.join("ownership-tor/state"); let cache = app_data.join("ownership-tor/cache");
        let config = arti_client::config::TorClientConfigBuilder::from_directories(state, cache).build().map_err(|e| e.to_string())?;
        let (sender, mut receiver) = tokio::sync::mpsc::channel::<Work>(4);
        std::thread::Builder::new().name("ownership-tor".into()).spawn(move || {
            let runtime = match tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() {
                Ok(r) => r, Err(_) => return,
            };
            runtime.block_on(async {
                let mut client: Option<Arc<TorClient<PreferredRuntime>>> = None;
                while let Some(work) = receiver.recv().await {
                    let result = tokio::time::timeout(WAIT, async {
                        if work.path == "/v1/fleet/apply" {
                            let clock = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|_| "privacy clock is invalid")?.as_secs();
                            tokio::time::sleep(Duration::from_secs(window_delay(clock))).await;
                        }
                        if client.is_none() {
                            client = Some(TorClient::create_bootstrapped(config.clone()).await.map_err(|e| format!("privacy network is unavailable: {e}"))?);
                        }
                        request(client.as_ref().ok_or("privacy network not initialized")?, &work.host, &work).await
                    }).await.unwrap_or_else(|_| Err("privacy request timed out; no direct fallback was attempted".into()));
                    let _ = work.answer.send(result);
                }
            });
            runtime.shutdown_timeout(Duration::from_secs(5));
        }).map_err(|e| e.to_string())?;
        Ok(Self { sender, host })
    }
    /// The caller must independently authenticate/pin the controller or target
    /// origin before calling. Route validation is not evidence of box identity.
    pub fn ci_request(&self, origin: &str, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        self.send(host(origin)?, method, path, ci_body(method, path, body)?)
    }
    fn send(&self, host: String, method: &str, path: &str, body: Vec<u8>) -> Result<Answer, String> {
        let (answer, receiver) = mpsc::sync_channel(1);
        self.sender.try_send(Work { host, method: method.into(), path: path.into(), body, answer }).map_err(|_| "privacy transport is busy or unavailable")?;
        receiver.recv_timeout(WAIT + Duration::from_secs(5)).map_err(|_| "privacy transport did not answer")?
    }
}

async fn request(client: &TorClient<PreferredRuntime>, host: &str, work: &Work) -> Result<Answer, String> {
    let isolated = client.isolated_client();
    // The hostname is resolved by the Tor exit, never by the local resolver.
    let stream = isolated.connect((host, 443)).await.map_err(|e| format!("privacy route failed: {e}"))?;
    let roots = rustls::RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    // The existing app and Arti both use ring; select it explicitly rather
    // than allowing process-global provider selection to change TLS behavior.
    #[allow(deprecated)] // rustls 0.23.48 marks ring non-PQ, not unsupported.
    let provider = rustls::crypto::ring::default_provider();
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(provider))
        .with_safe_default_protocol_versions().map_err(|e| e.to_string())?.with_root_certificates(roots).with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from(host.to_string()).map_err(|_| "invalid TLS host")?;
    let stream = tokio_rustls::TlsConnector::from(Arc::new(tls)).connect(name, stream.compat()).await.map_err(|e| format!("privacy destination authentication failed: {e}"))?;
    let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream)).await.map_err(|e| e.to_string())?;
    let _connection = ConnectionTask(tokio::spawn(async move { let _ = connection.await; }));
    let req = Request::builder().method(work.method.as_str()).uri(&work.path)
        .header("host", host).header("content-type", if work.path == "/v1/ci/stage" { "application/octet-stream" } else { "application/json" }).header("connection", "close")
        .body(Full::new(Bytes::copy_from_slice(&work.body))).map_err(|e| e.to_string())?;
    let response = sender.send_request(req).await.map_err(|e| e.to_string())?;
    let status = response.status().as_u16();
    let bytes = Limited::new(response.into_body(), ANSWER_MAX).collect().await.map_err(|e| e.to_string())?.to_bytes().to_vec();
    if (300..400).contains(&status) { return Err("privacy destination redirect refused".into()); }
    Ok(Answer { status, body: bytes })
}

impl Transport for Anonymous {
    fn ci_request(&self, origin: &str, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        Anonymous::ci_request(self, origin, method, path, body)
    }
    fn call(&self, method: &str, path: &str, body: &[u8]) -> Result<Answer, String> {
        if !path_allowed(method, path) { return Err("named or unknown operation cannot use ownership transport".into()); }
        let body = if method == "GET" { Vec::new() } else { padded(path, body)? };
        self.send(self.host.clone(), method, path, body)
    }
    fn pairing(&self, endpoint: &str, body: &[u8]) -> Result<Answer, String> {
        let base = endpoint.strip_suffix("/v1/enroll").ok_or("pairing code must name its exact enrollment endpoint")?;
        let host = host(base)?;
        self.send(host, "POST", "/v1/enroll", padded("/v1/enroll", body)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ci_routes_preserve_ciphertext_and_enforce_exact_bounded_operations() {
        let ciphertext = [0, 255, 32, 13, 10];
        assert_eq!(ci_body("POST", "/v1/ci/stage", &ciphertext).unwrap(), ciphertext);
        let json = ci_body("POST", "/v2/client", b"{}").unwrap();
        assert_eq!(json.len(), 4096);
        assert!(serde_json::from_slice::<serde_json::Value>(&json).is_ok());
        assert!(ci_body("POST", "/v2/client", &vec![b' '; 65537]).is_err());
        assert!(ci_body("POST", "/v1/ci/stage", &vec![0; 4 * 1024 * 1024 + 1]).is_err());
        assert!(ci_body("GET", "/v1/ci/transport", b"{}").is_err());
        for path in ["/v2/client?extra=1", "/v1/ci/stage/../admin", "https://evil.invalid/v2/client", "/v1/batch"] {
            assert!(ci_body("POST", path, b"{}").is_err());
        }
        assert!(ci_body("POST", "/v1/ci/blob-store", &ciphertext).is_err());
        assert!(ci_body("GET", "/v1/ci/transport", b"").unwrap().is_empty());
    }
    #[test]
    fn anonymous_route_is_fixed_padded_and_has_no_named_or_redirect_escape() {
        assert_eq!(host("https://users.commonty.org").unwrap(), "users.commonty.org");
        for bad in ["http://users.commonty.org", "https://127.0.0.1", "https://user@users.commonty.org", "https://users.commonty.org/other", "https://users.commonty.org:8443"] { assert!(host(bad).is_err()); }
        assert!(!path_allowed("POST", "/v1/batch"));
        assert!(!path_allowed("POST", "/v1/fleet/records"));
        assert!(!path_allowed("GET", "https://other.invalid/v1/log?from=0"));
        let a = padded("/v1/fleet/apply", br#"{"proof":"short"}"#).unwrap();
        let b = padded("/v1/fleet/apply", br#"{"proof":"a different length"}"#).unwrap();
        assert_eq!(a.len(), ENROLLMENT_PAD); assert_eq!(b.len(), a.len());
        assert!(serde_json::from_slice::<serde_json::Value>(&a).is_ok());
        assert!(padded("/v1/fleet/apply", &vec![0; ENROLLMENT_PAD + 1]).is_err());
        assert_eq!(window_delay(0), 0); assert_eq!(window_delay(1), 29); assert_eq!(window_delay(59), 1);
    }
}

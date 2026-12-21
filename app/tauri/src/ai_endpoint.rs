//! The OpenAI-compatible endpoint (docs/design/ai.md, API): Settings, AI,
//! "Let apps on this computer use AI", off by default. On, the app serves
//! `http://127.0.0.1:<port>/v1` for programs of this user: loopback only,
//! the other end's user checked with the kernel, `Host` checked, nothing a
//! web page can reach (no CORS, a page's request refused), and a key in
//! every request. A model endpoint only: no Commonty data and no tools of
//! ours. Each answer carries its provenance in `commonty.provenance` and
//! the `Commonty-Ran-On` header. Linux first, as the loopback services are.
use crate::ai::{candidates, AppRunner, Https};
use crate::device::{now, Device};
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Method, Uri};
use axum::response::Response;
use commonty_ai::engine::{self, Ask};
use commonty_ai::openai;
use commonty_ai::route::Limit;
use commonty_ai::runtime::backend::{Event, Flow, ToolCall};
use serde_json::{json, Value};
use std::net::SocketAddr;
use tauri::{AppHandle, Manager};

pub const OFFERED: bool = cfg!(target_os = "linux");
/// The port asked for first, so a program set up once keeps working
pub const PORT: u16 = 41414;

pub struct Running {
    pub port: u16,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

pub fn set(app: &AppHandle, on: bool) -> Result<Value, String> {
    let ai = app.state::<crate::ai::Ai>();
    let mut ep = ai.endpoint.lock().unwrap_or_else(|e| e.into_inner());
    if !on {
        *ep = None;
        return Ok(json!({ "port": null }));
    }
    if !OFFERED {
        return Err("apps on this computer use AI on Linux first".into());
    }
    if let Some(r) = ep.as_ref() {
        return Ok(json!({ "port": r.port }));
    }
    let listener = std::net::TcpListener::bind(("127.0.0.1", PORT)).or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0))).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = app.clone();
    std::thread::spawn(move || {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() else { return };
        rt.block_on(async move {
            let Ok(l) = tokio::net::TcpListener::from_std(listener) else { return };
            let router = axum::Router::new().fallback(serve).with_state((handle, port));
            let svc = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(l, svc).with_graceful_shutdown(async { let _ = rx.await; }).await;
        });
    });
    *ep = Some(Running { port, stop: Some(tx) });
    Ok(json!({ "port": port }))
}

fn reply(status: u16, body: Value) -> Response {
    Response::builder()
        .status(status)
        .header("content-type", "application/json")
        .header("cache-control", "no-store")
        .body(Body::from(body.to_string()))
        .unwrap_or_default()
}

fn err(status: u16, msg: &str) -> Response {
    let (s, v) = openai::error(status, msg);
    reply(s, v)
}

/// The uid that owns the other end of a loopback TCP connection, from the
/// kernel's own table
#[cfg(target_os = "linux")]
pub fn peer_uid(peer: SocketAddr, local_port: u16) -> Option<u32> {
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        let Ok(text) = std::fs::read_to_string(table) else { continue };
        for line in text.lines().skip(1) {
            let f: Vec<&str> = line.split_whitespace().collect();
            if f.len() < 8 {
                continue;
            }
            let port = |a: &str| a.rsplit_once(':').and_then(|(_, p)| u16::from_str_radix(p, 16).ok());
            // the program's own socket: its local port is the peer's, its remote ours
            if port(f[1]) == Some(peer.port()) && port(f[2]) == Some(local_port) {
                return f[7].parse().ok();
            }
        }
    }
    None
}

#[cfg(target_os = "linux")]
fn same_user(peer: SocketAddr, local_port: u16) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    peer.ip().is_loopback() && me.is_some() && peer_uid(peer, local_port) == me
}

#[cfg(not(target_os = "linux"))]
fn same_user(_: SocketAddr, _: u16) -> bool {
    false
}

async fn serve(State((app, port)): State<(AppHandle, u16)>, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    if !openai::host_ok(h("host").unwrap_or(""), port) || openai::from_a_page(h("origin"), h("sec-fetch-site")) {
        return err(403, "not for web pages");
    }
    if !same_user(peer, port) {
        return err(403, "only programs of this computer's user");
    }
    let presented = h("authorization").and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("").trim().to_string();
    let path = uri.path().to_string();
    let app2 = app.clone();
    let found = tokio::task::spawn_blocking(move || {
        let d = app2.state::<Device>();
        d.session()?;
        let keys = d.ai_apps();
        openai::find(&keys, &presented).cloned()
    })
    .await
    .ok()
    .flatten();
    let Some(key) = found else { return err(401, "a Commonty app key is needed (Settings, AI, Apps), or Commonty is locked") };
    match (method.as_str(), path.as_str()) {
        ("GET", "/v1/models") => {
            let app2 = app.clone();
            let limit = key.limit.clone();
            let ids = tokio::task::spawn_blocking(move || models_for(&app2, &limit)).await.unwrap_or_default();
            reply(200, openai::models(&ids))
        }
        ("POST", "/v1/chat/completions") => chat(app, key, &body).await,
        ("POST", "/v1/embeddings") => err(503, "no embedding model is reachable on this key's routes yet"),
        ("POST", "/v1/completions") => err(404, "use /v1/chat/completions"),
        _ => err(404, "not an endpoint here"),
    }
}

fn models_for(app: &AppHandle, limit: &Limit) -> Vec<String> {
    let d = app.state::<Device>();
    let Some(id) = limit.provider.as_ref() else { return vec![] };
    let Some(key) = d.ai_keys().into_iter().find(|k| &k.id == id) else { return vec![] };
    let Ok(req) = commonty_ai::provider::models_request(&key) else { return vec![] };
    let Ok((200, mut body)) = commonty_ai::provider::Http::send(&Https, &req) else { return vec![] };
    let mut text = Vec::new();
    let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut body, 4 << 20), &mut text);
    commonty_ai::provider::parse_models(&text)
}

async fn chat(app: AppHandle, key: openai::AppKey, body: &[u8]) -> Response {
    let req = match openai::parse_chat(body) {
        Ok(r) => r,
        Err(e) => return err(400, &e.0),
    };
    if key.limit.provider.is_none() {
        return err(503, "no model is reachable on this key's routes yet: give the key a provider in Settings, AI, Apps");
    }
    if req.model == openai::AUTO {
        return err(400, "name one of the provider's models");
    }
    let id = format!("chatcmpl-{}", commonty_ai::chat::new_id());
    let created = now();
    let model = req.model.clone();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<String, String>>(64);
    let stream = req.stream;
    let (id2, model2) = (id.clone(), model.clone());
    tokio::task::spawn_blocking(move || {
        let d = app.state::<Device>();
        let keys = d.ai_keys();
        let settings = d.ai_settings();
        let cands = candidates(&keys, &model2);
        let runner = AppRunner { keys: &keys, http: &Https };
        let ask = Ask { settings: &settings, limit: &key.limit, candidates: &cands, max_wait: 60.0, messages: req.messages, passages: vec![], tools: req.tools, limits: req.limits };
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let r = engine::answer(ask, &runner, &mut |e| {
            let piece = match &e {
                Event::Text { text: t } => {
                    text.push_str(t);
                    Some(openai::chunk(&id2, &model2, created, Some(t), None, None))
                }
                Event::ToolCall { call } => {
                    calls.push(call.clone());
                    Some(openai::chunk(&id2, &model2, created, None, Some((calls.len() - 1, call)), None))
                }
                _ => None,
            };
            match piece {
                Some(p) if stream && tx.blocking_send(Ok(p)).is_err() => Flow::Stop,
                _ => Flow::Go,
            }
        });
        let out = match r {
            Ok(a) => {
                let prov = serde_json::to_value(&a.provenance).unwrap_or_default();
                if stream {
                    Ok(openai::chunk(&id2, &model2, created, None, None, Some(a.done.finish)) + &openai::stream_end(&id2, &model2, created, a.done.usage, &prov))
                } else {
                    Ok(openai::completion(&id2, &model2, created, &text, &calls, a.done.finish, a.done.usage, &prov).to_string())
                }
            }
            Err(e) => Err(e.to_string()),
        };
        let _ = tx.blocking_send(out);
        let mut apps = d.ai_apps();
        for k in apps.iter_mut().filter(|k| k.id == key.id) {
            k.last_used = Some(now());
        }
        let _ = d.ai_keep_apps(&apps);
    });
    if !stream {
        return match rx.recv().await {
            Some(Ok(body)) => Response::builder().status(200).header("content-type", "application/json").header("commonty-ran-on", "provider").body(Body::from(body)).unwrap_or_default(),
            Some(Err(e)) => err(502, &e),
            None => err(502, "the answer stopped"),
        };
    }
    let s = futures_util::stream::unfold(rx, |mut rx| async move {
        let item = rx.recv().await?;
        let chunk = match item {
            Ok(s) => s,
            Err(e) => format!("data: {}\n\n", json!({ "error": { "message": e } })),
        };
        Some((Ok::<_, std::io::Error>(chunk), rx))
    });
    Response::builder()
        .status(200)
        .header("content-type", "text/event-stream")
        .header("cache-control", "no-store")
        .header("commonty-ran-on", "provider")
        .body(Body::from_stream(s))
        .unwrap_or_default()
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    #[test]
    fn the_kernel_names_the_user_at_the_other_end() {
        use std::os::unix::fs::MetadataExt;
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
        let (_s, peer) = l.accept().unwrap();
        let me = std::fs::metadata("/proc/self").unwrap().uid();
        assert_eq!(peer_uid(peer, port), Some(me));
        assert!(same_user(peer, port));
        drop(c);
    }
}

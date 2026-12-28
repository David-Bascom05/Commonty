//! The OpenAI-compatible endpoint (docs/design/ai.md, API): AI, Settings,
//! "Let programs use AI", off by default. On, the app serves
//! `http://127.0.0.1:<port>/v1` for programs of this user: loopback only,
//! the other end's user checked with the kernel, `Host` checked, nothing a
//! web page can reach (no CORS, a page's request refused), and a key in
//! every request. A model endpoint only: no Commonty data and no tools of
//! ours. Each answer carries its provenance in `commonty.provenance` and
//! the `Commonty-Ran-On` header. Linux first, as the loopback services are.
use crate::{Begun, ai, candidates, held, here_first, load_path, this_device, AiDevice, AppRunner, Https, APP};
use commonty_app_device::device::{now, Device};
use commonty_app_device::sitting::Sitting;
use axum::body::Body;
use axum::extract::{ConnectInfo, State};
use axum::http::{HeaderMap, Method, Uri};
use axum::response::Response;
use commonty_ai::engine::{self, Ask};
use commonty_ai::keep::Loaded;
use commonty_ai::openai;
use commonty_ai::route::{self, Candidate, Limit, Settings};
use commonty_ai::runtime::backend::{Event, Flow, ToolCall};
use serde_json::{json, Value};
use std::net::SocketAddr;

pub const OFFERED: bool = cfg!(target_os = "linux");
/// The port asked for first, so a program set up once keeps working
pub const PORT: u16 = 41414;
/// Seconds a program's answer may wait to begin
const MAX_WAIT: f64 = 60.0;

pub struct Running {
    pub port: u16,
    /// closed when this sitting ends
    pub(crate) sitting: Begun,
    stop: Option<tokio::sync::oneshot::Sender<()>>,
}

impl Drop for Running {
    fn drop(&mut self) {
        if let Some(s) = self.stop.take() {
            let _ = s.send(());
        }
    }
}

/// The person's switch: this account's, on this device. A lock closes the
/// address and leaves the switch; no other account and no other device of this
/// one opens it by that
fn switch(d: &Device) -> Result<String, String> {
    Ok(format!("ai/programs/{}", this_device(d)?))
}

/// Of two copies, off wins
fn wanted(d: &Device) -> Loaded<bool> {
    match switch(d) {
        Ok(n) => load_path(d, &n, |b| serde_json::from_slice(b).ok(), |a, b| a && b),
        Err(_) => Loaded::Unreadable,
    }
}

pub fn go_on(device: &Device) {
    let _turn = held(&ai().switching);
    if wanted(device).for_view(false) {
        if let Err(e) = open(device) {
            eprintln!("AI: the address for programs did not open again: {e}");
        }
    }
}

/// The port open in this sitting
pub(crate) fn port(device: &Device) -> Option<u16> {
    let now = Begun::now(device).ok()?;
    held(&ai().endpoint).as_ref().filter(|r| r.sitting == now).map(|r| r.port)
}

pub fn set(device: &Device, on: bool) -> Result<Value, String> {
    let _turn = held(&ai().switching);
    let port = if on {
        Some(open(device)?)
    } else {
        *held(&ai().endpoint) = None;
        None
    };
    // never turned on, there is nothing to turn off
    if on || wanted(device).for_write(false)? {
        let kept = switch(device).and_then(|n| device.ai_write(&n, if on { b"true" } else { b"false" }));
        if let Err(e) = kept {
            *held(&ai().endpoint) = None;
            return Err(e);
        }
    }
    Ok(json!({ "port": port }))
}

fn open(device: &Device) -> Result<u16, String> {
    if !device.ai_settings().on {
        return Err("Turn AI on first".into());
    }
    let sitting = Begun::now(device)?;
    if !OFFERED {
        return Err("apps on this computer use AI on Linux first".into());
    }
    let mut ep = held(&ai().endpoint);
    if let Some(r) = ep.as_ref().filter(|r| r.sitting == sitting) {
        return Ok(r.port);
    }
    // one of a sitting that is over
    *ep = None;
    let listener = std::net::TcpListener::bind(("127.0.0.1", PORT)).or_else(|_| std::net::TcpListener::bind(("127.0.0.1", 0))).map_err(|e| e.to_string())?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let (tx, rx) = tokio::sync::oneshot::channel::<()>();
    let handle = device.clone();
    // begun for this sitting: never while locked (the device's `behind`); each request asks the device again
    let begun = device.behind(APP, move |_| {
        let Ok(rt) = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build() else { return };
        rt.block_on(async move {
            let Ok(l) = tokio::net::TcpListener::from_std(listener) else { return };
            let router = axum::Router::new().fallback(serve).with_state((handle, port));
            let svc = router.into_make_service_with_connect_info::<SocketAddr>();
            let _ = axum::serve(l, svc).with_graceful_shutdown(async { let _ = rx.await; }).await;
        });
    });
    if !begun {
        return Err("Commonty is locked".into());
    }
    *ep = Some(Running { port, sitting, stop: Some(tx) });
    Ok(port)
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

/// An address as the kernel's TCP tables write it: the IPv4 or IPv6
/// address in 32-bit words of host order, in hex, then the port
#[cfg(target_os = "linux")]
fn table_addr(a: SocketAddr) -> String {
    let words: Vec<u32> = match a.ip() {
        std::net::IpAddr::V4(v) => vec![u32::from_ne_bytes(v.octets())],
        std::net::IpAddr::V6(v) => v.octets().chunks(4).map(|c| u32::from_ne_bytes([c[0], c[1], c[2], c[3]])).collect(),
    };
    let ip: String = words.iter().map(|w| format!("{w:08X}")).collect();
    format!("{ip}:{:04X}", a.port())
}

/// The uid owning the program's own end of the connection `peer` ->
/// `ours`, from one of the kernel's TCP tables: the whole four-tuple must
/// match, the connection must be established, and exactly one line may
/// match, or nobody is credited
#[cfg(target_os = "linux")]
fn owner_in(table: &str, peer: SocketAddr, ours: SocketAddr) -> Result<Option<u32>, ()> {
    let (them, us) = (table_addr(peer), table_addr(ours));
    let mut found = None;
    for line in table.lines().skip(1) {
        let f: Vec<&str> = line.split_whitespace().collect();
        if f.len() < 8 {
            continue;
        }
        // the program's socket: its local end is the peer, its remote end us; 01 is ESTABLISHED
        if f[1].eq_ignore_ascii_case(&them) && f[2].eq_ignore_ascii_case(&us) && f[3] == "01" {
            let uid = f[7].parse::<u32>().map_err(|_| ())?;
            // the kernel hands the table out in pieces, so one row can come twice: the same user is one row
            if found.is_some_and(|had| had != uid) {
                return Err(());
            }
            found = Some(uid);
        }
    }
    Ok(found)
}

/// The uid that owns the other end of a loopback TCP connection to `ours`. The tables are read
/// in pieces while other connections come and go, so a row can be missed: when none is found they
/// are read again, for about 100 ms at most; two users for one connection is a refusal at once
#[cfg(target_os = "linux")]
fn peer_uid(peer: SocketAddr, ours: SocketAddr) -> Option<u32> {
    let until = std::time::Instant::now() + std::time::Duration::from_millis(100);
    loop {
        match peer_uid_once(peer, ours) {
            Ok(Some(uid)) => return Some(uid),
            Err(()) => return None,
            Ok(None) if std::time::Instant::now() < until => std::thread::sleep(std::time::Duration::from_millis(5)),
            Ok(None) => return None,
        }
    }
}

/// One reading of both tables: the user, none found, or a refusal (two users)
#[cfg(target_os = "linux")]
fn peer_uid_once(peer: SocketAddr, ours: SocketAddr) -> Result<Option<u32>, ()> {
    let mut found = None;
    for v6 in [false, true] {
        // the kernel's own tables: a table that cannot be read is no row
        let text = if v6 { std::fs::read_to_string("/proc/net/tcp6") } else { std::fs::read_to_string("/proc/net/tcp") };
        let Ok(text) = text else { continue };
        match owner_in(&text, peer, ours)? {
            Some(uid) if found.is_some_and(|had| had != uid) => return Err(()),
            Some(uid) => found = Some(uid),
            None => {}
        }
    }
    Ok(found)
}

#[cfg(target_os = "linux")]
pub(crate) fn same_user(peer: SocketAddr, local_port: u16) -> bool {
    use std::os::unix::fs::MetadataExt;
    let me = std::fs::metadata("/proc/self").map(|m| m.uid()).ok();
    let ours = SocketAddr::from(([127, 0, 0, 1], local_port));
    peer.ip().is_loopback() && me.is_some() && peer_uid(peer, ours) == me
}

/// Not known here
#[cfg(not(target_os = "linux"))]
fn same_user(_: SocketAddr, _: u16) -> bool {
    false
}

/// Work for this sitting on a thread of its own (the device's `behind`), its answer awaited: it is not
/// begun while locked, so a request then finds nothing
async fn behind<T: Send + 'static>(d: &Device, f: impl FnOnce(&Device) -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = tokio::sync::oneshot::channel();
    if !d.behind(APP, move |s| drop(tx.send(f(s.device())))) {
        return None;
    }
    rx.await.ok()
}

async fn serve(State((app, port)): State<(Device, u16)>, ConnectInfo(peer): ConnectInfo<SocketAddr>, method: Method, uri: Uri, headers: HeaderMap, body: axum::body::Bytes) -> Response {
    let h = |k: &str| headers.get(k).and_then(|v| v.to_str().ok());
    if !openai::host_ok(h("host").unwrap_or(""), port) || openai::from_a_page(h("origin"), h("sec-fetch-site")) {
        return err(403, "not for web pages");
    }
    if !same_user(peer, port) {
        return err(403, "only programs of this computer's user");
    }
    let presented = h("authorization").and_then(|a| a.strip_prefix("Bearer ")).unwrap_or("").trim().to_string();
    let path = uri.path().to_string();
    let found = behind(&app, move |d| {
        d.session()?;
        let keys = d.ai_apps();
        openai::find(&keys, &presented).cloned()
    })
    .await
    .flatten();
    let Some(key) = found else { return err(401, "a Commonty app key is needed (AI, Settings), or Commonty is locked") };
    match (method.as_str(), path.as_str()) {
        ("GET", "/v1/models") => {
            let limit = key.limit.clone();
            let ids = behind(&app, move |d| models_for(d, &limit)).await.unwrap_or_default();
            reply(200, openai::models(&ids))
        }
        ("POST", "/v1/chat/completions") => chat(app, key, &body).await,
        ("POST", "/v1/embeddings") => err(503, "no embedding model is reachable on this key's routes yet"),
        ("POST", "/v1/completions") => err(404, "use /v1/chat/completions"),
        _ => err(404, "not an endpoint here"),
    }
}

fn models_for(d: &Device, limit: &Limit) -> Vec<String> {
    let Some(id) = limit.provider.as_ref() else { return candidates(d, &[], None).into_iter().map(|c| c.model).collect() };
    let Some(key) = d.ai_keys().into_iter().find(|k| &k.id == id) else { return vec![] };
    let Ok(req) = commonty_ai::provider::models_request(&key) else { return vec![] };
    let Ok((200, mut body)) = commonty_ai::provider::Http::send(&Https, &req) else { return vec![] };
    let mut text = Vec::new();
    let _ = std::io::Read::read_to_end(&mut std::io::Read::take(&mut body, 4 << 20), &mut text);
    commonty_ai::provider::parse_models(&text)
}

/// The next piece of an answer; none once the sitting has ended, though the provider be silent
async fn next(rx: &mut tokio::sync::mpsc::Receiver<Result<String, String>>, sitting: &Sitting) -> Option<Result<String, String>> {
    while sitting.now() {
        if let Ok(piece) = tokio::time::timeout(std::time::Duration::from_millis(200), rx.recv()).await {
            return piece.filter(|_| sitting.now());
        }
    }
    None
}

/// Where an answer will run, as the header says it; none: nowhere it may
pub(crate) fn runs_on(settings: &Settings, limit: &Limit, all: &[Candidate]) -> Option<String> {
    let on = route::choose(settings, limit, all, MAX_WAIT).ok()?.candidate.route;
    json!(on).as_str().map(String::from)
}

async fn chat(app: Device, key: openai::AppKey, body: &[u8]) -> Response {
    let req = match openai::parse_chat(body) {
        Ok(r) => r,
        Err(e) => return err(400, &e.0),
    };
    let provider = key.limit.provider.is_some();
    if provider && req.model == openai::AUTO {
        return err(400, "name one of the provider's models");
    }
    let id = format!("chatcmpl-{}", commonty_ai::chat::new_id());
    let created = now();
    let model = req.model.clone();
    let (tx, mut rx) = tokio::sync::mpsc::channel::<Result<String, String>>(64);
    let stream = req.stream;
    let (on, runs) = tokio::sync::oneshot::channel::<Option<String>>();
    let (id2, model2) = (id.clone(), model.clone());
    let Some(sitting) = app.this_sitting() else { return err(401, "Commonty is locked") };
    let started = app.behind(APP, move |s| {
        let d = s.device();
        let keys = d.ai_keys();
        let settings = d.ai_settings();
        let cands = candidates(d, &keys, provider.then_some(model2.as_str()));
        // a key of no provider answers with a model of the person's own, by its name or "auto"
        let mut limit = key.limit.clone();
        if !provider && model2 != openai::AUTO {
            limit.model = Some(model2.clone());
        }
        here_first(&mut limit, &cands);
        let _ = on.send(runs_on(&settings, &limit, &cands));
        let runner = AppRunner { device: d, remember: false, keys: &keys, http: &Https };
        let ask = Ask { settings: &settings, limit: &limit, candidates: &cands, max_wait: MAX_WAIT, messages: req.messages, passages: vec![], tools: req.tools, limits: req.limits };
        let mut text = String::new();
        let mut calls: Vec<ToolCall> = vec![];
        let r = engine::answer(ask, &runner, &mut |e| {
            // the person's key pays for it: over with the sitting
            if !s.now() {
                return Flow::Stop;
            }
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
                Some(p) if stream => {
                    if tx.blocking_send(Ok(p)).is_err() { Flow::Stop } else { Flow::Go }
                }
                _ => Flow::Go,
            }
        });
        if !s.now() {
            return;
        }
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
    if !started {
        return err(401, "Commonty is locked");
    }
    let mut head = Response::builder().status(200);
    if let Ok(Some(on)) = runs.await {
        head = head.header("commonty-ran-on", on);
    }
    if !stream {
        return match next(&mut rx, &sitting).await {
            Some(Ok(body)) => head.header("content-type", "application/json").body(Body::from(body)).unwrap_or_default(),
            Some(Err(e)) => err(502, &e),
            None => err(502, "the answer stopped"),
        };
    }
    let s = futures_util::stream::unfold((rx, sitting), |(mut rx, sitting)| async move {
        let item = next(&mut rx, &sitting).await?;
        let chunk = match item {
            Ok(s) => s,
            Err(e) => format!("data: {}\n\n", json!({ "error": { "message": e } })),
        };
        Some((Ok::<_, std::io::Error>(chunk), (rx, sitting)))
    });
    head.header("content-type", "text/event-stream")
        .header("cache-control", "no-store")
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
        assert_eq!(peer_uid(peer, SocketAddr::from(([127, 0, 0, 1], port))), Some(me));
        assert!(same_user(peer, port));
        drop(c);
    }

    // a hundred threads open and close loopback connections the whole time, so the kernel's table
    // changes while it is read in pieces; the program's own connection is still named each round
    #[test]
    fn the_user_is_named_while_other_connections_come_and_go() {
        use std::os::unix::fs::MetadataExt;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::{Duration, Instant};
        let me = std::fs::metadata("/proc/self").unwrap().uid();
        let stop = std::sync::Arc::new(AtomicBool::new(false));
        let l = std::sync::Arc::new(std::net::TcpListener::bind("127.0.0.1:0").unwrap());
        let churn_port = l.local_addr().unwrap().port();
        let churn: Vec<_> = (0..100)
            .map(|i| {
                let (stop, l) = (stop.clone(), l.clone());
                std::thread::spawn(move || {
                    while !stop.load(Ordering::Relaxed) {
                        // half the threads connect, half take the connections in
                        if i % 2 == 0 {
                            drop(std::net::TcpStream::connect(("127.0.0.1", churn_port)));
                        } else {
                            l.set_nonblocking(true).ok();
                            drop(l.accept());
                        }
                        std::thread::sleep(Duration::from_millis(20));
                    }
                })
            })
            .collect();
        let (mut missed, mut rounds, began) = (Vec::new(), 0, Instant::now());
        while rounds < 40 || began.elapsed() < Duration::from_secs(3) {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = l.local_addr().unwrap().port();
            let c = std::net::TcpStream::connect(("127.0.0.1", port)).unwrap();
            let (_s, peer) = l.accept().unwrap();
            if peer_uid(peer, SocketAddr::from(([127, 0, 0, 1], port))) != Some(me) {
                missed.push(rounds);
            }
            drop(c);
            rounds += 1;
        }
        stop.store(true, Ordering::Relaxed);
        for t in churn {
            t.join().unwrap();
        }
        assert!(missed.is_empty(), "the program's own connection was not named in {} of {rounds} rounds: {missed:?}", missed.len());
    }

    fn line(local: &str, remote: &str, state: &str, uid: u32) -> String {
        format!("   0: {local} {remote} {state} 00000000:00000000 00:00000000 00000000  {uid}        0 1 1 0000000000000000 20 4 30 10 -1")
    }

    #[test]
    fn only_one_established_line_matching_the_whole_four_tuple_names_a_user() {
        let peer: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let ours: SocketAddr = "127.0.0.1:41414".parse().unwrap();
        let (p, o) = (table_addr(peer), table_addr(ours));
        assert_eq!(o, "0100007F:A1C6");
        let head = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n";
        let ok = format!("{head}{}\n", line(&p, &o, "01", 1000));
        assert_eq!(owner_in(&ok, peer, ours), Ok(Some(1000)));
        // another user's connection with the same ports on other addresses is not ours
        let other_addr = format!("{head}{}\n", line("0200007F:C350", "0200007F:A1C6", "01", 1001));
        assert_eq!(owner_in(&other_addr, peer, ours), Ok(None));
        // a forged colliding entry: two lines for one four-tuple with two users credits nobody
        let forged = format!("{head}{}\n{}\n", line(&p, &o, "01", 1000), line(&p, &o, "01", 1001));
        assert_eq!(owner_in(&forged, peer, ours), Err(()));
        // the same row twice (the table read in pieces) is one row
        let twice = format!("{head}{}\n{}\n", line(&p, &o, "01", 1000), line(&p, &o, "01", 1000));
        assert_eq!(owner_in(&twice, peer, ours), Ok(Some(1000)));
        // not established (a socket in TIME_WAIT keeps an old owner)
        let waiting = format!("{head}{}\n", line(&p, &o, "06", 1001));
        assert_eq!(owner_in(&waiting, peer, ours), Ok(None));
        // the listening end is never mistaken for the program
        let listen = format!("{head}{}\n", line(&o, "00000000:0000", "0A", 1000));
        assert_eq!(owner_in(&listen, peer, ours), Ok(None));
    }
}

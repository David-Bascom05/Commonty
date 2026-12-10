//! Casting (docs/design/movies.md, Casting): Google Cast and AirPlay
//! receivers on the home network, found by mDNS, and a film played on one.
//! A receiver fetches over plain HTTP, so this device serves the film's
//! bytes on its LAN address at a URL with a random 128-bit token
//! (commonty_movies_convert::serve, `Peer::FirstAddress`): only that URL,
//! only to the receiver's address once it has first fetched it, and only
//! while the cast lasts; it stops when the cast stops, the app locks, or
//! after ten minutes with nothing asked. Accepted: anyone on the home
//! network who can see the traffic sees that film while it is cast.
//!
//! Cast speaks protobuf CastMessages over TLS to port 8009 (written here by
//! hand: six fields), launching the Default Media Receiver; AirPlay is its
//! HTTP (`/play`, `/rate`, `/scrub`, `/stop`).
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream, UdpSocket};
use std::sync::{mpsc, Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const CAST: &str = "_googlecast._tcp.local";
const AIRPLAY: &str = "_airplay._tcp.local";
/// Google's Default Media Receiver: MP4 (H.264 or HEVC, AAC) by URL.
const DEFAULT_RECEIVER: &str = "CC1AD845";
const NS_CONNECTION: &str = "urn:x-cast:com.google.cast.tp.connection";
const NS_HEARTBEAT: &str = "urn:x-cast:com.google.cast.tp.heartbeat";
const NS_RECEIVER: &str = "urn:x-cast:com.google.cast.receiver";
const NS_MEDIA: &str = "urn:x-cast:com.google.cast.media";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Cast,
    AirPlay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Receiver {
    pub name: String,
    pub kind: Kind,
    pub addr: SocketAddr,
}

impl Receiver {
    /// The id the window names it by: its kind and address.
    pub fn id(&self) -> String { format!("{}-{}", if self.kind == Kind::Cast { "cast" } else { "airplay" }, self.addr) }
}

// ---- mDNS: one question for both services, the answers read

/// A DNS question for each name's PTR records (one packet).
pub(crate) fn query(names: &[&str]) -> Vec<u8> {
    let mut b = vec![0, 0, 0, 0, 0, names.len() as u8, 0, 0, 0, 0, 0, 0];
    b[4] = 0;
    for n in names {
        for label in n.split('.') {
            b.push(label.len() as u8);
            b.extend_from_slice(label.as_bytes());
        }
        b.push(0);
        b.extend_from_slice(&[0, 12, 0, 1]);
    }
    b
}

#[derive(Debug, Clone)]
pub(crate) enum Rdata {
    Ptr(String),
    Srv(String, u16),
    Txt(Vec<String>),
    A(Ipv4Addr),
    Other,
}

// a name at `at`, following compression pointers (at most 32)
fn name_at(b: &[u8], mut at: usize) -> Option<(String, usize)> {
    let mut labels = Vec::new();
    let mut end = None;
    for _ in 0..64 {
        let len = *b.get(at)? as usize;
        if len == 0 {
            return Some((labels.join("."), end.unwrap_or(at + 1)));
        }
        if len & 0xC0 == 0xC0 {
            let p = ((len & 0x3F) << 8) | *b.get(at + 1)? as usize;
            end.get_or_insert(at + 2);
            if p >= at { return None; }
            at = p;
            continue;
        }
        labels.push(String::from_utf8_lossy(b.get(at + 1..at + 1 + len)?).into_owned());
        at += 1 + len;
    }
    None
}

/// The records of an mDNS answer: (owner name, data). Nothing on bad bytes.
pub(crate) fn records(b: &[u8]) -> Vec<(String, Rdata)> {
    let mut out = Vec::new();
    let n16 = |at: usize| -> Option<usize> { Some(u16::from_be_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize) };
    let Some(qd) = n16(4) else { return out };
    let counts = [n16(6), n16(8), n16(10)];
    let Some(rr) = counts.iter().try_fold(0usize, |s, c| c.map(|c| s + c)) else { return out };
    let mut at = 12;
    for _ in 0..qd {
        let Some((_, end)) = name_at(b, at) else { return out };
        at = end + 4;
    }
    for _ in 0..rr.min(256) {
        let Some((owner, end)) = name_at(b, at) else { break };
        let (Some(kind), Some(len)) = (n16(end), n16(end + 8)) else { break };
        let data = end + 10;
        if data + len > b.len() { break; }
        let rd = match kind {
            12 => name_at(b, data).map(|(n, _)| Rdata::Ptr(n)),
            33 => n16(data + 4).and_then(|port| name_at(b, data + 6).map(|(t, _)| Rdata::Srv(t, port as u16))),
            16 => {
                let (mut i, mut items) = (data, Vec::new());
                while i < data + len {
                    let l = b[i] as usize;
                    items.push(String::from_utf8_lossy(&b[(i + 1).min(data + len)..(i + 1 + l).min(data + len)]).into_owned());
                    i += 1 + l;
                }
                Some(Rdata::Txt(items))
            }
            1 if len == 4 => Some(Rdata::A(Ipv4Addr::new(b[data], b[data + 1], b[data + 2], b[data + 3]))),
            _ => Some(Rdata::Other),
        };
        out.push((owner.to_ascii_lowercase(), rd.unwrap_or(Rdata::Other)));
        at = data + len;
    }
    out
}

/// The receivers the answers name: each instance of either service with its
/// address and port, by its friendly name (Cast's `fn=`, else the instance).
pub(crate) fn receivers(answers: &[(String, Rdata)]) -> Vec<Receiver> {
    let mut out: Vec<Receiver> = Vec::new();
    for (owner, rd) in answers {
        let Rdata::Ptr(instance) = rd else { continue };
        let kind = if owner == CAST { Kind::Cast } else if owner == AIRPLAY { Kind::AirPlay } else { continue };
        let inst = instance.to_ascii_lowercase();
        let Some((target, port)) = answers.iter().find_map(|(o, r)| match r { Rdata::Srv(t, p) if *o == inst => Some((t.to_ascii_lowercase(), *p)), _ => None }) else { continue };
        let Some(ip) = answers.iter().find_map(|(o, r)| match r { Rdata::A(ip) if *o == target => Some(*ip), _ => None }) else { continue };
        let friendly = answers.iter().find_map(|(o, r)| match r {
            Rdata::Txt(items) if *o == inst => items.iter().find_map(|i| i.strip_prefix("fn=").map(str::to_string)),
            _ => None,
        });
        let name = friendly.unwrap_or_else(|| instance.split('.').next().unwrap_or_default().to_string());
        let r = Receiver { name, kind, addr: SocketAddr::new(IpAddr::V4(ip), port) };
        if !out.contains(&r) { out.push(r); }
    }
    out
}

/// Ask the home network once and gather the answers for `wait`.
pub(crate) fn discover(wait: Duration) -> Vec<Receiver> {
    let Ok(sock) = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)) else { return Vec::new() };
    let _ = sock.set_read_timeout(Some(Duration::from_millis(200)));
    let q = query(&[CAST, AIRPLAY]);
    // asked twice: one lost packet does not hide a TV
    for _ in 0..2 { let _ = sock.send_to(&q, (Ipv4Addr::new(224, 0, 0, 251), 5353)); }
    let mut all = Vec::new();
    let mut buf = vec![0u8; 9000];
    let until = Instant::now() + wait;
    while Instant::now() < until && all.len() < 4096 {
        if let Ok((n, _)) = sock.recv_from(&mut buf) { all.extend(records(&buf[..n])); }
    }
    receivers(&all)
}

// ---- Cast: CastMessage (protobuf) frames

fn varint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 { out.push((v as u8) | 0x80); v >>= 7; }
    out.push(v as u8);
}
fn field_str(out: &mut Vec<u8>, n: u8, s: &str) {
    out.push(n << 3 | 2);
    varint(out, s.len() as u64);
    out.extend_from_slice(s.as_bytes());
}

/// One CastMessage, with its four-byte length before it.
pub(crate) fn frame(source: &str, dest: &str, ns: &str, payload: &str) -> Vec<u8> {
    let mut m = vec![0x08, 0x00];
    field_str(&mut m, 2, source);
    field_str(&mut m, 3, dest);
    field_str(&mut m, 4, ns);
    m.extend_from_slice(&[0x28, 0x00]);
    field_str(&mut m, 6, payload);
    let mut out = (m.len() as u32).to_be_bytes().to_vec();
    out.extend(m);
    out
}

/// A CastMessage's namespace, source and text payload.
pub(crate) fn unframe(m: &[u8]) -> Option<(String, String, String)> {
    let (mut at, mut ns, mut src, mut text) = (0usize, String::new(), String::new(), String::new());
    while at < m.len() {
        let key = m[at];
        at += 1;
        let mut v = 0u64;
        let mut shift = 0;
        loop {
            let b = *m.get(at)?;
            at += 1;
            v |= u64::from(b & 0x7F) << shift;
            if b < 0x80 { break; }
            shift += 7;
            if shift > 63 { return None; }
        }
        match key & 7 {
            0 => {}
            2 => {
                let end = at.checked_add(usize::try_from(v).ok()?).filter(|e| *e <= m.len())?;
                let s = String::from_utf8_lossy(&m[at..end]).into_owned();
                match key >> 3 { 2 => src = s, 4 => ns = s, 6 => text = s, _ => {} }
                at = end;
            }
            _ => return None,
        }
    }
    Some((ns, src, text))
}

fn read_message(r: &mut impl Read) -> std::io::Result<(String, String, String)> {
    let mut len = [0u8; 4];
    r.read_exact(&mut len)?;
    let n = u32::from_be_bytes(len) as usize;
    if n > 64 << 10 { return Err(std::io::Error::other("a message too long")); }
    let mut m = vec![0u8; n];
    r.read_exact(&mut m)?;
    unframe(&m).ok_or_else(|| std::io::Error::other("not a cast message"))
}

/// What a cast is told to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Order {
    Play,
    Pause,
    Seek(f64),
    Stop,
}

/// Where a cast stands, as the receiver last said.
#[derive(Debug, Clone, Default)]
pub(crate) struct State {
    pub at: f64,
    pub playing: bool,
    pub ended: bool,
    pub error: Option<String>,
}

/// One cast on a Cast receiver, over `stream` (TLS to the TV; a plain
/// stream in tests): launch the Default Media Receiver, load the URL, then
/// take orders until Stop, answering the receiver's pings.
pub(crate) fn cast_session(mut stream: impl Read + Write, url: &str, mime: &str, from: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    let io = |e: std::io::Error| e.to_string();
    let send = |s: &mut dyn Write, dest: &str, ns: &str, v: Value| s.write_all(&frame("sender-0", dest, ns, &v.to_string())).and_then(|_| s.flush());
    send(&mut stream, "receiver-0", NS_CONNECTION, json!({ "type": "CONNECT" })).map_err(io)?;
    send(&mut stream, "receiver-0", NS_RECEIVER, json!({ "type": "LAUNCH", "appId": DEFAULT_RECEIVER, "requestId": 1 })).map_err(io)?;
    let mut transport: Option<String> = None;
    let mut media: Option<i64> = None;
    let mut req = 2i64;
    let mut idle = Instant::now();
    loop {
        // orders first, once the media is loaded
        if let (Some(t), Some(id)) = (&transport, media) {
            while let Ok(o) = orders.try_recv() {
                req += 1;
                let v = match &o {
                    Order::Play => json!({ "type": "PLAY", "mediaSessionId": id, "requestId": req }),
                    Order::Pause => json!({ "type": "PAUSE", "mediaSessionId": id, "requestId": req }),
                    Order::Seek(s) => json!({ "type": "SEEK", "mediaSessionId": id, "currentTime": s, "requestId": req }),
                    Order::Stop => {
                        let _ = send(&mut stream, t, NS_MEDIA, json!({ "type": "STOP", "mediaSessionId": id, "requestId": req }));
                        let _ = send(&mut stream, "receiver-0", NS_RECEIVER, json!({ "type": "STOP", "requestId": req + 1 }));
                        return Ok(());
                    }
                };
                send(&mut stream, t, NS_MEDIA, v).map_err(io)?;
            }
        } else if matches!(orders.try_recv(), Ok(Order::Stop)) {
            return Ok(());
        }
        let (ns, src, text) = match read_message(&mut stream) {
            Ok(m) => m,
            Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {
                if idle.elapsed() > Duration::from_secs(5) {
                    send(&mut stream, "receiver-0", NS_HEARTBEAT, json!({ "type": "PING" })).map_err(io)?;
                    idle = Instant::now();
                }
                continue;
            }
            Err(e) => return Err(e.to_string()),
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        match (ns.as_str(), v["type"].as_str().unwrap_or_default()) {
            (NS_HEARTBEAT, "PING") => send(&mut stream, &src, NS_HEARTBEAT, json!({ "type": "PONG" })).map_err(io)?,
            (NS_RECEIVER, "RECEIVER_STATUS") if transport.is_none() => {
                let app = v["status"]["applications"].as_array().into_iter().flatten().find(|a| a["appId"] == DEFAULT_RECEIVER);
                if let Some(t) = app.and_then(|a| a["transportId"].as_str()) {
                    let t = t.to_string();
                    send(&mut stream, &t, NS_CONNECTION, json!({ "type": "CONNECT" })).map_err(io)?;
                    send(&mut stream, &t, NS_MEDIA, json!({ "type": "LOAD", "requestId": req, "autoplay": true, "currentTime": from,
                        "media": { "contentId": url, "contentType": mime, "streamType": "BUFFERED" } })).map_err(io)?;
                    transport = Some(t);
                }
            }
            (NS_MEDIA, "MEDIA_STATUS") => {
                for s in v["status"].as_array().into_iter().flatten() {
                    if let Some(id) = s["mediaSessionId"].as_i64() { media = Some(id); }
                    let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                    if let Some(t) = s["currentTime"].as_f64() { st.at = t; }
                    if let Some(p) = s["playerState"].as_str() { st.playing = p == "PLAYING" || p == "BUFFERING"; }
                    if s["idleReason"] == "FINISHED" { st.ended = true; }
                    if s["idleReason"] == "ERROR" { st.error = Some("the TV could not play this".into()); }
                }
            }
            (NS_MEDIA, "LOAD_FAILED") | (NS_RECEIVER, "LAUNCH_ERROR") => {
                let why = "the TV would not play this".to_string();
                state.lock().unwrap_or_else(|e| e.into_inner()).error = Some(why.clone());
                return Err(why);
            }
            (NS_CONNECTION, "CLOSE") => return Ok(()),
            _ => {}
        }
    }
}

// a receiver's certificate is its own device's, not a web one: taken as
// it is (the link is the home network), its handshake signatures checked
#[derive(Debug)]
struct AnyCert(Arc<rustls::crypto::CryptoProvider>);
impl rustls::client::danger::ServerCertVerifier for AnyCert {
    fn verify_server_cert(&self, _: &rustls::pki_types::CertificateDer<'_>, _: &[rustls::pki_types::CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>,
        _: &[u8], _: rustls::pki_types::UnixTime) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(m, c, d, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> { self.0.signature_verification_algorithms.supported_schemes() }
}

fn tls_to(addr: SocketAddr) -> Result<rustls::StreamOwned<rustls::ClientConnection, TcpStream>, String> {
    // ring is the build's provider; a TV offers no post-quantum exchange anyway
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
        .dangerous().with_custom_certificate_verifier(Arc::new(AnyCert(provider))).with_no_client_auth();
    let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
    let conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
    Ok(rustls::StreamOwned::new(conn, tcp))
}

// ---- AirPlay: its HTTP

fn airplay(addr: SocketAddr, session: &str, path: &str, body: &str) -> Result<(), String> {
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(Duration::from_secs(4))).map_err(|e| e.to_string())?;
    let req = format!("POST {path} HTTP/1.1\r\nHost: {addr}\r\nUser-Agent: MediaControl/1.0\r\nX-Apple-Session-ID: {session}\r\nContent-Type: text/parameters\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut head = [0u8; 12];
    s.read_exact(&mut head).map_err(|e| e.to_string())?;
    match &head[9..12] {
        b"200" | b"204" => Ok(()),
        code => Err(format!("the TV said {}", String::from_utf8_lossy(code))),
    }
}

pub(crate) fn airplay_session(addr: SocketAddr, url: &str, from: f64, total_secs: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    let session = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
    let start = if total_secs > 0.0 { (from / total_secs).clamp(0.0, 1.0) } else { 0.0 };
    airplay(addr, &session, "/play", &format!("Content-Location: {url}\nStart-Position: {start:.6}\n"))?;
    state.lock().unwrap_or_else(|e| e.into_inner()).playing = true;
    let mut began = (Instant::now(), from);
    loop {
        match orders.recv_timeout(Duration::from_millis(500)) {
            Ok(Order::Play) => { airplay(addr, &session, "/rate?value=1.000000", "")?; began = (Instant::now(), state.lock().unwrap_or_else(|e| e.into_inner()).at); state.lock().unwrap_or_else(|e| e.into_inner()).playing = true; }
            Ok(Order::Pause) => { airplay(addr, &session, "/rate?value=0.000000", "")?; state.lock().unwrap_or_else(|e| e.into_inner()).playing = false; }
            Ok(Order::Seek(s)) => { airplay(addr, &session, &format!("/scrub?position={s:.3}"), "")?; began = (Instant::now(), s); state.lock().unwrap_or_else(|e| e.into_inner()).at = s; }
            Ok(Order::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => { let _ = airplay(addr, &session, "/stop", ""); return Ok(()); }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // AirPlay answers no status here: the time is kept from the orders
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if st.playing { st.at = began.1 + began.0.elapsed().as_secs_f64(); }
    }
}

/// Receivers prove what they are before they get a link: not built yet, so
/// every cast is refused (the protocol code below is kept and tested).
const VERIFIED_RECEIVERS: bool = false;

// ---- the device's one cast at a time

struct Casting {
    orders: mpsc::Sender<Order>,
    state: Arc<Mutex<State>>,
    receiver: Receiver,
    video: String,
    // the film served to the receiver, stopped when this goes
    _serving: commonty_movies_convert::serve::Session,
}
fn casting() -> &'static Mutex<Option<Casting>> {
    static C: OnceLock<Mutex<Option<Casting>>> = OnceLock::new();
    C.get_or_init(Default::default)
}
fn found() -> &'static Mutex<Vec<Receiver>> {
    static F: OnceLock<Mutex<Vec<Receiver>>> = OnceLock::new();
    F.get_or_init(Default::default)
}

/// Stop any cast (the app locked, or the person stopped it).
pub(crate) fn stop() {
    if let Some(c) = casting().lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = c.orders.send(Order::Stop); }
}

// this device's address on the receiver's network: the one a connection to it leaves from
fn lan_address(to: SocketAddr) -> Result<IpAddr, String> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    s.connect(to).map_err(|e| e.to_string())?;
    Ok(s.local_addr().map_err(|e| e.to_string())?.ip())
}

/// What the receivers play as it is: MP4 with H.264 or HEVC and AAC.
pub(crate) fn casts_direct(container: &str, mime: Option<&str>) -> bool {
    let Some(m) = mime else { return false };
    matches!(container, "mp4" | "m4v" | "mov") && m.starts_with("video/mp4")
        && (m.contains("avc1") || m.contains("hvc1") || m.contains("hev1"))
        && m.split("codecs=").nth(1).is_some_and(|c| c.split(',').filter(|x| !x.contains("avc1") && !x.contains("hvc1") && !x.contains("hev1")).all(|x| x.contains("mp4a.40")))
}

impl crate::device::Device {
    /// The window's cast requests: `castFind`, `castStart`, `castControl`,
    /// `castStop`, `castState`.
    pub(crate) fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        match action["do"].as_str().unwrap_or_default() {
            "castFind" => {
                let list = discover(Duration::from_millis(1500));
                *found().lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
                Ok(json!({ "receivers": list.iter().map(|r| json!({ "id": r.id(), "name": r.name, "kind": if r.kind == Kind::Cast { "cast" } else { "airplay" } })).collect::<Vec<_>>() }))
            }
            "castStart" => {
                // no receiver is handed a film's link until it has proved what it
                // is: Cast device authentication, AirPlay pair-verify (movies.md,
                // Casting, handoff). Until then nothing is cast.
                if !VERIFIED_RECEIVERS { return Err("casting is off until a TV can prove what it is".into()); }
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = found().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id() == id).cloned().ok_or("that TV is not here now")?;
                let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
                let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
                let (total, container, mime, secs) = self.movie_cast_info(&video)?;
                if !casts_direct(&container, mime.as_deref()) {
                    return Err("this film needs converting, which casting does not do yet; play it here".into());
                }
                stop();
                // the film, decrypted here, served on this device's LAN address to the TV alone
                let (h, v2) = (app.clone(), video.clone());
                let read: commonty_movies_convert::serve::Ranges = Arc::new(move |at, len| tauri::Manager::state::<crate::device::Device>(&h).movie_range(&v2, at, len));
                let serving = commonty_movies_convert::serve::start(lan_address(receiver.addr)?, total, "video/mp4", read, commonty_movies_convert::serve::Peer::FirstAddress)
                    .map_err(|e| e.to_string())?;
                let url = serving.url.clone();
                let (tx, rx) = mpsc::channel();
                let state = Arc::new(Mutex::new(State { at: from, ..Default::default() }));
                let (st, r, m) = (state.clone(), receiver.clone(), mime.unwrap_or_default());
                std::thread::spawn(move || {
                    let res = match r.kind {
                        Kind::Cast => tls_to(r.addr).and_then(|s| cast_session(s, &url, m.split(';').next().unwrap_or("video/mp4"), from, rx, st.clone())),
                        Kind::AirPlay => airplay_session(r.addr, &url, from, secs, rx, st.clone()),
                    };
                    if let Err(e) = res { st.lock().unwrap_or_else(|e| e.into_inner()).error.get_or_insert(e); }
                });
                *casting().lock().unwrap_or_else(|e| e.into_inner()) = Some(Casting { orders: tx, state, receiver, video, _serving: serving });
                Ok(json!({ "ok": true }))
            }
            "castControl" => {
                let order = match action["what"].as_str().unwrap_or_default() {
                    "play" => Order::Play,
                    "pause" => Order::Pause,
                    "seek" => Order::Seek(action["at"].as_f64().ok_or("say where")?.max(0.0)),
                    _ => return Err("not a cast order".into()),
                };
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                c.as_ref().ok_or("nothing is cast")?.orders.send(order).map_err(|_| "the cast ended".to_string())?;
                Ok(json!({ "ok": true }))
            }
            "castStop" => { stop(); Ok(json!({ "ok": true })) }
            "castState" => {
                let c = casting().lock().unwrap_or_else(|e| e.into_inner());
                Ok(match c.as_ref() {
                    Some(c) => {
                        let s = c.state.lock().unwrap_or_else(|e| e.into_inner()).clone();
                        json!({ "on": c.receiver.name, "video": c.video, "at": s.at, "playing": s.playing, "ended": s.ended, "error": s.error })
                    }
                    None => json!({ "on": null }),
                })
            }
            _ => Err("not a cast request".into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // an mDNS answer as a TV sends it: PTR, SRV, TXT and A, names compressed
    fn answer(service: &str, instance: &str, target: &str, port: u16, ip: [u8; 4], fname: Option<&str>) -> Vec<u8> {
        let mut b = vec![0, 0, 0x84, 0, 0, 0, 0, 4, 0, 0, 0, 0];
        let name = |b: &mut Vec<u8>, n: &str| { for l in n.split('.') { b.push(l.len() as u8); b.extend_from_slice(l.as_bytes()); } b.push(0); };
        let rr = |b: &mut Vec<u8>, kind: u16, data: Vec<u8>| { b.extend_from_slice(&kind.to_be_bytes()); b.extend_from_slice(&[0, 1, 0, 0, 0, 120]); b.extend_from_slice(&(data.len() as u16).to_be_bytes()); b.extend(data); };
        let svc_at = b.len();
        name(&mut b, service);
        let mut inst = vec![instance.len() as u8];
        inst.extend_from_slice(instance.as_bytes());
        inst.extend_from_slice(&[0xC0 | (svc_at >> 8) as u8, svc_at as u8]);
        rr(&mut b, 12, inst.clone());
        // the instance's own records, its name written out again
        let mut inst_name = vec![instance.len() as u8];
        inst_name.extend_from_slice(instance.as_bytes());
        inst_name.extend_from_slice(&[0xC0 | (svc_at >> 8) as u8, svc_at as u8]);
        b.extend(&inst_name);
        let mut srv = vec![0, 0, 0, 0];
        srv.extend_from_slice(&port.to_be_bytes());
        name(&mut srv, target);
        rr(&mut b, 33, srv);
        b.extend(&inst_name);
        let mut txt = Vec::new();
        for t in ["id=1", &fname.map(|f| format!("fn={f}")).unwrap_or_default()] { if !t.is_empty() { txt.push(t.len() as u8); txt.extend_from_slice(t.as_bytes()); } }
        rr(&mut b, 16, txt);
        name(&mut b, target);
        rr(&mut b, 1, ip.to_vec());
        b
    }

    #[test]
    fn mdns_answers_name_their_receivers() {
        let q = query(&[CAST, AIRPLAY]);
        assert_eq!(q[5], 2);
        assert!(q.windows(11).any(|w| w == b"_googlecast"));
        let mut all = records(&answer(CAST, "Chromecast-abc", "abc.local", 8009, [192, 168, 1, 40], Some("Living Room TV")));
        all.extend(records(&answer(AIRPLAY, "Bedroom", "bed.local", 7000, [192, 168, 1, 41], None)));
        let r = receivers(&all);
        assert_eq!(r, vec![
            Receiver { name: "Living Room TV".into(), kind: Kind::Cast, addr: "192.168.1.40:8009".parse().unwrap() },
            Receiver { name: "Bedroom".into(), kind: Kind::AirPlay, addr: "192.168.1.41:7000".parse().unwrap() },
        ]);
        // damaged packets give nothing, never a panic
        let good = answer(CAST, "x", "y.local", 1, [1, 2, 3, 4], None);
        for cut in 0..good.len() { let _ = receivers(&records(&good[..cut])); }
        let mut looping = good.clone();
        looping[12] = 0xC0;
        looping[13] = 12;
        let _ = records(&looping);
    }

    #[test]
    fn cast_messages_round_trip() {
        let f = frame("sender-0", "receiver-0", NS_RECEIVER, "{\"type\":\"LAUNCH\"}");
        assert_eq!(u32::from_be_bytes(f[..4].try_into().unwrap()) as usize, f.len() - 4);
        assert_eq!(unframe(&f[4..]), Some((NS_RECEIVER.into(), "sender-0".into(), "{\"type\":\"LAUNCH\"}".into())));
        let long = "x".repeat(300);
        assert_eq!(unframe(&frame("a", "b", "c", &long)[4..]).unwrap().2, long);
        assert_eq!(unframe(&[0x32, 0x05, b'a']), None);
    }

    #[test]
    fn only_mp4_with_h264_or_hevc_and_aac_casts_direct() {
        assert!(casts_direct("mp4", Some("video/mp4; codecs=\"avc1.640028, mp4a.40.2\"")));
        assert!(casts_direct("mov", Some("video/mp4; codecs=\"hvc1.1.6.L120.90, mp4a.40.2\"")));
        assert!(!casts_direct("mkv", Some("video/mp4; codecs=\"avc1.640028, mp4a.40.2\"")));
        assert!(!casts_direct("mp4", Some("video/mp4; codecs=\"avc1.640028, ac-3\"")));
        assert!(!casts_direct("mp4", Some("video/mp4; codecs=\"av01.0.08M.08, mp4a.40.2\"")));
        assert!(!casts_direct("mp4", None));
    }

    // a fake Cast receiver over a plain socket: it answers the launch, takes
    // the load, pings, and reports status; the session answers every ping,
    // loads the URL, and sends pause, seek and stop
    #[test]
    fn a_cast_launches_loads_and_takes_orders() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let tv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut seen = Vec::new();
            let send = |s: &mut TcpStream, ns: &str, v: Value| s.write_all(&frame("receiver-0", "sender-0", ns, &v.to_string())).unwrap();
            while let Ok((ns, _, text)) = read_message(&mut s) {
                let v: Value = serde_json::from_str(&text).unwrap();
                let t = v["type"].as_str().unwrap().to_string();
                seen.push(format!("{ns} {t}"));
                match t.as_str() {
                    "LAUNCH" => {
                        send(&mut s, NS_HEARTBEAT, json!({ "type": "PING" }));
                        send(&mut s, NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": DEFAULT_RECEIVER, "transportId": "web-7" }] } }));
                    }
                    "LOAD" => {
                        assert_eq!(v["media"]["contentId"], "http://192.168.1.2:5000/tok");
                        assert_eq!(v["currentTime"], 42.0);
                        send(&mut s, NS_MEDIA, json!({ "type": "MEDIA_STATUS", "status": [{ "mediaSessionId": 3, "currentTime": 42.5, "playerState": "PLAYING" }] }));
                    }
                    "SEEK" => assert_eq!((v["mediaSessionId"].as_i64(), v["currentTime"].as_f64()), (Some(3), Some(90.0))),
                    "STOP" if ns == NS_RECEIVER => break,
                    _ => {}
                }
            }
            seen
        });
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let st = state.clone();
        let sender = std::thread::spawn(move || cast_session(s, "http://192.168.1.2:5000/tok", "video/mp4", 42.0, rx, st));
        let until = Instant::now() + Duration::from_secs(5);
        while !state.lock().unwrap().playing { assert!(Instant::now() < until, "never playing"); std::thread::sleep(Duration::from_millis(20)); }
        assert_eq!(state.lock().unwrap().at, 42.5);
        for o in [Order::Pause, Order::Seek(90.0), Order::Stop] { tx.send(o).unwrap(); }
        sender.join().unwrap().unwrap();
        let seen = tv.join().unwrap();
        assert_eq!(seen, [
            format!("{NS_CONNECTION} CONNECT"), format!("{NS_RECEIVER} LAUNCH"), format!("{NS_HEARTBEAT} PONG"),
            format!("{NS_CONNECTION} CONNECT"), format!("{NS_MEDIA} LOAD"), format!("{NS_MEDIA} PAUSE"), format!("{NS_MEDIA} SEEK"),
            format!("{NS_MEDIA} STOP"), format!("{NS_RECEIVER} STOP"),
        ]);
    }

    // a fake AirPlay receiver: /play with the URL and where to start, then
    // /rate, /scrub and /stop, each with the session's id
    #[test]
    fn airplay_plays_and_takes_orders() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let tv = std::thread::spawn(move || {
            let mut asked = Vec::new();
            for _ in 0..4 {
                let (mut s, _) = l.accept().unwrap();
                let mut buf = vec![0u8; 4096];
                let n = s.read(&mut buf).unwrap();
                let text = String::from_utf8_lossy(&buf[..n]).into_owned();
                assert!(text.contains("X-Apple-Session-ID: "), "{text}");
                asked.push(text.lines().next().unwrap().to_string() + if text.contains("Content-Location: http://lan/tok\nStart-Position: 0.250000") { " +url" } else { "" });
                s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n").unwrap();
            }
            asked
        });
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        for o in [Order::Pause, Order::Seek(30.0), Order::Stop] { tx.send(o).unwrap(); }
        airplay_session(addr, "http://lan/tok", 25.0, 100.0, rx, state.clone()).unwrap();
        assert_eq!(tv.join().unwrap(), ["POST /play HTTP/1.1 +url", "POST /rate?value=0.000000 HTTP/1.1", "POST /scrub?position=30.000 HTTP/1.1", "POST /stop HTTP/1.1"]);
        assert_eq!(state.lock().unwrap().at, 30.0);
    }
}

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
//! hand), launching the Default Media Receiver; AirPlay is its HTTP (`/play`,
//! `/rate`, `/scrub`, `/stop`). No receiver gets a film's link before it has
//! proved what it is: a Chromecast its Google device certificate
//! (movies_cast_auth.rs), an AirPlay TV the key paired here (movies_airplay.rs).
//! The types say so: the link goes only over a `Proven` connection.
#[allow(unused_imports)]
use crate::prelude::*;
#[allow(unused_imports)]
use commonty_app_org::prelude::*;
use crate::movies_airplay as airplay;
use commonty_app_device::device::Device;
use crate::movies_cast_auth::{self as auth, field_bytes, Pb};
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
pub enum Kind {
    Cast,
    AirPlay,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Receiver {
    pub name: String,
    pub kind: Kind,
    pub addr: SocketAddr,
    /// The TV's own id (AirPlay's `deviceid`, Cast's `id`), which a pairing is kept by.
    pub tv: String,
}

impl Receiver {
    /// The id the window names it by: its kind and address.
    pub fn id(&self) -> String { format!("{}-{}", if self.kind == Kind::Cast { "cast" } else { "airplay" }, self.addr) }
}

// ---- mDNS: one question for both services, the answers read

/// A DNS question for each name's PTR records (one packet).
pub fn query(names: &[&str]) -> Vec<u8> {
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
pub enum Rdata {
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
pub fn records(b: &[u8]) -> Vec<(String, Rdata)> {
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
pub fn receivers(answers: &[(String, Rdata)]) -> Vec<Receiver> {
    let mut out: Vec<Receiver> = Vec::new();
    for (owner, rd) in answers {
        let Rdata::Ptr(instance) = rd else { continue };
        let kind = if owner == CAST { Kind::Cast } else if owner == AIRPLAY { Kind::AirPlay } else { continue };
        let inst = instance.to_ascii_lowercase();
        let Some((target, port)) = answers.iter().find_map(|(o, r)| match r { Rdata::Srv(t, p) if *o == inst => Some((t.to_ascii_lowercase(), *p)), _ => None }) else { continue };
        let Some(ip) = answers.iter().find_map(|(o, r)| match r { Rdata::A(ip) if *o == target => Some(*ip), _ => None }) else { continue };
        let txt = |key: &str| answers.iter().find_map(|(o, r)| match r {
            Rdata::Txt(items) if *o == inst => items.iter().find_map(|i| i.strip_prefix(key).map(str::to_string)),
            _ => None,
        });
        let short = instance.split('.').next().unwrap_or_default().to_string();
        let name = txt("fn=").unwrap_or_else(|| short.clone());
        let tv = txt("deviceid=").or_else(|| txt("id=")).unwrap_or(short);
        let r = Receiver { name, kind, addr: SocketAddr::new(IpAddr::V4(ip), port), tv };
        if !out.contains(&r) { out.push(r); }
    }
    out
}

/// Ask the home network once and gather the answers for `wait`.
pub fn discover(wait: Duration) -> Vec<Receiver> {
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

/// One CastMessage, with its four-byte length before it: a text payload, or
/// with `binary` a binary one (device authentication's).
pub fn frame_with(source: &str, dest: &str, ns: &str, payload: &[u8], binary: bool) -> Vec<u8> {
    let mut m = vec![0x08, 0x00];
    field_bytes(&mut m, 2, source.as_bytes());
    field_bytes(&mut m, 3, dest.as_bytes());
    field_bytes(&mut m, 4, ns.as_bytes());
    m.extend_from_slice(&[0x28, u8::from(binary)]);
    field_bytes(&mut m, if binary { 7 } else { 6 }, payload);
    let mut out = (m.len() as u32).to_be_bytes().to_vec();
    out.extend(m);
    out
}

pub fn frame(source: &str, dest: &str, ns: &str, payload: &str) -> Vec<u8> { frame_with(source, dest, ns, payload.as_bytes(), false) }

/// A CastMessage read: its namespace, source, and text or binary payload.
#[derive(Debug, Default, PartialEq)]
pub struct Msg {
    pub ns: String,
    pub src: String,
    pub text: String,
    pub bin: Vec<u8>,
}

pub fn unframe(m: &[u8]) -> Option<Msg> {
    let mut out = Msg::default();
    for (n, v) in auth::fields(m)? {
        let Pb::Bytes(b) = v else { continue };
        let s = || String::from_utf8_lossy(b).into_owned();
        match n { 2 => out.src = s(), 4 => out.ns = s(), 6 => out.text = s(), 7 => out.bin = b.to_vec(), _ => {} }
    }
    Some(out)
}

fn read_message(r: &mut impl Read) -> std::io::Result<Msg> {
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
pub enum Order {
    Play,
    Pause,
    Seek(f64),
    Stop,
}

/// Where a cast stands, as the receiver last said.
#[derive(Debug, Clone, Default)]
pub struct State {
    pub at: f64,
    pub playing: bool,
    pub ended: bool,
    pub error: Option<String>,
}

/// A connection whose far end proved what it is (device_auth): the only kind
/// a film's link is sent over.
pub struct Proven<S>(S);

fn waiting(e: &std::io::Error) -> bool { matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) }

fn unix_now() -> i64 { std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0) }

/// Cast device authentication, first on the connection: a fresh nonce, and
/// the answer checked against `roots` and `tls_cert`, the certificate the TLS
/// connection under `stream` was made with (movies_cast_auth.rs).
pub fn device_auth<S: Read + Write>(mut stream: S, tls_cert: &[u8], roots: &[&[u8]]) -> Result<Proven<S>, String> {
    let nonce = commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?;
    stream.write_all(&frame_with("sender-0", "receiver-0", auth::NS_DEVICEAUTH, &auth::challenge(&nonce), true)).and_then(|_| stream.flush()).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(10);
    loop {
        match read_message(&mut stream) {
            Ok(m) if m.ns == auth::NS_DEVICEAUTH => {
                return match auth::check(&m.bin, &nonce, tls_cert, roots, unix_now()) {
                    Ok(()) => Ok(Proven(stream)),
                    Err(why) => Err(format!("the TV could not prove it is a Chromecast: {why}")),
                };
            }
            Ok(_) => {}
            Err(e) if waiting(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
        if Instant::now() > until { return Err("the TV could not prove it is a Chromecast: it never answered".into()); }
    }
}

/// One cast on a Chromecast that proved itself: launch the Default Media
/// Receiver, load the URL, then take orders until Stop, answering its pings.
pub fn cast_play(stream: Proven<impl Read + Write>, url: &str, mime: &str, from: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    let Proven(mut stream) = stream;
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
        let Msg { ns, src, text, .. } = match read_message(&mut stream) {
            Ok(m) => m,
            Err(e) if waiting(&e) => {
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

// the TLS certificate is the receiver's own, made on the device, not a web
// one: taken here with its handshake signatures checked, and proved by
// device authentication, which signs it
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

fn tls_to(addr: SocketAddr) -> Result<(rustls::StreamOwned<rustls::ClientConnection, TcpStream>, Vec<u8>), String> {
    // ring is the build's provider; a TV offers no post-quantum exchange anyway
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().map_err(|e| e.to_string())?
        .dangerous().with_custom_certificate_verifier(Arc::new(AnyCert(provider))).with_no_client_auth();
    let name = rustls::pki_types::ServerName::IpAddress(addr.ip().into());
    let mut conn = rustls::ClientConnection::new(Arc::new(cfg), name).map_err(|e| e.to_string())?;
    let mut tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(4)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_millis(500))).map_err(|e| e.to_string())?;
    let until = Instant::now() + Duration::from_secs(6);
    while conn.is_handshaking() {
        match conn.complete_io(&mut tcp) {
            Ok(_) => {}
            Err(e) if waiting(&e) && Instant::now() < until => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    let cert = conn.peer_certificates().and_then(|c| c.first()).map(|c| c.to_vec()).ok_or("the TV showed no certificate")?;
    Ok((rustls::StreamOwned::new(conn, tcp), cert))
}

// ---- AirPlay: its HTTP, over the connection the TV proved itself on

fn airplay(tv: &mut airplay::Proven, session: &str, path: &str, body: &str) -> Result<(), String> {
    match tv.0.post(path, &[("X-Apple-Session-ID", session), ("Content-Type", "text/parameters")], body.as_bytes())?.0 {
        200 | 204 => Ok(()),
        code => Err(format!("the TV said {code}")),
    }
}

/// Start the film on a TV that proved its key: `/play` with the URL and where
/// to start. A TV that takes the proof but plays only over AirPlay 2 refuses.
pub fn airplay_play(tv: &mut airplay::Proven, session: &str, url: &str, from: f64, total_secs: f64) -> Result<(), String> {
    let start = if total_secs > 0.0 { (from / total_secs).clamp(0.0, 1.0) } else { 0.0 };
    airplay(tv, session, "/play", &format!("Content-Location: {url}\nStart-Position: {start:.6}\n"))
        .map_err(|e| format!("{e}: this TV may play only over AirPlay 2, which casting does not speak yet"))
}

/// The orders for a film playing on an AirPlay TV, until Stop.
pub fn airplay_session(mut tv: airplay::Proven, session: &str, from: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    state.lock().unwrap_or_else(|e| e.into_inner()).playing = true;
    let mut began = (Instant::now(), from);
    loop {
        match orders.recv_timeout(Duration::from_millis(500)) {
            Ok(Order::Play) => { airplay(&mut tv, session, "/rate?value=1.000000", "")?; began = (Instant::now(), state.lock().unwrap_or_else(|e| e.into_inner()).at); state.lock().unwrap_or_else(|e| e.into_inner()).playing = true; }
            Ok(Order::Pause) => { airplay(&mut tv, session, "/rate?value=0.000000", "")?; state.lock().unwrap_or_else(|e| e.into_inner()).playing = false; }
            Ok(Order::Seek(s)) => { airplay(&mut tv, session, &format!("/scrub?position={s:.3}"), "")?; began = (Instant::now(), s); state.lock().unwrap_or_else(|e| e.into_inner()).at = s; }
            Ok(Order::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => { let _ = airplay(&mut tv, session, "/stop", ""); return Ok(()); }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        // AirPlay answers no status here: the time is kept from the orders
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if st.playing { st.at = began.1 + began.0.elapsed().as_secs_f64(); }
    }
}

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

/// Pairing an AirPlay TV, one step at a time and never on its own: the TV is
/// asked for a PIN only when the person picks it, the PIN typed is tried
/// once, and the key it gives is kept only once the person approves its
/// fingerprint. A failed or abandoned pairing (no PIN appeared on the TV)
/// makes the next one wait, longer each time. The lock is never held over
/// the network: a step takes what it needs, talks to the TV, and puts its
/// result back only if nothing (the app locking) cleared the way meanwhile.
#[derive(Default)]
pub struct Pairings {
    // the TV showing a PIN (its receiver id, the connection, since), or one
    // paired and waiting for the person's approval of its key
    pin: Option<(String, airplay::Http, Instant)>,
    approve: Option<(String, airplay::Paired, Instant)>,
    // failed or abandoned pairings by receiver id: how many, the last
    failed: std::collections::HashMap<String, (u32, Instant)>,
    // moved on by every clear, so a step that talked to a TV meanwhile drops its result
    generation: u64,
}

const PAIRING_HOLDS: Duration = Duration::from_secs(120);

/// A short fingerprint of a TV's key, for the person to approve.
pub fn fingerprint(key: &[u8]) -> String {
    let d = ring::digest::digest(&ring::digest::SHA256, key);
    d.as_ref()[..8].chunks(2).map(hex::encode_upper).collect::<Vec<_>>().join(" ")
}

fn held(m: &Mutex<Pairings>) -> std::sync::MutexGuard<'_, Pairings> { m.lock().unwrap_or_else(|e| e.into_inner()) }

impl Pairings {
    // how long the next pairing with this TV waits: none at first, then 15 s doubling to 15 min
    fn wait(&self, id: &str) -> Option<Duration> {
        let (n, at) = self.failed.get(id)?;
        let wait = Duration::from_secs(15u64 << (n - 1).min(6)).min(Duration::from_secs(900));
        wait.checked_sub(at.elapsed())
    }

    fn fail(&mut self, id: &str) {
        let e = self.failed.entry(id.to_string()).or_insert((0, Instant::now()));
        *e = (e.0 + 1, Instant::now());
    }

    /// The app locked: nothing half done is kept, and nothing on its way back either.
    pub fn clear(&mut self) {
        self.pin = None;
        self.approve = None;
        self.generation += 1;
    }

    /// The person picked a TV not paired here: ask it to show a PIN.
    pub fn start(m: &Mutex<Pairings>, r: &Receiver) -> Result<(), String> {
        let generation = {
            let mut p = held(m);
            if let Some(w) = p.wait(&r.id()) { return Err(format!("wait {} seconds before pairing this TV again", w.as_secs() + 1)); }
            p.approve = None;
            p.pin = None;
            p.generation
        };
        let h = airplay::pin_start(r.addr)?;
        let mut p = held(m);
        if p.generation != generation { return Err("the app locked while the TV was asked".into()); }
        p.pin = Some((r.id(), h, Instant::now()));
        Ok(())
    }

    /// The PIN typed, tried once on the connection that asked for it; the
    /// key's fingerprint, to approve.
    pub fn pin(m: &Mutex<Pairings>, r: &Receiver, pin: &str) -> Result<String, String> {
        let (taken, generation) = {
            let mut p = held(m);
            (p.pin.take().filter(|(id, _, at)| *id == r.id() && at.elapsed() < PAIRING_HOLDS), p.generation)
        };
        let Some((_, mut h, _)) = taken else { return Err("that PIN has run out; choose the TV again for a new one".into()) };
        let res = airplay::pair_setup(&mut h, pin);
        drop(h);
        let mut p = held(m);
        match res {
            Err(e) => { p.fail(&r.id()); Err(e) }
            Ok(_) if p.generation != generation => Err("the app locked while pairing".into()),
            Ok(paired) => {
                let f = fingerprint(&paired.tv_key);
                p.approve = Some((r.id(), paired, Instant::now()));
                Ok(f)
            }
        }
    }

    /// The person approved the key's fingerprint: the pairing to keep.
    pub fn approve(m: &Mutex<Pairings>, r: &Receiver) -> Result<airplay::Paired, String> {
        let mut p = held(m);
        let taken = p.approve.take().filter(|(id, _, at)| *id == r.id() && at.elapsed() < PAIRING_HOLDS);
        let Some((_, paired, _)) = taken else { return Err("nothing is waiting to be paired; choose the TV again".into()) };
        p.failed.remove(&r.id());
        Ok(paired)
    }

    /// No PIN appeared on the TV, or the person turned the key down: nothing is kept.
    pub fn abort(m: &Mutex<Pairings>, r: &Receiver) {
        let mut p = held(m);
        let had = p.pin.take_if(|x| x.0 == r.id()).is_some() | p.approve.take_if(|x| x.0 == r.id()).is_some();
        if had { p.fail(&r.id()); }
    }
}

fn pairings() -> &'static Mutex<Pairings> {
    static P: OnceLock<Mutex<Pairings>> = OnceLock::new();
    P.get_or_init(Default::default)
}

/// Stop any cast (the app locked, or the person stopped it).
pub fn stop() {
    if let Some(c) = casting().lock().unwrap_or_else(|e| e.into_inner()).take() { let _ = c.orders.send(Order::Stop); }
}

/// The app locked: no cast, and no pairing left half done.
pub fn locked() {
    stop();
    held(pairings()).clear();
}

// a receiver that proved what it is, ready for the film's link
enum Ready {
    Cast(Box<Proven<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>>),
    AirPlay(airplay::Proven),
}

const TVS: &str = "tvs.sealed";

// this device's address on the receiver's network: the one a connection to it leaves from
fn lan_address(to: SocketAddr) -> Result<IpAddr, String> {
    let s = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).map_err(|e| e.to_string())?;
    s.connect(to).map_err(|e| e.to_string())?;
    Ok(s.local_addr().map_err(|e| e.to_string())?.ip())
}

/// What the receivers play as it is: MP4 with H.264 or HEVC and AAC.
pub fn casts_direct(container: &str, mime: Option<&str>) -> bool {
    let Some(m) = mime else { return false };
    matches!(container, "mp4" | "m4v" | "mov") && m.starts_with("video/mp4")
        && (m.contains("avc1") || m.contains("hvc1") || m.contains("hev1"))
        && m.split("codecs=").nth(1).is_some_and(|c| c.split(',').filter(|x| !x.contains("avc1") && !x.contains("hvc1") && !x.contains("hev1")).all(|x| x.contains("mp4a.40")))
}

/// What movies_cast.rs adds to the device (an extension: the device itself is commonty-app-device's)
pub trait MoviesCastExt {
    fn paired_tvs(&self) -> Result<std::collections::BTreeMap<String, airplay::Paired>, String>;
    fn keep_tvs(&self, tvs: &std::collections::BTreeMap<String, airplay::Paired>) -> Result<(), String>;
    fn airplay_proven(&self, receiver: &Receiver, action: &Value) -> Result<Result<airplay::Proven, Value>, String>;
    fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String>;
}

impl MoviesCastExt for Device {
    // the AirPlay TVs paired here, by their own id, sealed to this device's key
    fn paired_tvs(&self) -> Result<std::collections::BTreeMap<String, airplay::Paired>, String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        match std::fs::read(self.dir.join("movies").join(TVS)) {
            Ok(b) => serde_json::from_slice(&key.unseal(&b).map_err(|e| e.to_string())?).map_err(|e| e.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    fn keep_tvs(&self, tvs: &std::collections::BTreeMap<String, airplay::Paired>) -> Result<(), String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let sealed = commonty_storage::keys::seal_to(&key.seal_public(), &serde_json::to_vec(tvs).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
        let dir = self.dir.join("movies");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        commonty_storage::boxes::atomic_write(&dir, TVS, &sealed, None).map_err(|e| e.to_string())
    }

    // an AirPlay TV's proof: pair-verify against the key paired here; a TV not
    // paired yet goes through Pairings, each step the person's own
    fn airplay_proven(&self, receiver: &Receiver, action: &Value) -> Result<Result<airplay::Proven, Value>, String> {
        let mut tvs = self.paired_tvs()?;
        let paired = match tvs.get(&receiver.tv) {
            Some(p) => p.clone(),
            None => {
                let pin = action["pin"].as_str().filter(|p| p.len() == 4 && p.bytes().all(|b| b.is_ascii_digit()));
                if action["approve"] == true {
                    let p = Pairings::approve(pairings(), receiver)?;
                    tvs.insert(receiver.tv.clone(), p.clone());
                    self.keep_tvs(&tvs)?;
                    p
                } else if let Some(pin) = pin {
                    return Ok(Err(json!({ "fingerprint": Pairings::pin(pairings(), receiver, pin)? })));
                } else {
                    Pairings::start(pairings(), receiver)?;
                    return Ok(Err(json!({ "pin": true, "device": receiver.tv })));
                }
            }
        };
        airplay::pair_verify(airplay::Http::connect(receiver.addr)?, &paired).map(Ok)
    }

    /// The window's cast requests: `castFind`, `castStart` (an AirPlay TV not
    /// paired yet answers `pin` and its `device` id, then takes `pin` and
    /// answers the key's `fingerprint`, then takes `approve`; one whose key
    /// changed answers `changed`), `castAbort`, `castForget`, `castControl`,
    /// `castStop`, `castState`.
    fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        let sitting = self.this_sitting().ok_or("locked")?;
        match action["do"].as_str().unwrap_or_default() {
            "castFind" => {
                let list = discover(Duration::from_millis(1500));
                *found().lock().unwrap_or_else(|e| e.into_inner()) = list.clone();
                Ok(json!({ "receivers": list.iter().map(|r| json!({ "id": r.id(), "name": r.name, "kind": if r.kind == Kind::Cast { "cast" } else { "airplay" } })).collect::<Vec<_>>() }))
            }
            "castStart" => {
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = found().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id() == id).cloned().ok_or("that TV is not here now")?;
                let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
                let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
                let (total, container, mime, secs) = self.movie_cast_info(&video)?;
                if !casts_direct(&container, mime.as_deref()) {
                    return Err("this film needs converting, which casting does not do yet; play it here".into());
                }
                stop();
                // the TV proves what it is before anything of the film is served or sent
                let mut ready = match receiver.kind {
                    Kind::Cast => {
                        let (s, cert) = tls_to(receiver.addr)?;
                        Ready::Cast(Box::new(device_auth(s, &cert, auth::CAST_ROOTS)?))
                    }
                    Kind::AirPlay => match self.airplay_proven(&receiver, action) {
                        Ok(Ok(tv)) => Ready::AirPlay(tv),
                        Ok(Err(ask)) => return Ok(ask),
                        Err(e) if e == airplay::KEY_CHANGED => return Ok(json!({ "changed": true })),
                        Err(e) => return Err(e),
                    },
                };
                // the film, decrypted here, served on this device's LAN address to the TV alone
                let (h, v2) = (app.clone(), video.clone());
                let read: commonty_movies_convert::serve::Ranges = Arc::new(move |at, len| tauri::Manager::state::<commonty_app_device::device::Device>(&h).movie_range(&v2, at, len));
                let serving = commonty_movies_convert::serve::start(lan_address(receiver.addr)?, total, "video/mp4", read, commonty_movies_convert::serve::Peer::FirstAddress)
                    .map_err(|e| e.to_string())?;
                let url = serving.url.clone();
                let (tx, rx) = mpsc::channel();
                let state = Arc::new(Mutex::new(State { at: from, ..Default::default() }));
                let (st, m) = (state.clone(), mime.unwrap_or_default());
                let mut session = String::new();
                if let Ready::AirPlay(tv) = &mut ready {
                    session = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
                    airplay_play(tv, &session, &url, from, secs)?;
                }
                std::thread::spawn(move || {
                    let res = match ready {
                        Ready::Cast(s) => cast_play(*s, &url, m.split(';').next().unwrap_or("video/mp4"), from, rx, st.clone()),
                        Ready::AirPlay(tv) => airplay_session(tv, &session, from, rx, st.clone()),
                    };
                    if let Err(e) = res { st.lock().unwrap_or_else(|e| e.into_inner()).error.get_or_insert(e); }
                });
                let mut on = casting().lock().unwrap_or_else(|e| e.into_inner());
                // locked meanwhile: `locked` found none to stop, so this one is
                if !sitting.now() { let _ = tx.send(Order::Stop); return Err("locked".into()); }
                *on = Some(Casting { orders: tx, state, receiver, video, _serving: serving });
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
            "castAbort" => {
                // no PIN appeared on the TV, or the person turned its key down
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                if let Some(r) = found().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id() == id) {
                    Pairings::abort(pairings(), r);
                }
                Ok(json!({ "ok": true }))
            }
            "castForget" => {
                // the person's choice, after a TV's key changed: pair it again from scratch
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = found().lock().unwrap_or_else(|e| e.into_inner()).iter().find(|r| r.id() == id).cloned().ok_or("that TV is not here now")?;
                let mut tvs = self.paired_tvs()?;
                if tvs.remove(&receiver.tv).is_some() { self.keep_tvs(&tvs)?; }
                Ok(json!({ "ok": true }))
            }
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
            Receiver { name: "Living Room TV".into(), kind: Kind::Cast, addr: "192.168.1.40:8009".parse().unwrap(), tv: "1".into() },
            Receiver { name: "Bedroom".into(), kind: Kind::AirPlay, addr: "192.168.1.41:7000".parse().unwrap(), tv: "1".into() },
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
        assert_eq!(unframe(&f[4..]), Some(Msg { ns: NS_RECEIVER.into(), src: "sender-0".into(), text: "{\"type\":\"LAUNCH\"}".into(), bin: vec![] }));
        let long = "x".repeat(300);
        assert_eq!(unframe(&frame("a", "b", "c", &long)[4..]).unwrap().text, long);
        assert_eq!(unframe(&[0x32, 0x05, b'a']), None);
        let b = frame_with("a", "b", auth::NS_DEVICEAUTH, &[0, 255, 7], true);
        assert_eq!(unframe(&b[4..]).unwrap().bin, [0, 255, 7]);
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

    const URL: &str = "http://192.168.1.2:5000/tok";

    // a fake Chromecast over a plain socket: it answers device authentication
    // with `answer(nonce)`, then the launch, the load, pings and status; it
    // keeps every message it got (namespace, type, and "+url" if it carried the URL)
    fn fake_cast(answer: impl FnOnce(&[u8]) -> Vec<u8> + Send + 'static) -> (SocketAddr, std::thread::JoinHandle<Vec<String>>) {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let tv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut seen = Vec::new();
            let mut answer = Some(answer);
            let send = |s: &mut TcpStream, ns: &str, v: Value| s.write_all(&frame("receiver-0", "sender-0", ns, &v.to_string())).unwrap();
            while let Ok(m) = read_message(&mut s) {
                let url = if m.text.contains(URL) || String::from_utf8_lossy(&m.bin).contains(URL) { " +url" } else { "" };
                if m.ns == auth::NS_DEVICEAUTH {
                    seen.push(format!("{} CHALLENGE{url}", m.ns));
                    let challenge = auth::fields(&m.bin).unwrap().into_iter().find_map(|(n, v)| match v { auth::Pb::Bytes(b) if n == 1 => Some(b.to_vec()), _ => None }).unwrap();
                    let nonce = auth::fields(&challenge).unwrap().into_iter().find_map(|(n, v)| match v { auth::Pb::Bytes(b) if n == 2 => Some(b.to_vec()), _ => None }).unwrap();
                    if let Some(a) = answer.take() { s.write_all(&frame_with("receiver-0", "sender-0", auth::NS_DEVICEAUTH, &a(&nonce), true)).unwrap(); }
                    continue;
                }
                let v: Value = serde_json::from_str(&m.text).unwrap_or(Value::Null);
                let t = v["type"].as_str().unwrap_or_default().to_string();
                seen.push(format!("{} {t}{url}", m.ns));
                match t.as_str() {
                    "LAUNCH" => {
                        send(&mut s, NS_HEARTBEAT, json!({ "type": "PING" }));
                        send(&mut s, NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": DEFAULT_RECEIVER, "transportId": "web-7" }] } }));
                    }
                    "LOAD" => {
                        assert_eq!(v["currentTime"], 42.0);
                        send(&mut s, NS_MEDIA, json!({ "type": "MEDIA_STATUS", "status": [{ "mediaSessionId": 3, "currentTime": 42.5, "playerState": "PLAYING" }] }));
                    }
                    "SEEK" => assert_eq!((v["mediaSessionId"].as_i64(), v["currentTime"].as_f64()), (Some(3), Some(90.0))),
                    "STOP" if m.ns == NS_RECEIVER => break,
                    _ => {}
                }
            }
            seen
        });
        (addr, tv)
    }

    fn connect(addr: SocketAddr) -> TcpStream {
        let s = TcpStream::connect(addr).unwrap();
        s.set_read_timeout(Some(Duration::from_millis(100))).unwrap();
        s
    }

    // a device's answer: its signature, certificate and chain, and the nonce it echoes
    fn auth_reply(sig: &[u8], leaf: &[u8], chain: &[&[u8]], nonce: &[u8]) -> Vec<u8> {
        let mut r = Vec::new();
        field_bytes(&mut r, 1, sig);
        field_bytes(&mut r, 2, leaf);
        for c in chain { field_bytes(&mut r, 3, c); }
        r.extend_from_slice(&[0x20, 0x01]);
        field_bytes(&mut r, 5, nonce);
        r.extend_from_slice(&[0x30, 0x01]);
        let mut m = Vec::new();
        field_bytes(&mut m, 2, &r);
        m
    }

    // a test Cast PKI, made here so no key is kept: a root, an intermediate,
    // a device certificate on an RSA key, and two TLS certificates for today
    struct Pki {
        root: Vec<u8>,
        ica: Vec<u8>,
        leaf: Vec<u8>,
        tls: Vec<u8>,
        other_tls: Vec<u8>,
    }

    fn rsa_key() -> &'static [u8] {
        static K: OnceLock<Vec<u8>> = OnceLock::new();
        K.get_or_init(|| {
            use rsa::pkcs8::EncodePrivateKey;
            <rsa::PrivateKey as rsa::Generate>::generate().to_pkcs8_der().unwrap().as_bytes().to_vec()
        })
    }

    fn pki(leaf_from: (i32, u8, u8), leaf_to: (i32, u8, u8)) -> Pki {
        use rcgen::{BasicConstraints, CertificateParams, DistinguishedName, DnType, IsCa, Issuer, KeyPair, KeyUsagePurpose};
        let params = |cn: &str, ca: bool, from: (i32, u8, u8), to: (i32, u8, u8)| {
            let mut p = CertificateParams::new(Vec::<String>::new()).unwrap();
            p.distinguished_name = DistinguishedName::new();
            p.distinguished_name.push(DnType::CommonName, cn);
            if ca { p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained); }
            p.key_usages = if ca { vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::DigitalSignature] } else { vec![KeyUsagePurpose::DigitalSignature] };
            p.not_before = rcgen::date_time_ymd(from.0, from.1, from.2);
            p.not_after = rcgen::date_time_ymd(to.0, to.1, to.2);
            p
        };
        let (root_p, root_k) = (params("Test Cast Root", true, (2020, 1, 1), (2060, 1, 1)), KeyPair::generate().unwrap());
        let root = root_p.self_signed(&root_k).unwrap().der().to_vec();
        let root_i = Issuer::new(root_p, root_k);
        let (ica_p, ica_k) = (params("Test Cast ICA", true, (2020, 1, 1), (2060, 1, 1)), KeyPair::generate().unwrap());
        let ica = ica_p.signed_by(&ica_k, &root_i).unwrap().der().to_vec();
        let ica_i = Issuer::new(ica_p, ica_k);
        let leaf_k = KeyPair::from_pkcs8_der_and_sign_algo(&rsa_key().into(), &rcgen::PKCS_RSA_SHA256).unwrap();
        let leaf = params("Test Chromecast", false, leaf_from, leaf_to).signed_by(&leaf_k, &ica_i).unwrap().der().to_vec();
        let today = |d: i64| {
            let days = unix_now().div_euclid(86400) + d;
            // civil from days (Howard Hinnant)
            let z = days + 719468;
            let era = z.div_euclid(146097);
            let doe = z - era * 146097;
            let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
            let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
            let mp = (5 * doy + 2) / 153;
            let dd = (doy - (153 * mp + 2) / 5 + 1) as u8;
            let m = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
            ((yoe + era * 400 + i64::from(m <= 2)) as i32, m, dd)
        };
        let tls = || params("tv", false, today(-1), today(1)).self_signed(&KeyPair::generate().unwrap()).unwrap().der().to_vec();
        Pki { root, ica, leaf, tls: tls(), other_tls: tls() }
    }

    fn sign(msg: &[u8]) -> Vec<u8> {
        let k = ring::signature::RsaKeyPair::from_pkcs8(rsa_key()).unwrap();
        let mut sig = vec![0u8; k.public().modulus_len()];
        k.sign(&ring::signature::RSA_PKCS1_SHA256, &ring::rand::SystemRandom::new(), msg, &mut sig).unwrap();
        sig
    }

    // a Chromecast whose chain reaches the test root, answering honestly
    #[test]
    fn a_cast_launches_loads_and_takes_orders() {
        let p = pki((2020, 1, 1), (2060, 1, 1));
        let (leaf, ica, tls) = (p.leaf.clone(), p.ica.clone(), p.tls.clone());
        let (addr, tv) = fake_cast(move |nonce| auth_reply(&sign(&[nonce, &tls].concat()), &leaf, &[&ica], nonce));
        let proven = device_auth(connect(addr), &p.tls, &[&p.root]).unwrap();
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        let st = state.clone();
        let sender = std::thread::spawn(move || cast_play(proven, URL, "video/mp4", 42.0, rx, st));
        let until = Instant::now() + Duration::from_secs(5);
        while !state.lock().unwrap().playing { assert!(Instant::now() < until, "never playing"); std::thread::sleep(Duration::from_millis(20)); }
        assert_eq!(state.lock().unwrap().at, 42.5);
        for o in [Order::Pause, Order::Seek(90.0), Order::Stop] { tx.send(o).unwrap(); }
        sender.join().unwrap().unwrap();
        assert_eq!(tv.join().unwrap(), [
            format!("{} CHALLENGE", auth::NS_DEVICEAUTH),
            format!("{NS_CONNECTION} CONNECT"), format!("{NS_RECEIVER} LAUNCH"), format!("{NS_HEARTBEAT} PONG"),
            format!("{NS_CONNECTION} CONNECT"), format!("{NS_MEDIA} LOAD +url"), format!("{NS_MEDIA} PAUSE"), format!("{NS_MEDIA} SEEK"),
            format!("{NS_MEDIA} STOP"), format!("{NS_RECEIVER} STOP"),
        ]);
    }

    // every way of failing the proof ends with the receiver told nothing but
    // the challenge: no launch, no load, no URL
    #[test]
    fn only_a_proven_chromecast_gets_the_link() {
        let p = pki((2020, 1, 1), (2060, 1, 1));
        let expired = pki((2020, 1, 1), (2020, 1, 2));
        let stranger = pki((2020, 1, 1), (2060, 1, 1));
        type Answer = Box<dyn FnOnce(&[u8]) -> Vec<u8> + Send>;
        fn boxed(f: impl FnOnce(&[u8]) -> Vec<u8> + Send + 'static) -> Answer { Box::new(f) }
        let honest = |p: &Pki| -> Answer { let (l, i, t) = (p.leaf.clone(), p.ica.clone(), p.tls.clone()); boxed(move |n: &[u8]| auth_reply(&sign(&[n, &t].concat()), &l, &[&i], n)) };
        let cases: Vec<(&str, Answer, Vec<&[u8]>, &str)> = vec![
            ("Google's pins", honest(&p), auth::CAST_ROOTS.to_vec(), "its chain reaches no Cast root"),
            // a root of the same name, not the pinned one
            ("a chain to a look-alike of the pin", honest(&p), vec![&stranger.root], "its chain does not verify"),
            ("a wrong nonce", { let (l, i, t) = (p.leaf.clone(), p.ica.clone(), p.tls.clone()); boxed(move |n: &[u8]| { let w = [n[0] ^ 1].iter().chain(&n[1..]).copied().collect::<Vec<_>>(); auth_reply(&sign(&[&w[..], &t].concat()), &l, &[&i], &w) }) }, vec![&p.root], "it did not answer our nonce"),
            ("an expired leaf", { let (l, i, t) = (expired.leaf.clone(), expired.ica.clone(), p.tls.clone()); boxed(move |n: &[u8]| auth_reply(&sign(&[n, &t].concat()), &l, &[&i], n)) }, vec![&expired.root], "a certificate in its chain is out of date"),
            ("a signature over another certificate", { let (l, i, o) = (p.leaf.clone(), p.ica.clone(), p.other_tls.clone()); boxed(move |n: &[u8]| auth_reply(&sign(&[n, &o].concat()), &l, &[&i], n)) }, vec![&p.root], "its signature is not over this connection"),
            ("no intermediate", { let (l, t) = (p.leaf.clone(), p.tls.clone()); boxed(move |n: &[u8]| auth_reply(&sign(&[n, &t].concat()), &l, &[], n)) }, vec![&p.root], "its chain reaches no Cast root"),
            ("an error", boxed(|_: &[u8]| { let mut m = Vec::new(); field_bytes(&mut m, 3, &[0x08, 0x00]); m }), vec![&p.root], "it answered with an error"),
        ];
        for (name, answer, pins, why) in cases {
            let (addr, tv) = fake_cast(answer);
            let err = device_auth(connect(addr), &p.tls, &pins).err().unwrap_or_else(|| panic!("{name}: accepted"));
            assert_eq!(err, format!("the TV could not prove it is a Chromecast: {why}"), "{name}");
            assert_eq!(tv.join().unwrap(), [format!("{} CHALLENGE", auth::NS_DEVICEAUTH)], "{name}");
        }
    }

    // an AirPlay TV that proves the key paired here: /play with the URL and
    // where to start, then /rate, /scrub and /stop, all on that connection
    #[test]
    fn airplay_plays_and_takes_orders() {
        let (l, addr) = airplay::tests::listener();
        let tv = airplay::tests::FakeTv { pin: "1234".into(), id: b"tv".to_vec(), key: [9; 32], watch: "Content-Location: http://lan/tok\nStart-Position: 0.250000".into() }.serve(l, 1);
        let paired = airplay::Paired { tv: b"tv".to_vec(), tv_key: tv_key([9; 32]), me: b"ME".to_vec(), seed: [1; 32] };
        let mut proven = airplay::pair_verify(airplay::Http::connect(addr).unwrap(), &paired).unwrap();
        airplay_play(&mut proven, "s1", "http://lan/tok", 25.0, 100.0).unwrap();
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Mutex::new(State::default()));
        for o in [Order::Pause, Order::Seek(30.0), Order::Stop] { tx.send(o).unwrap(); }
        airplay_session(proven, "s1", 25.0, rx, state.clone()).unwrap();
        assert_eq!(tv.join().unwrap(), ["POST /pair-verify HTTP/1.1", "POST /pair-verify HTTP/1.1", "POST /play HTTP/1.1 +url",
            "POST /rate?value=0.000000 HTTP/1.1", "POST /scrub?position=30.000 HTTP/1.1", "POST /stop HTTP/1.1"]);
        assert_eq!(state.lock().unwrap().at, 30.0);
    }

    fn tv_key(seed: [u8; 32]) -> [u8; 32] {
        ring::signature::KeyPair::public_key(&ring::signature::Ed25519KeyPair::from_seed_unchecked(&seed).unwrap()).as_ref().try_into().unwrap()
    }

    // a TV proving another long-term key than the one paired here (reset, or
    // not the TV at all) is refused before anything of the film is sent
    #[test]
    fn an_airplay_tv_with_another_key_gets_no_link() {
        let (l, addr) = airplay::tests::listener();
        let tv = airplay::tests::FakeTv { pin: "1234".into(), id: b"tv".to_vec(), key: [8; 32], watch: "http://lan/tok".into() }.serve(l, 1);
        let paired = airplay::Paired { tv: b"tv".to_vec(), tv_key: tv_key([9; 32]), me: b"ME".to_vec(), seed: [1; 32] };
        assert_eq!(airplay::pair_verify(airplay::Http::connect(addr).unwrap(), &paired).err().as_deref(), Some(airplay::KEY_CHANGED));
        let seen = tv.join().unwrap();
        assert_eq!(seen, ["POST /pair-verify HTTP/1.1"]);
        assert!(!seen.iter().any(|r| r.contains("/play") || r.contains("+url")));
    }

    fn airplay_tv(addr: SocketAddr) -> Receiver { Receiver { name: "Bedroom".into(), kind: Kind::AirPlay, addr, tv: "AA:BB:CC:DD:EE:FF".into() } }

    // a receiver that never shows a PIN: the person says so, and nothing is
    // kept, the PIN step is gone, and pairing it again has to wait
    #[test]
    fn a_tv_that_shows_no_pin_is_paired_with_nothing_kept() {
        let (l, addr) = airplay::tests::listener();
        let tv = airplay::tests::FakeTv { pin: "4821".into(), id: b"tv".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 1);
        let r = airplay_tv(addr);
        let p = Mutex::new(Pairings::default());
        Pairings::start(&p, &r).unwrap();
        Pairings::abort(&p, &r);
        assert!(Pairings::approve(&p, &r).is_err());
        assert!(Pairings::pin(&p, &r, "4821").is_err());
        assert!(Pairings::start(&p, &r).unwrap_err().starts_with("wait "));
        assert_eq!(tv.join().unwrap(), ["POST /pair-pin-start HTTP/1.1"]);
    }

    // a PIN is tried once; a wrong one keeps nothing and makes the next pairing wait
    #[test]
    fn a_pin_is_tried_once() {
        let (l, addr) = airplay::tests::listener();
        let tv = airplay::tests::FakeTv { pin: "4821".into(), id: b"tv".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 1);
        let r = airplay_tv(addr);
        let p = Mutex::new(Pairings::default());
        Pairings::start(&p, &r).unwrap();
        assert_eq!(Pairings::pin(&p, &r, "1111").unwrap_err(), "the TV did not take that PIN");
        assert!(Pairings::pin(&p, &r, "4821").is_err());
        assert!(Pairings::approve(&p, &r).is_err());
        assert!(Pairings::start(&p, &r).unwrap_err().starts_with("wait "));
        assert_eq!(tv.join().unwrap().len(), 3);
    }

    // the right PIN gives the key's fingerprint, and the key only on approval
    #[test]
    fn a_paired_key_is_kept_only_once_approved() {
        let pair = |p: &Mutex<Pairings>| {
            let (l, addr) = airplay::tests::listener();
            let tv = airplay::tests::FakeTv { pin: "4821".into(), id: b"tv".to_vec(), key: [9; 32], watch: "http://lan/tok".into() }.serve(l, 1);
            let r = airplay_tv(addr);
            Pairings::start(p, &r).unwrap();
            assert_eq!(Pairings::pin(p, &r, "4821").unwrap(), fingerprint(&tv_key([9; 32])));
            tv.join().unwrap();
            r
        };
        assert_eq!(fingerprint(&tv_key([9; 32])).len(), 19);
        let turned_down = Mutex::new(Pairings::default());
        let r = pair(&turned_down);
        Pairings::abort(&turned_down, &r);
        assert!(Pairings::approve(&turned_down, &r).is_err());
        let p = Mutex::new(Pairings::default());
        let r = pair(&p);
        assert_eq!(Pairings::approve(&p, &r).unwrap().tv_key, tv_key([9; 32]));
        assert!(Pairings::approve(&p, &r).is_err());
    }

    // a TV that stalls holds up neither another cast's pairing nor the app
    // locking, and what it answers after the lock is dropped
    #[test]
    fn a_stalling_tv_blocks_nothing() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (go, wait) = mpsc::channel::<()>();
        let tv = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut b = [0u8; 4096];
            let _ = s.read(&mut b);
            let _ = wait.recv();
            let _ = s.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        });
        let p = Arc::new(Mutex::new(Pairings::default()));
        let r = airplay_tv(addr);
        let (p2, r2) = (p.clone(), r.clone());
        let asking = std::thread::spawn(move || Pairings::start(&p2, &r2));
        std::thread::sleep(Duration::from_millis(200));
        // the lock is free while the TV stalls: another TV's step and the app locking go through
        let t0 = Instant::now();
        let other = Receiver { tv: "other".into(), ..airplay_tv("127.0.0.1:9".parse().unwrap()) };
        assert!(Pairings::approve(&p, &other).is_err());
        held(&p).clear();
        assert!(t0.elapsed() < Duration::from_millis(100), "{:?}", t0.elapsed());
        go.send(()).unwrap();
        assert_eq!(asking.join().unwrap().unwrap_err(), "the app locked while the TV was asked");
        assert!(held(&p).pin.is_none());
        tv.join().unwrap();
    }
}

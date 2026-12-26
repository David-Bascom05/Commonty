//! Casting (docs/design/movies.md, Casting): Google Cast and AirPlay
//! receivers on the home network, found by mDNS, and a film played on one.
//! A receiver fetches over plain HTTP, so this device serves the film's
//! bytes on its LAN address at a URL with a random 128-bit token
//! (commonty_movies_convert::serve, `Peer::FirstAddress`): only that URL,
//! (or in pieces under it: movies_cast_film.rs), only to the receiver's
//! address once it has first fetched it, and only while the cast lasts; it
//! stops when the cast stops, the app locks, or after ten minutes with
//! nothing asked. Accepted: anyone on the home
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
use crate::movies_cast_film::{Film, Media, Plays, Showing, Subs, Why};
use crate::movies_convert::MoviesConvertExt;
use commonty_movies_convert::plan::Target;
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
    Subtitles(Subs),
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

/// The receiver is asked how it stands this often while it plays: it says so
/// by itself only when something changes, and the window shows the time.
const ASK: Duration = Duration::from_secs(2);

// a film to load, at a place in it
fn load(media: &Media, at: f64, playing: bool, req: i64) -> Value {
    let mut m = json!({ "contentId": media.url, "contentType": media.mime, "streamType": "BUFFERED" });
    if media.pieces {
        m["hlsSegmentFormat"] = json!("fmp4");
        m["hlsVideoSegmentFormat"] = json!("fmp4");
    }
    if !media.subs.is_empty() {
        m["tracks"] = media.subs.iter().enumerate().map(|(n, (url, lang))| {
            let lang = if lang.is_empty() { "und" } else { lang };
            json!({ "trackId": n + 1, "type": "TEXT", "subtype": "SUBTITLES", "trackContentId": url, "trackContentType": "text/vtt", "language": lang, "name": format!("{} {lang}", n + 1) })
        }).collect();
    }
    let mut v = json!({ "type": "LOAD", "requestId": req, "autoplay": playing, "currentTime": at, "media": m });
    if !media.subs.is_empty() { v["activeTrackIds"] = shown(media.shown); }
    v
}

fn shown(sub: Option<usize>) -> Value { json!(sub.map(|n| n + 1).into_iter().collect::<Vec<_>>()) }

/// One cast on a Chromecast that proved itself: launch the Default Media
/// Receiver, load the film, then take orders until Stop, answering its
/// pings. A film it refuses, or that is served no more, is loaded anew as
/// `plays` says, where it stood.
pub fn cast_play(stream: Proven<impl Read + Write>, mut media: Media, plays: &dyn Plays, from: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    let Proven(mut stream) = stream;
    let io = |e: std::io::Error| e.to_string();
    let send = |s: &mut dyn Write, dest: &str, ns: &str, v: Value| s.write_all(&frame("sender-0", dest, ns, &v.to_string())).and_then(|_| s.flush());
    let now = || state.lock().unwrap_or_else(|e| e.into_inner());
    send(&mut stream, "receiver-0", NS_CONNECTION, json!({ "type": "CONNECT" })).map_err(io)?;
    send(&mut stream, "receiver-0", NS_RECEIVER, json!({ "type": "LAUNCH", "appId": DEFAULT_RECEIVER, "requestId": 1 })).map_err(io)?;
    let mut transport: Option<String> = None;
    // the film as loaded last: its number on the TV once the TV gives it,
    // the request that loaded it, and the numbers of those before
    let (mut on, mut loaded, mut before) = (None::<i64>, 0i64, i64::MIN);
    // whether it is to play once loaded
    let mut playing = true;
    let mut again: Option<Why> = None;
    let mut waiting_for: std::collections::VecDeque<Order> = Default::default();
    let mut req = 2i64;
    let (mut idle, mut asked) = (Instant::now(), Instant::now());
    now().at = from;
    loop {
        waiting_for.extend(orders.try_iter());
        // orders wait until the film is loaded, but for Stop
        if on.is_none() && waiting_for.contains(&Order::Stop) {
            if transport.is_some() { let _ = send(&mut stream, "receiver-0", NS_RECEIVER, json!({ "type": "STOP", "requestId": req + 1 })); }
            return Ok(());
        }
        if let (Some(t), Some(id)) = (&transport, on) {
            while let (None, Some(o)) = (again, waiting_for.pop_front()) {
                req += 1;
                let v = match &o {
                    Order::Play => {
                        playing = true;
                        // paused for so long that nothing serves it any more
                        if plays.stale().0 { again = Some(Why::Stale); break; }
                        json!({ "type": "PLAY", "mediaSessionId": id, "requestId": req })
                    }
                    Order::Pause => { playing = false; json!({ "type": "PAUSE", "mediaSessionId": id, "requestId": req }) }
                    Order::Seek(s) => {
                        now().at = *s;
                        if plays.stale().0 { again = Some(Why::Stale); break; }
                        json!({ "type": "SEEK", "mediaSessionId": id, "currentTime": s, "requestId": req })
                    }
                    Order::Subtitles(s) => match plays.subtitles(*s)? {
                        Some(m) => {
                            media = m;
                            (before, on, loaded) = (id, None, req);
                            load(&media, now().at, playing, req)
                        }
                        None => {
                            media.shown = s.text;
                            json!({ "type": "EDIT_TRACKS_INFO", "mediaSessionId": id, "activeTrackIds": shown(s.text), "requestId": req })
                        }
                    },
                    Order::Stop => {
                        let _ = send(&mut stream, t, NS_MEDIA, json!({ "type": "STOP", "mediaSessionId": id, "requestId": req }));
                        let _ = send(&mut stream, "receiver-0", NS_RECEIVER, json!({ "type": "STOP", "requestId": req + 1 }));
                        return Ok(());
                    }
                };
                send(&mut stream, t, NS_MEDIA, v).map_err(io)?;
                if on.is_none() { break; }
            }
            if plays.stale().1 { again = Some(Why::Stale); }
        }
        if let (Some(t), Some(why)) = (&transport, again.take()) {
            let refused = "the TV could not play this";
            // a TV that would not play it is given it converted, if it can be
            let next = plays.again(why).unwrap_or_else(|e| { eprintln!("movies: nothing more to give the TV: {e}"); None });
            let Some(m) = next else {
                now().error = Some(refused.into());
                return Err(refused.into());
            };
            media = m;
            req += 1;
            (before, on, loaded) = (on.unwrap_or(before), None, req);
            send(&mut stream, t, NS_MEDIA, load(&media, now().at, playing, req)).map_err(io)?;
        }
        if let (Some(t), Some(id), true) = (&transport, on, asked.elapsed() > ASK) {
            asked = Instant::now();
            req += 1;
            send(&mut stream, t, NS_MEDIA, json!({ "type": "GET_STATUS", "mediaSessionId": id, "requestId": req })).map_err(io)?;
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
                    loaded = req;
                    send(&mut stream, &t, NS_MEDIA, load(&media, from, true, req)).map_err(io)?;
                    transport = Some(t);
                }
            }
            (NS_MEDIA, "MEDIA_STATUS") => {
                for s in v["status"].as_array().into_iter().flatten() {
                    let id = s["mediaSessionId"].as_i64();
                    // the film loaded before this one, still saying how it went
                    if id.is_some_and(|i| i <= before) { continue; }
                    let gone = s["playerState"] == "IDLE";
                    if s["idleReason"] == "ERROR" {
                        // of a load the TV refuses it says so by its request too
                        if on.is_some() && on == id { again = Some(if plays.stale().0 { Why::Stale } else { Why::Refused }); }
                        continue;
                    }
                    if !gone && id.is_some() { on = id; }
                    let mut st = now();
                    if let Some(t) = s["currentTime"].as_f64().filter(|_| !gone) { st.at = t; }
                    if let Some(p) = s["playerState"].as_str() {
                        st.playing = p == "PLAYING" || p == "BUFFERING";
                        // paused or played on from the TV's own remote
                        if !gone { playing = p != "PAUSED"; }
                    }
                    if s["idleReason"] == "FINISHED" { st.ended = true; }
                    let stalled = s["playerState"] == "BUFFERING";
                    drop(st);
                    if stalled && plays.stale().0 { again = Some(Why::Stale); }
                }
            }
            (NS_MEDIA, "LOAD_FAILED") if v["requestId"].as_i64().is_none_or(|r| r == loaded) => again = Some(if plays.stale().0 { Why::Stale } else { Why::Refused }),
            (NS_RECEIVER, "LAUNCH_ERROR") => {
                let why = "the TV would not play this".to_string();
                now().error = Some(why.clone());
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

/// The orders for a film playing on an AirPlay TV, until Stop. One served no
/// more, or whose subtitles change, is begun anew where it stood.
pub fn airplay_session(mut tv: airplay::Proven, session: &str, plays: &dyn Plays, from: f64, total_secs: f64, orders: mpsc::Receiver<Order>, state: Arc<Mutex<State>>) -> Result<(), String> {
    let now = || state.lock().unwrap_or_else(|e| e.into_inner());
    // AirPlay answers no status here: the time is kept from the orders
    let mut began = (Instant::now(), from);
    now().playing = true;
    loop {
        let order = orders.recv_timeout(Duration::from_millis(500));
        let (at, playing) = { let st = now(); (st.at, st.playing) };
        let (stale, at_once) = plays.stale();
        let media = match order {
            Ok(Order::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => { let _ = airplay(&mut tv, session, "/stop", ""); return Ok(()); }
            Ok(Order::Subtitles(s)) => plays.subtitles(s)?,
            Ok(Order::Play) if stale => plays.again(Why::Stale)?,
            Ok(Order::Play) => { airplay(&mut tv, session, "/rate?value=1.000000", "")?; began = (Instant::now(), at); now().playing = true; None }
            Ok(Order::Pause) => { airplay(&mut tv, session, "/rate?value=0.000000", "")?; now().playing = false; None }
            Ok(Order::Seek(s)) => {
                now().at = s;
                began = (Instant::now(), s);
                if stale { plays.again(Why::Stale)? } else { airplay(&mut tv, session, &format!("/scrub?position={s:.3}"), "")?; None }
            }
            Err(mpsc::RecvTimeoutError::Timeout) if at_once && playing => plays.again(Why::Stale)?,
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        };
        if let Some(m) = media {
            let at = now().at;
            airplay_play(&mut tv, session, &m.url, at, total_secs)?;
            began = (Instant::now(), at);
            now().playing = true;
        }
        let mut st = now();
        if st.playing { st.at = began.1 + began.0.elapsed().as_secs_f64(); }
    }
}

// ---- the device's one cast at a time

struct Casting {
    orders: mpsc::Sender<Order>,
    state: Arc<Mutex<State>>,
    receiver: Receiver,
    video: String,
    // the film served to the receiver, ended when this goes
    showing: Arc<Showing>,
}
impl Drop for Casting {
    fn drop(&mut self) { self.showing.end(); }
}
fn casting() -> &'static Mutex<Option<Casting>> {
    static C: OnceLock<Mutex<Option<Casting>>> = OnceLock::new();
    C.get_or_init(Default::default)
}
// the TVs last found on this network
#[derive(Default)]
struct Found(Vec<Receiver>);
impl commonty_app_device::sitting::OfSitting for Found {
    const APP: &'static str = "movies";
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

/// The subtitles the window chose: a text one by its number, or a picture one.
fn chosen(action: &Value) -> Subs {
    let n = |k: &str| action[k].as_u64().filter(|n| *n < 1000);
    let burn = n("burn").filter(|n| *n < 32).map(|n| n as u32);
    Subs { text: if burn.is_some() { None } else { n("sub").map(|n| n as usize) }, burn }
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
    fn movie_cast_film(&self, app: &tauri::AppHandle, video: &str) -> Result<Film, String>;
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

    // a film to be cast: what it is, and how it is read and converted here
    fn movie_cast_film(&self, app: &tauri::AppHandle, video: &str) -> Result<Film, String> {
        let v = self.movie_cast_info(video)?;
        let track = |kind: &str| v.tracks.iter().find(|t| t.kind == kind).map(|t| t.codec.clone());
        let of = |app: &tauri::AppHandle| (app.clone(), video.to_string());
        let ((a1, v1), (a2, v2), (a3, v3)) = (of(app), of(app), of(app));
        Ok(Film {
            size: v.size,
            mime: commonty_movies_core::probe::mime(&v.tracks, v.container == "webm"),
            picture: track("video").unwrap_or_default(),
            sound: track("audio"),
            ms: v.duration_ms,
            subs: v.subtitles.iter().map(|(lang, _)| lang.clone()).collect(),
            read: Arc::new(move |at, len| tauri::Manager::state::<Device>(&a1).movie_range(&v1, at, len)),
            subtitle: Arc::new(move |n| {
                let got = tauri::Manager::state::<Device>(&a2).movies(&json!({ "do": "subtitle", "video": v2, "n": n }))?;
                got["vtt"].as_str().map(str::to_string).ok_or_else(|| "no such subtitle".into())
            }),
            convert: Arc::new(move |from, copy, burn| tauri::Manager::state::<Device>(&a3).movie_convert_begin(&a3, &v3, from, Target::for_link(12_000), copy, burn).map(|c| (c.0, c.1))),
            container: v.container,
        })
    }

    /// The window's cast requests: `castFind`, `castStart` (an AirPlay TV not
    /// paired yet answers `pin` and its `device` id, then takes `pin` and
    /// answers the key's `fingerprint`, then takes `approve`; one whose key
    /// changed answers `changed`), `castAbort`, `castForget`, `castControl`,
    /// `castStop`, `castState`.
    fn movies_cast(&self, app: &tauri::AppHandle, action: &Value) -> Result<Value, String> {
        self.movies_unlocked()?;
        let sitting = self.this_sitting().ok_or("locked")?;
        let known = |id: &str| sitting.memory(|f: &mut Found| f.0.iter().find(|r| r.id() == id).cloned()).flatten();
        match action["do"].as_str().unwrap_or_default() {
            "castFind" => {
                let list = discover(Duration::from_millis(1500));
                sitting.memory(|f: &mut Found| f.0 = list.clone()).ok_or("locked")?;
                Ok(json!({ "receivers": list.iter().map(|r| json!({ "id": r.id(), "name": r.name, "kind": if r.kind == Kind::Cast { "cast" } else { "airplay" } })).collect::<Vec<_>>() }))
            }
            "castStart" => {
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = known(id).ok_or("that TV is not here now")?;
                let video = action["video"].as_str().filter(|v| commonty_movies_core::progress::ok_id(v)).ok_or("say which video")?.to_string();
                let from = action["from"].as_f64().unwrap_or(0.0).max(0.0);
                let subs = chosen(action);
                let film = self.movie_cast_film(app, &video)?;
                let (itself, secs) = (casts_direct(&film.container, film.mime.as_deref()), film.ms as f64 / 1000.0);
                let to = lan_address(receiver.addr)?;
                stop();
                // begun here, when it must be converted; nothing is served yet
                let ready = |film| Showing::new(film, itself, to, receiver.kind == Kind::Cast, subs, from).map(Arc::new);
                // the TV proves what it is before anything of the film is served or sent
                let (tv, showing) = match receiver.kind {
                    // a Chromecast's connection does not wait for a conversion to begin
                    Kind::Cast => {
                        let showing = ready(film)?;
                        let (s, cert) = tls_to(receiver.addr)?;
                        (Ready::Cast(Box::new(device_auth(s, &cert, auth::CAST_ROOTS)?)), showing)
                    }
                    Kind::AirPlay => match self.airplay_proven(&receiver, action) {
                        Ok(Ok(tv)) => (Ready::AirPlay(tv), ready(film)?),
                        Ok(Err(ask)) => return Ok(ask),
                        Err(e) if e == airplay::KEY_CHANGED => return Ok(json!({ "changed": true })),
                        Err(e) => return Err(e),
                    },
                };
                let mut tv = tv;
                // the film, decrypted here, served on this device's LAN address to the TV alone
                let media = showing.serve()?;
                let (tx, rx) = mpsc::channel();
                let state = Arc::new(Mutex::new(State { at: from, ..Default::default() }));
                let (st, plays) = (state.clone(), showing.clone());
                let mut session = String::new();
                if let Ready::AirPlay(tv) = &mut tv {
                    session = hex::encode(commonty_storage::crypto::random_bytes::<16>().map_err(|e| e.to_string())?);
                    airplay_play(tv, &session, &media.url, from, secs)?;
                }
                std::thread::spawn(move || {
                    let res = match tv {
                        Ready::Cast(s) => cast_play(*s, media, &*plays, from, rx, st.clone()),
                        Ready::AirPlay(tv) => airplay_session(tv, &session, &*plays, from, secs, rx, st.clone()),
                    };
                    plays.end();
                    if let Err(e) = res { st.lock().unwrap_or_else(|e| e.into_inner()).error.get_or_insert(e); }
                });
                let mut on = casting().lock().unwrap_or_else(|e| e.into_inner());
                // locked meanwhile: `locked` found none to stop, so this one is
                if !sitting.now() { showing.end(); let _ = tx.send(Order::Stop); return Err("locked".into()); }
                *on = Some(Casting { orders: tx, state, receiver, video, showing });
                Ok(json!({ "ok": true }))
            }
            "castControl" => {
                let order = match action["what"].as_str().unwrap_or_default() {
                    "play" => Order::Play,
                    "pause" => Order::Pause,
                    "seek" => Order::Seek(action["at"].as_f64().ok_or("say where")?.max(0.0)),
                    "subtitles" => Order::Subtitles(chosen(action)),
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
                if let Some(r) = known(id) {
                    Pairings::abort(pairings(), &r);
                }
                Ok(json!({ "ok": true }))
            }
            "castForget" => {
                // the person's choice, after a TV's key changed: pair it again from scratch
                let id = action["receiver"].as_str().ok_or("say which TV")?;
                let receiver = known(id).ok_or("that TV is not here now")?;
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

    // a film as it is, with nothing else to give when the TV refuses it
    fn itself(url: &str) -> Media { Media { url: url.into(), mime: "video/mp4".into(), pieces: false, subs: Vec::new(), shown: None } }
    struct Once;
    impl Plays for Once {
        fn again(&self, _: Why) -> Result<Option<Media>, String> { Ok(None) }
        fn subtitles(&self, _: Subs) -> Result<Option<Media>, String> { Ok(None) }
        fn stale(&self) -> (bool, bool) { (false, false) }
    }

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
        let sender = std::thread::spawn(move || cast_play(proven, itself(URL), &Once, 42.0, rx, st));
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

    // what a film gives when it is asked again: each time another address; and
    // whether what is loaded is served no more
    #[derive(Default)]
    struct More { asked: Mutex<Vec<String>>, stale: std::sync::atomic::AtomicBool, left: std::sync::atomic::AtomicUsize }
    impl More {
        fn next(&self, what: String) -> Option<Media> {
            use std::sync::atomic::Ordering::SeqCst;
            let mut a = self.asked.lock().unwrap();
            a.push(what);
            self.stale.store(false, SeqCst);
            self.left.try_update(SeqCst, SeqCst, |n| n.checked_sub(1)).ok()?;
            let subs = vec![("http://tv/t0.vtt".to_string(), "eng".to_string()), ("http://tv/t1.vtt".to_string(), String::new())];
            Some(Media { url: format!("http://tv/{}/m.m3u8", a.len()), mime: "application/vnd.apple.mpegurl".into(), pieces: true, subs, shown: Some(1) })
        }
    }
    impl Plays for More {
        fn again(&self, why: Why) -> Result<Option<Media>, String> { Ok(self.next(format!("{why:?}"))) }
        fn subtitles(&self, s: Subs) -> Result<Option<Media>, String> { Ok(if s.burn.is_some() { self.next("burn".into()) } else { None }) }
        fn stale(&self) -> (bool, bool) { (self.stale.load(std::sync::atomic::Ordering::SeqCst), false) }
    }

    // a proven TV at the other end of a socket: it is told what it is sent,
    // and says what the test says
    struct Tv { s: TcpStream, orders: mpsc::Sender<Order>, state: Arc<Mutex<State>>, plays: Arc<More>, cast: std::thread::JoinHandle<Result<(), String>> }
    impl Tv {
        fn playing(left: usize) -> Tv {
            let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let ours = connect(l.local_addr().unwrap());
            let (s, _) = l.accept().unwrap();
            s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            let (orders, rx) = mpsc::channel();
            let (state, plays) = (Arc::new(Mutex::new(State::default())), Arc::new(More { left: left.into(), ..Default::default() }));
            let (st, p) = (state.clone(), plays.clone());
            let cast = std::thread::spawn(move || cast_play(Proven(ours), itself(URL), &*p, 42.0, rx, st));
            let mut tv = Tv { s, orders, state, plays, cast };
            tv.told("LAUNCH");
            tv.say(NS_RECEIVER, json!({ "type": "RECEIVER_STATUS", "status": { "applications": [{ "appId": DEFAULT_RECEIVER, "transportId": "web-7" }] } }));
            tv
        }
        fn say(&mut self, ns: &str, v: Value) { self.s.write_all(&frame("web-7", "sender-0", ns, &v.to_string())).unwrap(); }
        fn status(&mut self, id: i64, more: Value) {
            let mut s = json!({ "mediaSessionId": id });
            s.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
            self.say(NS_MEDIA, json!({ "type": "MEDIA_STATUS", "requestId": 0, "status": [s] }));
        }
        // the next message of this kind
        fn told(&mut self, kind: &str) -> Value {
            loop {
                let m = read_message(&mut self.s).unwrap_or_else(|e| panic!("never told {kind}: {e}"));
                let v: Value = serde_json::from_str(&m.text).unwrap();
                if v["type"] == kind { return v; }
            }
        }
        fn order(&self, o: Order) { self.orders.send(o).unwrap(); }
        fn asked(&self) -> Vec<String> { self.plays.asked.lock().unwrap().clone() }
    }

    // a TV that would not play the film is given it once more, where it was
    // to begin; what it still says of the first is not of the second
    #[test]
    fn a_film_the_tv_refuses_is_loaded_converted() {
        let mut tv = Tv::playing(1);
        let first = tv.told("LOAD");
        assert_eq!((first["media"]["contentId"].as_str(), first["media"]["hlsSegmentFormat"].as_str()), (Some(URL), None));
        tv.say(NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": first["requestId"] }));
        tv.status(1, json!({ "playerState": "IDLE", "idleReason": "ERROR" }));
        let second = tv.told("LOAD");
        assert_eq!((second["media"]["contentId"].as_str(), second["media"]["hlsSegmentFormat"].as_str(), second["currentTime"].as_f64()), (Some("http://tv/1/m.m3u8"), Some("fmp4"), Some(42.0)));
        tv.say(NS_MEDIA, json!({ "type": "LOAD_FAILED", "requestId": first["requestId"] }));
        tv.status(2, json!({ "playerState": "PLAYING", "currentTime": 43.0 }));
        tv.order(Order::Pause);
        assert_eq!(tv.told("PAUSE")["mediaSessionId"], 2);
        assert_eq!((tv.asked(), tv.state.lock().unwrap().error.clone()), (vec!["Refused".to_string()], None));
        // and one it refuses too is the end, said
        tv.status(2, json!({ "playerState": "IDLE", "idleReason": "ERROR" }));
        assert_eq!(tv.cast.join().unwrap().unwrap_err(), "the TV could not play this");
        assert_eq!(tv.state.lock().unwrap().error.as_deref(), Some("the TV could not play this"));
    }

    // paused until nothing serves it any more: played on, it is loaded anew
    // where it stood, though it is not refused
    #[test]
    fn a_film_paused_for_long_goes_on_where_it_stood() {
        let mut tv = Tv::playing(1);
        tv.told("LOAD");
        tv.status(1, json!({ "playerState": "PLAYING", "currentTime": 600.0 }));
        tv.order(Order::Pause);
        tv.told("PAUSE");
        tv.status(1, json!({ "playerState": "PAUSED", "currentTime": 610.5 }));
        while tv.state.lock().unwrap().at != 610.5 { std::thread::sleep(Duration::from_millis(5)); }
        tv.plays.stale.store(true, std::sync::atomic::Ordering::SeqCst);
        tv.order(Order::Play);
        let v = tv.told("LOAD");
        assert_eq!((v["currentTime"].as_f64(), v["autoplay"].as_bool(), tv.asked()), (Some(610.5), Some(true), vec!["Stale".to_string()]));
        drop(tv.s);
    }

    // text subtitles are beside the film: told to show others, or none; a
    // picture one is burned in, and the film loaded anew, paused if it was
    #[test]
    fn subtitles_change_while_the_tv_plays() {
        let mut tv = Tv::playing(1);
        tv.told("LOAD");
        tv.status(1, json!({ "playerState": "PLAYING", "currentTime": 10.0 }));
        tv.order(Order::Subtitles(Subs { text: Some(0), burn: None }));
        assert_eq!(tv.told("EDIT_TRACKS_INFO")["activeTrackIds"], json!([1]));
        tv.order(Order::Subtitles(Subs::default()));
        assert_eq!(tv.told("EDIT_TRACKS_INFO")["activeTrackIds"], json!([]));
        tv.order(Order::Pause);
        tv.order(Order::Subtitles(Subs { text: None, burn: Some(3) }));
        let v = tv.told("LOAD");
        assert_eq!((v["autoplay"].as_bool(), v["currentTime"].as_f64(), v["activeTrackIds"].clone()), (Some(false), Some(10.0), json!([2])));
        let t = &v["media"]["tracks"];
        assert_eq!((t[0]["trackContentId"].as_str(), t[0]["language"].as_str(), t[1]["language"].as_str(), t[1]["trackId"].as_i64()), (Some("http://tv/t0.vtt"), Some("eng"), Some("und"), Some(2)));
        // told to stop before it has loaded, it stops
        tv.order(Order::Stop);
        tv.told("STOP");
        assert_eq!(tv.cast.join().unwrap(), Ok(()));
    }

    // a TV says how far it is only when something changes: it is asked
    #[test]
    fn a_playing_tv_is_asked_how_far_it_is() {
        let mut tv = Tv::playing(0);
        tv.told("LOAD");
        tv.status(1, json!({ "playerState": "PLAYING", "currentTime": 10.0 }));
        tv.told("GET_STATUS");
        tv.status(1, json!({ "playerState": "PLAYING", "currentTime": 12.0 }));
        tv.order(Order::Stop);
        tv.told("STOP");
        assert_eq!((tv.cast.join().unwrap(), tv.state.lock().unwrap().at), (Ok(()), 12.0));
    }

    // an AirPlay TV is begun anew the same way, on the connection it proved itself on
    #[test]
    fn an_airplay_tv_is_begun_anew_where_it_stood() {
        let (l, addr) = airplay::tests::listener();
        let tv = airplay::tests::FakeTv { pin: "1234".into(), id: b"tv".to_vec(), key: [9; 32], watch: "Content-Location: http://tv/1/m.m3u8\nStart-Position: 0.300000".into() }.serve(l, 1);
        let paired = airplay::Paired { tv: b"tv".to_vec(), tv_key: tv_key([9; 32]), me: b"ME".to_vec(), seed: [1; 32] };
        let proven = airplay::pair_verify(airplay::Http::connect(addr).unwrap(), &paired).unwrap();
        let (tx, rx) = mpsc::channel();
        for o in [Order::Pause, Order::Seek(30.0), Order::Subtitles(Subs { text: None, burn: Some(0) }), Order::Stop] { tx.send(o).unwrap(); }
        airplay_session(proven, "s1", &More { left: 1.into(), ..Default::default() }, 25.0, 100.0, rx, Default::default()).unwrap();
        assert_eq!(tv.join().unwrap()[2..], ["POST /rate?value=0.000000 HTTP/1.1", "POST /scrub?position=30.000 HTTP/1.1", "POST /play HTTP/1.1 +url", "POST /stop HTTP/1.1"]);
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
        airplay_session(proven, "s1", &Once, 25.0, 100.0, rx, state.clone()).unwrap();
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

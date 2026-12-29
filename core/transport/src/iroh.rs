// The transport on iroh: QUIC with hole punching, relays on our own boxes
// only, never n0's, and no address lookup of iroh's own (addresses come
// from the signed records the caller already holds).

use crate::{
    Conn, Connection, Error, Line, NodeAddr, NodeKey, Path, Peer, RecvHalf, RelaySpec, SendHalf, Stream,
    Transport, Trust, NETWORKS, REFUSED, WAY_OUT,
};
use ::iroh::endpoint::{
    presets, AfterHandshakeOutcome, BeforeConnectOutcome, EndpointHooks, QuicTransportConfig,
    VarInt,
};
use ::iroh::{Endpoint, EndpointAddr, PublicKey, RelayMap, RelayMode, RelayUrl, SecretKey, TransportAddr};
use bytes::Bytes;
use futures_util::future::BoxFuture;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::future::IntoFuture;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, RwLock};
use std::time::Duration;
use tokio::sync::{mpsc, Mutex};

// a handshake that has not finished by then is dropped, so a slow or silent
// peer never holds the accept queue
const HANDSHAKE: Duration = Duration::from_secs(20);

#[derive(Clone)]
pub struct Config {
    // the node's Ed25519 secret: a box's storage key, a device's device key
    pub secret: [u8; 32],
    pub trust: Arc<dyn Trust>,
    // the protocols this node answers; dialing needs none
    pub alpns: Vec<Vec<u8>>,
    // relays on our boxes, https URLs; empty for none
    pub relays: Vec<String>,
    // UDP sockets to bind; empty binds every interface on a free port
    pub bind: Vec<SocketAddr>,
    // trust anchors for the relays' TLS (DER); empty means the web's roots
    pub relay_roots: Vec<Vec<u8>>,
    // relays on our boxes as their boxes signed them: each one's TLS is
    // checked by its certificate's pin alone, never a CA
    pub pinned: Vec<RelaySpec>,
    // no UDP of its own: every byte through a relay (tests, and networks
    // that drop UDP)
    pub relay_only: bool,
    // what this node shows our relays besides its key: a device's account
    // chain (storage's relay_gate); a box needs none
    pub relay_token: Option<String>,
}

impl Config {
    pub fn new(secret: [u8; 32], trust: Arc<dyn Trust>) -> Config {
        Config {
            secret,
            trust,
            alpns: vec![],
            relays: vec![],
            bind: vec![],
            relay_roots: vec![],
            pinned: vec![],
            relay_only: false,
            relay_token: None,
        }
    }
}

// the trust rule, at iroh's two hook points: nothing is dialed to a key no
// signed record names, and no connection either way is handed on whose
// proven key no signed record names
struct Gate {
    trust: Arc<dyn Trust>,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Gate")
    }
}

impl EndpointHooks for Gate {
    async fn before_connect<'a>(&'a self, to: &'a EndpointAddr, _alpn: &'a [u8]) -> BeforeConnectOutcome {
        match self.trust.check(&NodeKey(*to.id.as_bytes())).await {
            Some(_) => BeforeConnectOutcome::Accept,
            None => BeforeConnectOutcome::Reject,
        }
    }

    async fn after_handshake<'a>(&'a self, conn: &'a ::iroh::endpoint::Connection) -> AfterHandshakeOutcome {
        match self.trust.check(&NodeKey(*conn.remote_id().as_bytes())).await {
            Some(_) => AfterHandshakeOutcome::Accept,
            None => AfterHandshakeOutcome::Reject {
                error_code: VarInt::from_u32(REFUSED),
                reason: b"not in the signed records".to_vec(),
            },
        }
    }
}

// The relays' TLS: a relay our records pin (by the IP its URL names) is
// taken only with the very certificate pinned, its handshake signed by that
// certificate's key; any other relay by the roots configured (a relay behind
// a tunnel with a web certificate, or the tests' own CA)
pub type Pins = Arc<RwLock<HashMap<IpAddr, [u8; 32]>>>;

pub fn pin_of(cert_der: &[u8]) -> [u8; 32] {
    Sha256::digest(cert_der).into()
}

#[derive(Debug)]
struct Pinned {
    pins: Pins,
    others: Arc<dyn ServerCertVerifier>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Pinned {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let pin = match server_name {
            ServerName::IpAddress(ip) => self
                .pins
                .read()
                .unwrap_or_else(|e| e.into_inner())
                .get(&IpAddr::from(*ip))
                .copied(),
            _ => None,
        };
        match pin {
            Some(p) if pin_of(end_entity) == p => Ok(ServerCertVerified::assertion()),
            Some(_) => Err(rustls::Error::InvalidCertificate(rustls::CertificateError::ApplicationVerificationFailure)),
            None => self.others.verify_server_cert(end_entity, intermediates, server_name, ocsp, now),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

// the TLS check every relay connection and address discovery goes through
pub fn relay_tls(pins: Pins, roots: &[Vec<u8>]) -> ::iroh::tls::CaTlsConfig {
    let roots: Vec<CertificateDer<'static>> = roots.iter().map(|d| CertificateDer::from(d.clone())).collect();
    ::iroh::tls::CaTlsConfig::custom_server_cert_verifier(Arc::new(move |provider: Arc<CryptoProvider>| {
        let others = if roots.is_empty() {
            ::iroh::tls::CaTlsConfig::embedded()
        } else {
            ::iroh::tls::CaTlsConfig::custom_roots(roots.clone())
        }
        .server_cert_verifier(provider.clone())?;
        Ok(Arc::new(Pinned { pins: pins.clone(), others, provider }) as Arc<dyn ServerCertVerifier>)
    }))
}

// the relay set: URLs (checked by roots) and pinned relays
#[derive(Default)]
struct Relays {
    urls: Vec<String>,
    pinned: Vec<RelaySpec>,
    // what the endpoint holds now
    held: Vec<RelayUrl>,
}

pub struct IrohTransport {
    ep: Endpoint,
    trust: Arc<dyn Trust>,
    incoming: Mutex<mpsc::Receiver<Conn>>,
    admission: Arc<tokio::sync::Semaphore>,
    relays: Mutex<Relays>,
    pins: Pins,
    token: Mutex<Option<String>>,
}

// The relays kept, and their pins. The verifier knows a relay by the IP its
// URL names (rustls gives no port), so an IP is pinned once: two pinned
// relays naming one IP with different ports or pins are both dropped, never
// one taken over the other; and a relay checked by roots is dropped when its
// host is a pinned IP, so a pin never stands for a CA's check nor a CA's for
// a pin's.
pub fn sound(urls: &[String], pinned: &[RelaySpec]) -> (Vec<String>, Vec<RelaySpec>) {
    let mut by_ip: HashMap<IpAddr, Vec<&RelaySpec>> = HashMap::new();
    for r in pinned {
        if let Some(a) = r.addr() {
            let at = by_ip.entry(a.ip()).or_default();
            if !at.contains(&r) {
                at.push(r);
            }
        }
    }
    let kept: Vec<RelaySpec> = pinned
        .iter()
        .filter(|r| r.addr().is_some_and(|a| by_ip.get(&a.ip()).is_some_and(|v| v.len() == 1)))
        .fold(vec![], |mut out, r| {
            if !out.contains(r) {
                out.push(r.clone());
            }
            out
        });
    for (ip, v) in &by_ip {
        if v.len() > 1 {
            eprintln!("relays: {} pinned relays name {ip}: none of them is used", v.len());
        }
    }
    let host_ip = |u: &String| -> Option<IpAddr> {
        let host = u.strip_prefix("https://")?.split('/').next()?;
        host.parse::<SocketAddr>().map(|a| a.ip()).ok().or_else(|| host.trim_start_matches('[').trim_end_matches(']').parse().ok())
    };
    let urls = urls
        .iter()
        .filter(|u| host_ip(u).is_none_or(|ip| !by_ip.contains_key(&ip)))
        .cloned()
        .collect();
    (urls, kept)
}

fn pins_of(pinned: &[RelaySpec]) -> HashMap<IpAddr, [u8; 32]> {
    sound(&[], pinned).1.iter().filter_map(|r| Some((r.addr()?.ip(), r.pin))).collect()
}

// each relay's URL and how the endpoint speaks to it: a pinned one's address
// discovery on the port its box named
fn relay_configs(urls: &[String], pinned: &[RelaySpec], token: &Option<String>) -> Result<Vec<(RelayUrl, Arc<::iroh::RelayConfig>)>, Error> {
    let (urls, pinned) = sound(urls, pinned);
    let mut out: Vec<(RelayUrl, Arc<::iroh::RelayConfig>)> = vec![];
    for u in &urls {
        let url = relay_url(u)?;
        out.push((url.clone(), relay_config(&url, None, token)));
    }
    for r in &pinned {
        let url = relay_url(&r.url)?;
        if !out.iter().any(|(u, _)| *u == url) {
            out.push((url.clone(), relay_config(&url, Some(r.qad), token)));
        }
    }
    Ok(out)
}

fn relay_url(u: &str) -> Result<RelayUrl, Error> {
    if !u.starts_with("https://") {
        return Err(Error::Unreachable(format!("a relay is reached on https only: {u}")));
    }
    u.parse()
        .map_err(|_| Error::Unreachable(format!("not a relay URL: {u}")))
}

// What is dialed: the peer's direct addresses, and of the relays it names
// only those in our own set (the fleet's, from the signed records): a peer
// never makes this node open a connection to a URL of its choosing
pub fn endpoint_addr(to: &NodeAddr, ours: &[RelayUrl]) -> Result<EndpointAddr, Error> {
    let id = PublicKey::from_bytes(&to.key.0)
        .map_err(|_| Error::Refused(format!("{} is not a valid key", to.key)))?;
    let mut addr = EndpointAddr::new(id);
    for a in &to.direct {
        addr = addr.with_ip_addr(*a);
    }
    for r in &to.relays {
        if let Ok(u) = relay_url(r) {
            if ours.contains(&u) {
                addr = addr.with_relay_url(u);
            }
        }
    }
    Ok(addr)
}

impl IrohTransport {
    pub async fn bind(config: Config) -> Result<Arc<IrohTransport>, Error> {
        let configs = relay_configs(&config.relays, &config.pinned, &config.relay_token)?;
        // relays may come later, with the signed boxes list: the relay
        // transport is there from the start, even with none
        let relay_mode = RelayMode::Custom(RelayMap::from_iter(configs.iter().map(|(_, c)| c.clone())));
        let pins: Pins = Arc::new(RwLock::new(pins_of(&config.pinned)));
        let transport = QuicTransportConfig::builder()
            // Bound library buffering before application frame admission.
            .max_concurrent_bidi_streams(VarInt::from_u32(8))
            .max_concurrent_uni_streams(VarInt::from_u32(0))
            .stream_receive_window(VarInt::from_u32(128 << 10))
            .receive_window(VarInt::from_u32(512 << 10))
            .send_window(512 << 10)
            // a private network's connection sends 256 KiB at once
            // (commonty-network, userspace)
            .datagram_receive_buffer_size(Some(256 << 10))
            .datagram_send_buffer_size(256 << 10)
            .keep_alive_interval(Duration::from_secs(15))
            .build();
        let mut b = Endpoint::builder(presets::Minimal)
            .secret_key(SecretKey::from_bytes(&config.secret))
            .alpns(config.alpns.clone())
            .relay_mode(relay_mode)
            .clear_address_lookup()
            .transport_config(transport)
            .hooks(Gate {
                trust: config.trust.clone(),
            });
        b = b.ca_tls_config(relay_tls(pins.clone(), &config.relay_roots));
        if config.relay_only {
            b = b.clear_ip_transports();
        } else if !config.bind.is_empty() {
            b = b.clear_ip_transports();
            for a in &config.bind {
                b = b
                    .bind_addr(*a)
                    .map_err(|e| Error::Unreachable(format!("bind {a}: {e}")))?;
            }
        }
        let ep = b
            .bind()
            .await
            .map_err(|e| Error::Unreachable(format!("bind: {e}")))?;
        let (tx, rx) = mpsc::channel(64);
        let t = Arc::new(IrohTransport {
            ep: ep.clone(),
            trust: config.trust,
            incoming: Mutex::new(rx),
            admission: Arc::new(tokio::sync::Semaphore::new(64)),
            relays: Mutex::new(Relays {
                urls: config.relays,
                pinned: config.pinned,
                held: configs.into_iter().map(|(u, _)| u).collect(),
            }),
            pins,
            token: Mutex::new(config.relay_token),
        });
        tokio::spawn(accept_loop(ep, t.trust.clone(), tx, t.admission.clone()));
        Ok(t)
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.ep
    }

    // waits until the home relay answers, or `max`; with no relay, returns
    // at once
    pub async fn online(&self, max: Duration) -> bool {
        if self.relays.lock().await.held.is_empty() {
            return true;
        }
        use ::iroh::Watcher;
        // iroh picks the home relay from a net report. A report whose probes
        // miss their 3 s window (a loaded host) is retried only by the 20-26 s
        // periodic timer; and a periodic report made at once after the first
        // (iroh schedules one "immediately") names no relay while the relay
        // connection is still being made, after which iroh keeps no home
        // although that connection is up (traced in net.rs's relay test,
        // 2026-12-21). So with no home relay after a round, the relays are
        // given to iroh again: a relay map change is what makes it run a full
        // report, with the connection now up. A network change does not:
        // iroh only acts on one when its interfaces changed. No test pins the
        // race: whether the empty report is handled before iroh publishes the
        // relay as home is iroh's own ordering, out of reach from here
        // (transport.rs has a readiness smoke test).
        let deadline = tokio::time::Instant::now() + max;
        let mut round = Duration::from_secs(3);
        loop {
            let left = deadline.saturating_duration_since(tokio::time::Instant::now());
            if tokio::time::timeout(round.min(left), self.ep.online()).await.is_ok() {
                return true;
            }
            if tokio::time::Instant::now() >= deadline {
                eprintln!("transport relay readiness timed out: {:?}", self.ep.home_relay_status().get());
                return false;
            }
            if self.ep.home_relay_status().get().is_empty() {
                self.report_again().await;
            }
            round = (round * 2).min(Duration::from_secs(10));
        }
    }

    // the relays iroh holds, given to it again: a full net report
    async fn report_again(&self) {
        let r = self.relays.lock().await;
        let token = self.token.lock().await.clone();
        for (url, c) in relay_configs(&r.urls, &r.pinned, &token).unwrap_or_default() {
            self.ep.insert_relay(url, c).await;
        }
    }

    // the relays change with the signed boxes list
    pub async fn set_relays(&self, urls: &[String]) -> Result<(), Error> {
        let mut r = self.relays.lock().await;
        let pinned = r.pinned.clone();
        self.apply(&mut r, urls.to_vec(), pinned).await
    }

    // the pinned relays, as the boxes signed them in the boxes list
    pub async fn set_pinned(&self, pinned: &[RelaySpec]) -> Result<(), Error> {
        let mut r = self.relays.lock().await;
        let urls = r.urls.clone();
        self.apply(&mut r, urls, pinned.to_vec()).await
    }

    pub async fn pinned(&self) -> Vec<RelaySpec> {
        self.relays.lock().await.pinned.clone()
    }

    async fn apply(&self, r: &mut Relays, urls: Vec<String>, pinned: Vec<RelaySpec>) -> Result<(), Error> {
        let token = self.token.lock().await.clone();
        let want = relay_configs(&urls, &pinned, &token)?;
        // the pins first: a relay is never dialed before its pin is known
        *self.pins.write().unwrap_or_else(|e| e.into_inner()) = pins_of(&pinned);
        let quic = |c: &::iroh::RelayConfig| c.quic.as_ref().map(|q| q.port);
        let had = relay_configs(&r.urls, &r.pinned, &token).unwrap_or_default();
        for (url, _) in &had {
            if !want.iter().any(|(u, _)| u == url) {
                self.ep.remove_relay(url).await;
            }
        }
        for (url, c) in &want {
            if !had.iter().any(|(u, h)| u == url && quic(h) == quic(c)) {
                self.ep.insert_relay(url.clone(), c.clone()).await;
            }
        }
        r.held = want.into_iter().map(|(u, _)| u).collect();
        r.urls = urls;
        r.pinned = pinned;
        Ok(())
    }

    // a new token (the device's account chain moved): every relay told again
    pub async fn set_token(&self, token: Option<String>) {
        *self.token.lock().await = token.clone();
        let r = self.relays.lock().await;
        if let Ok(all) = relay_configs(&r.urls, &r.pinned, &token) {
            for (url, c) in all {
                self.ep.insert_relay(url, c).await;
            }
        }
    }
}

fn relay_config(url: &RelayUrl, qad: Option<u16>, token: &Option<String>) -> Arc<::iroh::RelayConfig> {
    let mut c: ::iroh::RelayConfig = url.clone().into();
    if let Some(port) = qad {
        c.quic = Some(iroh_relay::RelayQuicConfig::new(port));
    }
    Arc::new(match token {
        Some(t) => c.with_auth_token(t.clone()),
        None => c,
    })
}

async fn accept_loop(ep: Endpoint, trust: Arc<dyn Trust>, tx: mpsc::Sender<Conn>, admission: Arc<tokio::sync::Semaphore>) {
    while let Some(incoming) = ep.accept().await {
        let Ok(permit) = admission.clone().try_acquire_owned() else { incoming.refuse(); continue; };
        let (tx, trust) = (tx.clone(), trust.clone());
        tokio::spawn(async move {
            let Ok(Ok(conn)) = tokio::time::timeout(HANDSHAKE, incoming.into_future()).await else {
                return;
            };
            if let Ok(Some(c)) = tokio::time::timeout(HANDSHAKE, wrap(conn, trust.as_ref(), permit)).await {
                let _ = tokio::time::timeout(HANDSHAKE, tx.send(c)).await;
            }
        });
    }
}

// the hook has passed it; the records are read once more for what the peer
// is, and a key dropped in between is refused here
async fn wrap(conn: ::iroh::endpoint::Connection, trust: &dyn Trust, permit: tokio::sync::OwnedSemaphorePermit) -> Option<Conn> {
    let key = NodeKey(*conn.remote_id().as_bytes());
    let Some(peer) = trust.check(&key).await else {
        conn.close(VarInt::from_u32(REFUSED), b"not in the signed records");
        return None;
    };
    let alpn = conn.alpn().to_vec();
    if !with_datagrams(&alpn) {
        // ends with the connection, which its owner closes
        let c = conn.clone();
        tokio::spawn(async move { while c.read_datagram().await.is_ok() {} });
    }
    Some(Arc::new(IrohConn {
        _permit: permit,
        alpn,
        conn,
        key,
        peer,
    }))
}

impl Transport for IrohTransport {
    fn key(&self) -> NodeKey {
        NodeKey(*self.ep.id().as_bytes())
    }

    fn addr(&self) -> NodeAddr {
        let a = self.ep.addr();
        let mut out = NodeAddr::new(self.key());
        for t in &a.addrs {
            match t {
                TransportAddr::Ip(s) => out.direct.push(*s),
                TransportAddr::Relay(u) => out.relays.push(u.to_string()),
                _ => {}
            }
        }
        out
    }

    fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>> {
        Box::pin(async move {
            let permit = self.admission.clone().try_acquire_owned().map_err(|_| Error::Refused("transport connection budget exhausted".into()))?;
            if tokio::time::timeout(HANDSHAKE, self.trust.check(&to.key)).await
                .map_err(|_| Error::Unreachable("trust lookup timed out".into()))?.is_none() {
                return Err(Error::Refused(format!("{} is in no signed record", to.key)));
            }
            // every relay of our own set: the peer is on one of them, and
            // until a path is chosen iroh tries each
            let ours = self.relays.lock().await.held.clone();
            let mut to = to.clone();
            to.relays = ours.iter().map(|u| u.to_string()).collect();
            let addr = endpoint_addr(&to, &ours)?;
            let conn = tokio::time::timeout(HANDSHAKE, self.ep.connect(addr, alpn)).await
                .map_err(|_| Error::Unreachable("connection handshake timed out".into()))?.map_err(|e| {
                if no_protocol(&e) {
                    return Error::NoProtocol;
                }
                let s = e.to_string();
                if s.contains("rejected") || s.contains(&REFUSED.to_string()) {
                    Error::Refused(s)
                } else {
                    Error::Unreachable(s)
                }
            })?;
            tokio::time::timeout(HANDSHAKE, wrap(conn, self.trust.as_ref(), permit))
                .await.map_err(|_| Error::Unreachable("connection authorization timed out".into()))?
                .ok_or_else(|| Error::Refused(format!("{} left the signed records", to.key)))
        })
    }

    fn accept(&self) -> BoxFuture<'_, Option<Conn>> {
        Box::pin(async move { self.incoming.lock().await.recv().await })
    }

    fn close(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move { self.ep.close().await })
    }
}

// the peer ended the handshake with TLS's no_application_protocol (120), which
// QUIC carries as 0x100 and the alert
fn no_protocol(e: &::iroh::endpoint::ConnectError) -> bool {
    use ::iroh::endpoint::{ConnectError, ConnectingError, ConnectionError};
    let source = match e {
        ConnectError::Connection { source, .. } => source,
        ConnectError::Connecting { source: ConnectingError::ConnectionError { source, .. }, .. } => source,
        _ => return false,
    };
    matches!(source, ConnectionError::ConnectionClosed(c) if u64::from(c.error_code) == 0x100 + 120)
}

struct IrohConn {
    _permit: tokio::sync::OwnedSemaphorePermit,
    conn: ::iroh::endpoint::Connection,
    key: NodeKey,
    peer: Peer,
    alpn: Vec<u8>,
}

impl Drop for IrohConn {
    fn drop(&mut self) {
        self.conn.close(VarInt::from_u32(0), b"connection owner dropped");
    }
}

fn with_datagrams(alpn: &[u8]) -> bool {
    alpn == NETWORKS || alpn == WAY_OUT
}

fn no_datagrams() -> Error {
    Error::Io(std::io::Error::new(std::io::ErrorKind::Unsupported, "this protocol has no datagrams"))
}

fn closed(e: impl std::fmt::Display) -> Error {
    Error::Closed(e.to_string())
}

fn stream(send: ::iroh::endpoint::SendStream, recv: ::iroh::endpoint::RecvStream) -> Stream {
    Stream {
        send: Box::new(send) as SendHalf,
        recv: Box::new(recv) as RecvHalf,
    }
}

impl Connection for IrohConn {
    fn key(&self) -> NodeKey {
        self.key
    }

    fn peer(&self) -> &Peer {
        &self.peer
    }

    fn alpn(&self) -> &[u8] {
        &self.alpn
    }

    fn open(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(async move {
            let (s, r) = self.conn.open_bi().await.map_err(closed)?;
            Ok(stream(s, r))
        })
    }

    fn accept(&self) -> BoxFuture<'_, Result<Stream, Error>> {
        Box::pin(async move {
            let (s, r) = self.conn.accept_bi().await.map_err(closed)?;
            Ok(stream(s, r))
        })
    }

    fn send_datagram(&self, data: Bytes) -> Result<(), Error> {
        if !with_datagrams(&self.alpn) {
            return Err(no_datagrams());
        }
        self.conn.send_datagram(data).map_err(closed)
    }

    fn recv_datagram(&self) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move {
            if !with_datagrams(&self.alpn) {
                return Err(no_datagrams());
            }
            self.conn.read_datagram().await.map_err(closed)
        })
    }

    fn max_datagram(&self) -> Option<usize> {
        self.conn.max_datagram_size().filter(|_| with_datagrams(&self.alpn))
    }

    fn heard(&self) -> Option<u64> {
        Some(self.conn.stats().udp_rx.datagrams)
    }
    fn line(&self) -> Option<Line> {
        // the connection's counts go on over a change of path, whose answers
        // are the new one's
        let answer = self.conn.paths().iter().find(|p| p.is_selected())?.stats().rtt;
        let all = self.conn.stats();
        Some(Line { answer, sent: all.udp_tx.bytes, lost: all.lost_bytes })
    }
    fn path(&self) -> Path {
        let paths = self.conn.paths();
        let Some(p) = paths.iter().find(|p| p.is_selected()) else {
            return Path::Other;
        };
        match p.remote_addr() {
            TransportAddr::Ip(a) => Path::Direct(*a),
            TransportAddr::Relay(u) => Path::Relayed(u.to_string()),
            _ => Path::Other,
        }
    }

    fn close(&self, reason: &str) {
        self.conn.close(VarInt::from_u32(0), reason.as_bytes());
    }

    fn closed(&self) -> BoxFuture<'_, ()> {
        Box::pin(async move {
            self.conn.closed().await;
        })
    }
}

// The transport on iroh: QUIC with hole punching, relays on our own boxes
// only, never n0's, and no address lookup of iroh's own (addresses come
// from the signed records the caller already holds).

use crate::{
    Conn, Connection, Error, NodeAddr, NodeKey, Path, Peer, RecvHalf, SendHalf, Stream, Transport,
    Trust, REFUSED,
};
use ::iroh::endpoint::{
    presets, AfterHandshakeOutcome, BeforeConnectOutcome, EndpointHooks, QuicTransportConfig,
    VarInt,
};
use ::iroh::{Endpoint, EndpointAddr, PublicKey, RelayMap, RelayMode, RelayUrl, SecretKey, TransportAddr};
use bytes::Bytes;
use futures_util::future::BoxFuture;
use std::future::IntoFuture;
use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, Mutex};

// a handshake that has not finished by then is dropped, so a slow or silent
// peer never holds the accept queue
const HANDSHAKE: Duration = Duration::from_secs(20);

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

pub struct IrohTransport {
    ep: Endpoint,
    trust: Arc<dyn Trust>,
    incoming: Mutex<mpsc::Receiver<Conn>>,
    relays: Mutex<Vec<RelayUrl>>,
    token: Mutex<Option<String>>,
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
        let relays = config
            .relays
            .iter()
            .map(|u| relay_url(u))
            .collect::<Result<Vec<_>, _>>()?;
        let relay_mode = if relays.is_empty() {
            RelayMode::Disabled
        } else {
            let map = RelayMap::from_iter(relays.clone());
            RelayMode::Custom(match &config.relay_token {
                Some(t) => map.with_auth_token(t.clone()),
                None => map,
            })
        };
        let transport = QuicTransportConfig::builder()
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
        if !config.relay_roots.is_empty() {
            let roots = config
                .relay_roots
                .iter()
                .map(|d| rustls_pki_types::CertificateDer::from(d.clone()));
            b = b.ca_tls_config(::iroh::tls::CaTlsConfig::custom_roots(roots));
        }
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
            relays: Mutex::new(relays),
            token: Mutex::new(config.relay_token),
        });
        tokio::spawn(accept_loop(ep, t.trust.clone(), tx));
        Ok(t)
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.ep
    }

    // waits until the home relay answers, or `max`; with no relay, returns
    // at once
    pub async fn online(&self, max: Duration) -> bool {
        tokio::time::timeout(max, self.ep.online()).await.is_ok()
    }

    // the relays change with the signed boxes list
    pub async fn set_relays(&self, urls: &[String]) -> Result<(), Error> {
        let want = urls
            .iter()
            .map(|u| relay_url(u))
            .collect::<Result<Vec<_>, _>>()?;
        let mut have = self.relays.lock().await;
        let token = self.token.lock().await.clone();
        for url in have.iter() {
            if !want.contains(url) {
                self.ep.remove_relay(url).await;
            }
        }
        for url in &want {
            if !have.contains(url) {
                self.ep.insert_relay(url.clone(), relay_config(url, &token)).await;
            }
        }
        *have = want;
        Ok(())
    }

    // a new token (the device's account chain moved): every relay told again
    pub async fn set_token(&self, token: Option<String>) {
        *self.token.lock().await = token.clone();
        for url in self.relays.lock().await.iter() {
            self.ep.insert_relay(url.clone(), relay_config(url, &token)).await;
        }
    }
}

fn relay_config(url: &RelayUrl, token: &Option<String>) -> Arc<::iroh::RelayConfig> {
    let c: ::iroh::RelayConfig = url.clone().into();
    Arc::new(match token {
        Some(t) => c.with_auth_token(t.clone()),
        None => c,
    })
}

async fn accept_loop(ep: Endpoint, trust: Arc<dyn Trust>, tx: mpsc::Sender<Conn>) {
    while let Some(incoming) = ep.accept().await {
        let (tx, trust) = (tx.clone(), trust.clone());
        tokio::spawn(async move {
            let Ok(Ok(conn)) = tokio::time::timeout(HANDSHAKE, incoming.into_future()).await else {
                return;
            };
            if let Some(c) = wrap(conn, trust.as_ref()).await {
                let _ = tx.send(c).await;
            }
        });
    }
}

// the hook has passed it; the records are read once more for what the peer
// is, and a key dropped in between is refused here
async fn wrap(conn: ::iroh::endpoint::Connection, trust: &dyn Trust) -> Option<Conn> {
    let key = NodeKey(*conn.remote_id().as_bytes());
    let Some(peer) = trust.check(&key).await else {
        conn.close(VarInt::from_u32(REFUSED), b"not in the signed records");
        return None;
    };
    Some(Arc::new(IrohConn {
        alpn: conn.alpn().to_vec(),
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
            if self.trust.check(&to.key).await.is_none() {
                return Err(Error::Refused(format!("{} is in no signed record", to.key)));
            }
            let ours = self.relays.lock().await.clone();
            let addr = endpoint_addr(to, &ours)?;
            let conn = self.ep.connect(addr, alpn).await.map_err(|e| {
                let s = e.to_string();
                if s.contains("rejected") || s.contains(&REFUSED.to_string()) {
                    Error::Refused(s)
                } else {
                    Error::Unreachable(s)
                }
            })?;
            wrap(conn, self.trust.as_ref())
                .await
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

struct IrohConn {
    conn: ::iroh::endpoint::Connection,
    key: NodeKey,
    peer: Peer,
    alpn: Vec<u8>,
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
        self.conn.send_datagram(data).map_err(closed)
    }

    fn recv_datagram(&self) -> BoxFuture<'_, Result<Bytes, Error>> {
        Box::pin(async move { self.conn.read_datagram().await.map_err(closed) })
    }

    fn max_datagram(&self) -> Option<usize> {
        self.conn.max_datagram_size()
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

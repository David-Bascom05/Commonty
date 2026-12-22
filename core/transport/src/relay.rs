// A relay as our boxes run it (docs/design/transport.md, Relays): iroh's
// relay server, plain HTTP on this box only, its TLS at the box's own tunnel
// or a proxy in front. It forwards encrypted QUIC between nodes and sees
// nothing inside. Whom it serves is `Admit`'s to say: the relay's handshake
// has already proved the client's key; the client's auth token is what it
// shows besides (a device's account chain).

use crate::iroh::{pin_of, relay_tls, Pins};
use crate::{NodeKey, RelaySpec};
use futures_util::future::BoxFuture;
use iroh_relay::server::{
    Access, AccessControl, CertConfig, ClientRateLimit, ClientRequest, RelayConfig, RelayUrls,
    QuicConfig, Server, ServerConfig, TlsConfig,
};
use std::net::{IpAddr, SocketAddr, SocketAddrV4};
use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;

pub trait Admit: Send + Sync + 'static {
    // `key` proven by the relay's handshake, `token` as the client sent it
    fn admit<'a>(&'a self, key: &'a NodeKey, token: Option<String>) -> BoxFuture<'a, bool>;
    // a connection it admitted has ended
    fn left(&self, _key: &NodeKey) {}
}

struct Gate {
    admit: Arc<dyn Admit>,
}

impl std::fmt::Debug for Gate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Gate")
    }
}

impl AccessControl for Gate {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        let key = NodeKey(*request.endpoint_id().as_bytes());
        if self.admit.admit(&key, request.auth_token()).await {
            Access::Allow
        } else {
            Access::Deny {
                reason: Some("not in the signed records".into()),
            }
        }
    }

    fn on_disconnect(
        &self,
        endpoint_id: iroh::PublicKey,
        _connection_id: iroh_relay::server::ConnectionId,
    ) {
        self.admit.left(&NodeKey(*endpoint_id.as_bytes()));
    }
}

pub struct Relay {
    server: Server,
}

impl Relay {
    // HTTP on `listen` (127.0.0.1, behind the box's tunnel, which holds the
    // TLS), reached by nodes at the https `url`; `rate` each client's most
    // bytes a second
    pub async fn spawn(
        listen: SocketAddr,
        url: &str,
        admit: Arc<dyn Admit>,
        rate: u32,
    ) -> Result<Relay, String> {
        Relay::start(RelayConfig::new(listen), None, url, admit, rate).await
    }

    // with its own TLS on a bound listener (tests; a box with a forwarded
    // port and a certificate of its own), and QUIC address discovery on
    // `qad` (UDP, 7842 where nodes look for it): how nodes behind NATs learn
    // the address their NAT gives them, which hole punching needs
    pub async fn spawn_tls(
        listener: std::net::TcpListener,
        tls: rustls::ServerConfig,
        qad: Option<SocketAddr>,
        url: &str,
        admit: Arc<dyn Admit>,
        rate: u32,
    ) -> Result<Relay, String> {
        let mut relay = RelayConfig::new(([127, 0, 0, 1], 0));
        relay.tls = Some(
            TlsConfig::from_https_listener(listener, CertConfig::Manual { server_config: tls })
                .map_err(|e| e.to_string())?,
        );
        Relay::start(relay, qad, url, admit, rate).await
    }

    // The relay a box serves the internet with, when it is reachable from
    // outside (docs/design/transport.md, Members-only relay addresses): its
    // own TLS with its self-signed certificate on `tcp`, QUIC address
    // discovery on `udp`. `urls` are those nodes reach it at (its public
    // address, and the box's own loopback one): clients sign the URL they
    // dialed and only these are taken.
    pub async fn spawn_public(
        tcp: SocketAddr,
        udp: SocketAddr,
        cert: &RelayCert,
        urls: &[String],
        admit: Arc<dyn Admit>,
        rate: u32,
    ) -> Result<Relay, String> {
        let listener = std::net::TcpListener::bind(tcp).map_err(|e| format!("relay on tcp {tcp}: {e}"))?;
        Self::spawn_public_on(listener, udp, cert, urls, admit, rate).await
    }

    /// The same on a listener already bound, and its QUIC address discovery
    /// on `udp` (port 0: any free one, `quic_addr` says which). Nothing
    /// frees a port to bind it again, so no other socket takes it between
    pub async fn spawn_public_on(
        listener: std::net::TcpListener,
        udp: SocketAddr,
        cert: &RelayCert,
        urls: &[String],
        admit: Arc<dyn Admit>,
        rate: u32,
    ) -> Result<Relay, String> {
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let mut relay = RelayConfig::new(([127, 0, 0, 1], 0));
        relay.tls = Some(
            TlsConfig::from_https_listener(listener, CertConfig::Manual { server_config: cert.server_config()? })
                .map_err(|e| e.to_string())?,
        );
        relay.access = Arc::new(Gate { admit });
        if let Some(r) = NonZeroU32::new(rate) {
            relay.limits.client_rx = Some(ClientRateLimit::new(r));
        }
        let parsed = urls
            .iter()
            .map(|u| u.parse().map_err(|e| format!("{u}: {e}")))
            .collect::<Result<Vec<_>, String>>()?;
        relay.relay_urls = Some(RelayUrls::new(parsed).map_err(|e| e.to_string())?);
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        config.quic = Some(QuicConfig::new(udp));
        let server = Server::spawn(config).await.map_err(|e| e.to_string())?;
        Ok(Relay { server })
    }

    async fn start(
        mut relay: RelayConfig,
        qad: Option<SocketAddr>,
        url: &str,
        admit: Arc<dyn Admit>,
        rate: u32,
    ) -> Result<Relay, String> {
        relay.access = Arc::new(Gate { admit });
        if let Some(r) = NonZeroU32::new(rate) {
            relay.limits.client_rx = Some(ClientRateLimit::new(r));
        }
        let parsed = url.parse().map_err(|e| format!("{url}: {e}"))?;
        relay.relay_urls = Some(RelayUrls::new([parsed]).map_err(|e| e.to_string())?);
        let mut config = ServerConfig::default();
        config.relay = Some(relay);
        config.quic = qad.map(QuicConfig::new);
        let server = Server::spawn(config).await.map_err(|e| e.to_string())?;
        Ok(Relay { server })
    }

    pub fn http_addr(&self) -> Option<SocketAddr> {
        self.server.http_addr()
    }

    pub fn https_addr(&self) -> Option<SocketAddr> {
        self.server.https_addr()
    }

    /// where its QUIC address discovery answers
    pub fn quic_addr(&self) -> Option<SocketAddr> {
        self.server.quic_addr()
    }

    // every connection of `key` closed, as when its account's newer chain
    // drops it
    pub fn kick(&self, key: &NodeKey) -> bool {
        let Ok(id) = iroh::PublicKey::from_bytes(&key.0) else {
            return false;
        };
        self.server
            .relay_service()
            .is_some_and(|s| s.clients().disconnect(id, None))
    }

    pub async fn shutdown(self) {
        let _ = self.server.shutdown().await;
    }
}

// A box's relay certificate: self-signed, made once and kept beside its key
// (never a CA's, never Let's Encrypt: nodes check it by its pin, which the
// box signs in its record)
#[derive(Clone)]
pub struct RelayCert {
    pub cert: Vec<u8>,
    key: Vec<u8>,
}

impl RelayCert {
    pub fn load_or_make(dir: &Path) -> Result<RelayCert, String> {
        let (c, k) = (dir.join("relay-cert.der"), dir.join("relay-key.der"));
        if let (Ok(cert), Ok(key)) = (std::fs::read(&c), std::fs::read(&k)) {
            let made = RelayCert { cert, key };
            if made.server_config().is_ok() {
                return Ok(made);
            }
        }
        let made = RelayCert::make()?;
        let write = |path: &Path, b: &[u8]| -> std::io::Result<()> {
            use std::io::Write;
            let tmp = path.with_extension("new");
            let mut o = std::fs::OpenOptions::new();
            o.write(true).create(true).truncate(true);
            // the key readable by the box's user alone
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
            let mut w = o.open(&tmp)?;
            w.write_all(b)?;
            w.sync_all()?;
            std::fs::rename(&tmp, path)
        };
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        write(&k, &made.key).and_then(|_| write(&c, &made.cert)).map_err(|e| format!("{}: {e}", dir.display()))?;
        Ok(made)
    }

    pub fn make() -> Result<RelayCert, String> {
        let made = rcgen::generate_simple_self_signed(vec!["commonty-relay".to_string()]).map_err(|e| e.to_string())?;
        Ok(RelayCert { cert: made.cert.der().to_vec(), key: made.signing_key.serialize_der() })
    }

    pub fn pin(&self) -> [u8; 32] {
        pin_of(&self.cert)
    }

    pub fn server_config(&self) -> Result<rustls::ServerConfig, String> {
        let key = rustls::pki_types::PrivateKeyDer::from(rustls::pki_types::PrivatePkcs8KeyDer::from(self.key.clone()));
        rustls::ServerConfig::builder_with_provider(iroh::tls::default_provider())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?
            .with_no_client_auth()
            .with_single_cert(vec![self.cert.clone().into()], key)
            .map_err(|e| e.to_string())
    }
}

// The router asked to forward the relay's two ports (UPnP, NAT-PMP or PCP,
// as iroh does for its own): what it gave, once it has
pub struct Mapping {
    tcp: portmapper::Client,
    udp: portmapper::Client,
}

impl Mapping {
    // inside a runtime: each mapping is kept up by a task of its own
    pub fn new(tcp: u16, udp: u16) -> Mapping {
        let client = |protocol, port: u16| {
            let c = portmapper::Client::new(portmapper::Config { protocol, ..Default::default() });
            if let Some(p) = NonZeroU16::new(port) {
                c.update_local_port(p);
                c.procure_mapping();
            }
            c
        };
        Mapping { tcp: client(portmapper::Protocol::Tcp, tcp), udp: client(portmapper::Protocol::Udp, udp) }
    }

    // the router's address with the two outside ports, when both are mapped
    pub fn external(&self) -> Option<(SocketAddrV4, SocketAddrV4)> {
        let t = (*self.tcp.watch_external_address().borrow())?;
        let u = (*self.udp.watch_external_address().borrow())?;
        (t.ip() == u.ip()).then_some((t, u))
    }

    pub fn again(&self) {
        self.tcp.procure_mapping();
        self.udp.procure_mapping();
    }
}

// The check another box makes of a relay from outside its home: a relay
// connection over its TLS, the certificate checked by the pin alone, and
// admitted (the checker is a box the relay serves), then QUIC address
// discovery on its UDP port. Ok only when both answer.
pub async fn probe(spec: &RelaySpec, secret: [u8; 32]) -> Result<(), String> {
    let addr = spec.addr().ok_or("not a relay at an IP")?;
    let pins: Pins = Arc::new(RwLock::new([(addr.ip(), spec.pin)].into_iter().collect()));
    let tls = relay_tls(pins, &[])
        .client_config(iroh::tls::default_provider())
        .map_err(|e| e.to_string())?;
    let url: iroh::RelayUrl = spec.url.parse().map_err(|e| format!("{}: {e}", spec.url))?;
    let client = iroh_relay::client::ClientBuilder::new(url, iroh::SecretKey::from_bytes(&secret), iroh::dns::DnsResolver::new())
        .tls_client_config(tls.clone());
    let conn = tokio::time::timeout(Duration::from_secs(10), client.connect())
        .await
        .map_err(|_| "tcp: no answer".to_string())?
        .map_err(|e| format!("tcp: {e}"))?;
    drop(conn);
    let local: SocketAddr = match addr.ip() {
        IpAddr::V4(_) => ([0, 0, 0, 0], 0).into(),
        IpAddr::V6(_) => (std::net::Ipv6Addr::UNSPECIFIED, 0).into(),
    };
    let ep = noq::Endpoint::client(local).map_err(|e| format!("udp: {e}"))?;
    let qad = iroh_relay::quic::QuicClient::new(ep.clone(), tls);
    let at = SocketAddr::new(addr.ip(), spec.qad);
    let answered = tokio::time::timeout(Duration::from_secs(5), qad.create_conn(at, &addr.ip().to_string())).await;
    let out = match answered {
        Ok(Ok(c)) => {
            c.close(0u32.into(), b"checked");
            Ok(())
        }
        Ok(Err(e)) => Err(format!("udp: {e}")),
        Err(_) => Err("udp: no answer".into()),
    };
    ep.close(0u32.into(), b"checked");
    out
}

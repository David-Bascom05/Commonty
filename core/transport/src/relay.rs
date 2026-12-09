// A relay as our boxes run it (docs/design/transport.md, Relays): iroh's
// relay server, plain HTTP on this box only, its TLS at the box's own tunnel
// or a proxy in front. It forwards encrypted QUIC between nodes and sees
// nothing inside. Whom it serves is `Admit`'s to say: the relay's handshake
// has already proved the client's key; the client's auth token is what it
// shows besides (a device's account chain).

use crate::NodeKey;
use futures_util::future::BoxFuture;
use iroh_relay::server::{
    Access, AccessControl, CertConfig, ClientRateLimit, ClientRequest, RelayConfig, RelayUrls,
    QuicConfig, Server, ServerConfig, TlsConfig,
};
use std::net::SocketAddr;
use std::num::NonZeroU32;
use std::sync::Arc;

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

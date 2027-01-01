//! Commonty's one transport between boxes and devices (docs/design/transport.md).
//!
//! A node is an Ed25519 key: a box's storage key, a device's device key. A
//! node dials another by key, accepts, and opens streams and datagrams on a
//! connection. Before a connection carries anything, the key its peer proved
//! is checked against the signed records (`Trust`); a key they do not name is
//! refused, in both directions. Everything on a connection is still signed by
//! its sender and encrypted by its owner: a connection grants nothing.
//!
//! `iroh` is the implementation (QUIC, hole punching, relays on our own
//! boxes); `mem` joins nodes inside one process, for tests of what is built
//! on the trait.

use bytes::Bytes;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use tokio::io::{AsyncRead, AsyncWrite};

pub mod iroh;
pub mod mem;
#[cfg(feature = "relay")]
pub mod relay;

/// A node's Ed25519 public key: its address and its identity.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NodeKey(pub [u8; 32]);

impl NodeKey {
    pub fn hex(&self) -> String {
        hex::encode(self.0)
    }

    pub fn from_hex(s: &str) -> Option<NodeKey> {
        let mut out = [0u8; 32];
        hex::decode_to_slice(s, &mut out).ok()?;
        Some(NodeKey(out))
    }
}

impl fmt::Debug for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "NodeKey({})", &self.hex()[..16])
    }
}

impl fmt::Display for NodeKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.hex())
    }
}

/// Where a node may be reached: what a box publishes with its binding, and
/// what a dialer reads from the signed records. The key is what is checked;
/// the addresses are hints and may be wrong without harm.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NodeAddr {
    pub key: NodeKey,
    /// UDP addresses it answers on directly (house, global IPv6, forwarded)
    pub direct: Vec<SocketAddr>,
    /// relays on our boxes it is reachable through, https URLs; a dialer
    /// uses only those in its own configured set, whatever a peer names
    pub relays: Vec<String>,
}

impl NodeAddr {
    pub fn new(key: NodeKey) -> NodeAddr {
        NodeAddr {
            key,
            direct: vec![],
            relays: vec![],
        }
    }

    /// "direct=1.2.3.4:7481,[2001:db8::1]:7481&relay=https://relay.example":
    /// the addresses as a box signs them beside its key
    pub fn spec(&self) -> String {
        let direct: Vec<String> = self.direct.iter().map(|a| a.to_string()).collect();
        let mut q = vec![];
        if !direct.is_empty() {
            q.push(format!("direct={}", direct.join(",")));
        }
        if !self.relays.is_empty() {
            q.push(format!("relay={}", self.relays.join(",")));
        }
        q.join("&")
    }

    /// the other way; None for anything not written by `spec`
    pub fn parse(key: NodeKey, spec: &str) -> Option<NodeAddr> {
        let mut out = NodeAddr::new(key);
        for pair in spec.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=')?;
            let items = v.split(',').filter(|s| !s.is_empty());
            match k {
                "direct" => {
                    for a in items {
                        out.direct.push(a.parse().ok()?);
                    }
                }
                "relay" => {
                    for u in items {
                        if !u.starts_with("https://") {
                            return None;
                        }
                        out.relays.push(u.to_string());
                    }
                }
                _ => return None,
            }
        }
        Some(out)
    }
}

/// A relay on one of our boxes as its box signs it (docs/design/transport.md,
/// Members-only relay addresses): where it answers (https to an IP and a TCP
/// port), its QUIC address discovery port (UDP), and the SHA-256 of its
/// self-signed certificate, which is all a node checks of its TLS. Written
/// `https://203.0.113.5:443 7842 <pin hex>`, and ` mapped` after it when the
/// ports are what the box's router mapped the relay's own ports onto.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RelaySpec {
    pub url: String,
    pub qad: u16,
    pub pin: [u8; 32],
    pub mapped: bool,
}

impl RelaySpec {
    pub fn new(addr: SocketAddr, qad: u16, pin: [u8; 32]) -> RelaySpec {
        RelaySpec { url: format!("https://{addr}"), qad, pin, mapped: false }
    }

    /// at the ports the box's router mapped its relay's own ports onto
    pub fn mapped(addr: SocketAddr, qad: u16, pin: [u8; 32]) -> RelaySpec {
        RelaySpec { mapped: true, ..RelaySpec::new(addr, qad, pin) }
    }

    /// where the relay answers; None for a URL that is not https to an IP
    pub fn addr(&self) -> Option<SocketAddr> {
        self.url.strip_prefix("https://")?.parse().ok()
    }

    pub fn parse(s: &str) -> Option<RelaySpec> {
        let mut it = s.split(' ');
        let (url, qad, pin) = (it.next()?, it.next()?, it.next()?);
        let mapped = match it.next() {
            None => false,
            Some("mapped") => true,
            Some(_) => return None,
        };
        if it.next().is_some() || s.len() > 200 {
            return None;
        }
        let mut p = [0u8; 32];
        hex::decode_to_slice(pin, &mut p).ok()?;
        let spec = RelaySpec { url: url.to_string(), qad: qad.parse().ok().filter(|q| *q > 0)?, pin: p, mapped };
        // the canonical form only, so a signature over it means one thing
        let addr = spec.addr()?;
        (addr.port() > 0 && spec.url == format!("https://{addr}") && spec.to_string() == s).then_some(spec)
    }

    /// the host a TLS client names: what the pin is looked up by
    pub fn host(&self) -> Option<String> {
        Some(self.addr()?.ip().to_string())
    }
}

impl fmt::Display for RelaySpec {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {} {}{}", self.url, self.qad, hex::encode(self.pin), if self.mapped { " mapped" } else { "" })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Box,
    Device,
    /// A TV an owner let in: no device, and served only what its pass names
    /// (docs/design/tv.md)
    Tv,
}

/// What the signed records say a key is: a box (named in the storage
/// Worker's boxes list, its binding signed by its TPM) or a device (listed in
/// its owner's account). `owner` is the member or organisation it belongs to.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Peer {
    pub kind: Kind,
    pub name: String,
    pub owner: String,
}

/// The trust rule: a key is taken only as what a signed record says it is.
/// An implementation answers from records it has already checked; it may
/// fetch once per connection setup, never per frame.
pub trait Trust: Send + Sync + 'static {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>>;
}

/// Trust from records checked elsewhere: the storage service fills it from
/// the verified boxes list and the owners' accounts, and replaces it whole on
/// each refresh, so a key a newer record drops is refused from then on.
#[derive(Default)]
pub struct Roster {
    keys: RwLock<HashMap<NodeKey, Peer>>,
}

impl Roster {
    pub fn new() -> Arc<Roster> {
        Arc::new(Roster::default())
    }

    pub fn set(&self, key: NodeKey, peer: Peer) {
        self.keys
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, peer);
    }

    pub fn remove(&self, key: &NodeKey) {
        self.keys
            .write()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    pub fn replace(&self, all: HashMap<NodeKey, Peer>) {
        *self.keys.write().unwrap_or_else(|e| e.into_inner()) = all;
    }

    /// every key it names as a box
    pub fn boxes(&self) -> Vec<NodeKey> {
        self.keys
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|(_, p)| p.kind == Kind::Box)
            .map(|(k, _)| *k)
            .collect()
    }

    pub fn get(&self, key: &NodeKey) -> Option<Peer> {
        self.keys
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }
}

impl Trust for Roster {
    fn check<'a>(&'a self, key: &'a NodeKey) -> BoxFuture<'a, Option<Peer>> {
        let p = self.get(key);
        Box::pin(async move { p })
    }
}

/// How a connection's bytes travel right now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Path {
    /// straight between the two nodes (same network, or a punched hole)
    Direct(SocketAddr),
    /// through one of our boxes' relays
    Relayed(String),
    /// in-process (`mem`), or not yet known
    Other,
}

#[derive(Debug)]
pub enum Error {
    /// the peer's key is in no signed record, or it refused ours
    Refused(String),
    /// the peer answered, and does not speak this protocol (an older version)
    NoProtocol,
    /// no path to the peer
    Unreachable(String),
    /// the connection or the transport has ended
    Closed(String),
    Io(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Refused(s) => write!(f, "refused: {s}"),
            Error::NoProtocol => write!(f, "the peer does not speak this protocol"),
            Error::Unreachable(s) => write!(f, "unreachable: {s}"),
            Error::Closed(s) => write!(f, "closed: {s}"),
            Error::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<io::Error> for Error {
    fn from(e: io::Error) -> Error {
        Error::Io(e)
    }
}

impl From<Error> for io::Error {
    fn from(e: Error) -> io::Error {
        match e {
            Error::Io(e) => e,
            Error::Refused(s) => io::Error::new(io::ErrorKind::PermissionDenied, s),
            Error::NoProtocol => io::Error::new(io::ErrorKind::NotConnected, e),
            Error::Unreachable(s) => io::Error::new(io::ErrorKind::NotConnected, s),
            Error::Closed(s) => io::Error::new(io::ErrorKind::ConnectionAborted, s),
        }
    }
}

pub type SendHalf = Box<dyn AsyncWrite + Send + Unpin>;
pub type RecvHalf = Box<dyn AsyncRead + Send + Unpin>;

/// One bidirectional stream. Shutting down `send` ends it for the reader.
pub struct Stream {
    pub send: SendHalf,
    pub recv: RecvHalf,
}

/// A connection to one peer whose key was checked against the signed records.
pub trait Connection: Send + Sync {
    /// the peer's proven key
    fn key(&self) -> NodeKey;
    /// what the signed records said it is when the connection was made
    fn peer(&self) -> &Peer;
    /// the protocol both sides agreed on
    fn alpn(&self) -> &[u8];
    fn open(&self) -> BoxFuture<'_, Result<Stream, Error>>;
    fn accept(&self) -> BoxFuture<'_, Result<Stream, Error>>;
    /// unreliable and unordered, at most `max_datagram` bytes
    fn send_datagram(&self, data: Bytes) -> Result<(), Error>;
    fn recv_datagram(&self) -> BoxFuture<'_, Result<Bytes, Error>>;
    fn max_datagram(&self) -> Option<usize>;
    fn path(&self) -> Path;
    /// datagrams that have come from the peer so far, its keep-alives among
    /// them: a number that stands still is a peer not heard. None where
    /// there is no network to go silent
    fn heard(&self) -> Option<u64> {
        None
    }
    /// None where there is no line
    fn line(&self) -> Option<Line> {
        None
    }
    fn close(&self, reason: &str);
    /// resolves once the connection has ended, from either side
    fn closed(&self) -> BoxFuture<'_, ()>;
}

pub type Conn = Arc<dyn Connection>;

/// A node: dial a key, accept.
pub trait Transport: Send + Sync {
    fn key(&self) -> NodeKey;
    /// where this node can be reached now, to publish
    fn addr(&self) -> NodeAddr;
    /// a connection to `to.key` speaking `alpn`, refused before any packet
    /// is sent when the key is in no signed record
    fn dial<'a>(&'a self, to: &'a NodeAddr, alpn: &'a [u8]) -> BoxFuture<'a, Result<Conn, Error>>;
    /// the next incoming connection from a key the signed records name;
    /// None once the transport is closed
    fn accept(&self) -> BoxFuture<'_, Option<Conn>>;
    fn close(&self) -> BoxFuture<'_, ()>;
}

/// The two protocols whose connections carry datagrams: the private
/// networks' (commonty_network::ALPN), and a device's way out through its
/// owner's box (commonty_network::out). On any other they are thrown away as
/// they come.
pub const NETWORKS: &[u8] = b"commonty/net/1";
pub const WAY_OUT: &[u8] = b"commonty/way-out/1";

/// What a connection says of the line it goes over
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Line {
    /// how long the peer's answers take
    pub answer: std::time::Duration,
    /// bytes sent so far, and those of them that were lost
    pub sent: u64,
    pub lost: u64,
}

/// The close code a node sends a key it refuses.
pub const REFUSED: u32 = 403;

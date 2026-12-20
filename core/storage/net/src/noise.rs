use crate::wire::{Key, MOST_FRAME};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::Duration;

// Straight connections on the house network go inside Noise (the `snow`
// crate): names, sizes and bytes are not in the clear, and only the box with
// the expected key can answer. NX: the box sends its static key in the
// handshake and proves it holds it; the payload is the box's Ed25519
// signature over that static key, so the client checks it against the box
// key it already knows. The static key is X25519 of its own, derived from the
// box's seed, so no key signs and agrees at once.
pub const PATTERN: &str = "Noise_NX_25519_ChaChaPoly_BLAKE2s";
const STATIC_CONTEXT: &str = "commonty storage noise static v1";
const BINDING: &[u8] = b"commonty storage noise static v1\0";
const MOST_MESSAGE: usize = 65535;
const TAG: usize = 16;

fn params() -> snow::params::NoiseParams {
    PATTERN
        .parse()
        .unwrap_or_else(|_| unreachable!("a fixed, valid pattern"))
}

fn err(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

// the box's Noise static key pair, and its signature over the public half
pub struct Static {
    private: [u8; 32],
    pub public: [u8; 32],
    signature: [u8; 64],
}

impl Static {
    pub fn of(key: &SigningKey) -> Static {
        let private = blake3::derive_key(STATIC_CONTEXT, &key.to_bytes());
        let public = curve25519_dalek::MontgomeryPoint::mul_base_clamped(private).to_bytes();
        let mut message = BINDING.to_vec();
        message.extend_from_slice(&public);
        Static {
            private,
            public,
            signature: key.sign(&message).to_bytes(),
        }
    }
}

fn send(stream: &mut TcpStream, msg: &[u8]) -> io::Result<()> {
    let mut out = Vec::with_capacity(msg.len() + 2);
    out.extend_from_slice(&(msg.len() as u16).to_be_bytes());
    out.extend_from_slice(msg);
    stream.write_all(&out)
}

fn receive(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    stream.read_exact(&mut len)?;
    let mut msg = vec![0u8; u16::from_be_bytes(len) as usize];
    stream.read_exact(&mut msg)?;
    Ok(msg)
}

// One frame, sealed in parts: its length, then the bytes, each part one Noise
// message.
fn write_frame(
    stream: &mut TcpStream,
    t: &mut snow::TransportState,
    frame: &[u8],
) -> io::Result<()> {
    let mut plain = (frame.len() as u32).to_be_bytes().to_vec();
    plain.extend_from_slice(frame);
    let mut buf = vec![0u8; MOST_MESSAGE];
    for part in plain.chunks(MOST_MESSAGE - TAG) {
        let n = t.write_message(part, &mut buf).map_err(err)?;
        send(stream, &buf[..n])?;
    }
    stream.flush()
}

fn read_frame(stream: &mut TcpStream, t: &mut snow::TransportState) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; MOST_MESSAGE];
    let mut plain = Vec::new();
    let mut want: Option<usize> = None;
    loop {
        let msg = receive(stream)?;
        let n = t.read_message(&msg, &mut buf).map_err(err)?;
        plain.extend_from_slice(&buf[..n]);
        if want.is_none() && plain.len() >= 4 {
            let len = u32::from_be_bytes([plain[0], plain[1], plain[2], plain[3]]) as usize;
            if len > MOST_FRAME + 4096 {
                return Err(err("frame too large"));
            }
            want = Some(len + 4);
        }
        match want {
            Some(w) if plain.len() > w => return Err(err("more than the frame")),
            Some(w) if plain.len() == w => return Ok(plain.split_off(4)),
            _ => {}
        }
    }
}

// The caller's end: one connection, kept while it works.
pub struct Client {
    stream: TcpStream,
    transport: snow::TransportState,
}

pub fn address(url: &str) -> io::Result<SocketAddr> {
    let hostport = url
        .split_once("://")
        .map_or(url, |(_, rest)| rest)
        .trim_end_matches('/');
    hostport
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "no such address"))
}

impl Client {
    pub fn connect(url: &str, box_key: &Key) -> io::Result<Client> {
        let mut stream = TcpStream::connect_timeout(&address(url)?, Duration::from_secs(3))?;
        stream.set_read_timeout(Some(Duration::from_secs(180)))?;
        stream.set_write_timeout(Some(Duration::from_secs(180)))?;
        stream.set_nodelay(true)?;
        let mut hs = snow::Builder::new(params())
            .build_initiator()
            .map_err(err)?;
        let mut buf = vec![0u8; MOST_MESSAGE];
        let n = hs.write_message(&[], &mut buf).map_err(err)?;
        send(&mut stream, &buf[..n])?;
        let reply = receive(&mut stream)?;
        let n = hs.read_message(&reply, &mut buf).map_err(err)?;
        let remote: [u8; 32] = hs
            .get_remote_static()
            .and_then(|s| s.try_into().ok())
            .ok_or_else(|| err("no static key"))?;
        let sig: [u8; 64] = buf[..n].try_into().map_err(|_| err("no binding"))?;
        let mut message = BINDING.to_vec();
        message.extend_from_slice(&remote);
        if !commonty_storage::keys::canonical_sig(box_key, &sig) {
            return Err(err("the other end is not that box"));
        }
        VerifyingKey::from_bytes(box_key)
            .and_then(|k| k.verify_strict(&message, &Signature::from_bytes(&sig)))
            .map_err(|_| err("the other end is not that box"))?;
        Ok(Client {
            stream,
            transport: hs.into_transport_mode().map_err(err)?,
        })
    }

    pub fn exchange(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        write_frame(&mut self.stream, &mut self.transport, frame)?;
        read_frame(&mut self.stream, &mut self.transport)
    }
}

// The box's end of one connection: the handshake, then frames in and answers
// out until the caller goes.
pub fn serve_connection(
    mut stream: TcpStream,
    s: &Static,
    handle: &dyn Fn(&[u8]) -> Vec<u8>,
) -> io::Result<()> {
    stream.set_read_timeout(Some(Duration::from_secs(300)))?;
    stream.set_write_timeout(Some(Duration::from_secs(180)))?;
    stream.set_nodelay(true)?;
    let mut hs = snow::Builder::new(params())
        .local_private_key(&s.private)
        .build_responder()
        .map_err(err)?;
    let mut buf = vec![0u8; MOST_MESSAGE];
    let first = receive(&mut stream)?;
    hs.read_message(&first, &mut buf).map_err(err)?;
    let n = hs.write_message(&s.signature, &mut buf).map_err(err)?;
    send(&mut stream, &buf[..n])?;
    let mut t = hs.into_transport_mode().map_err(err)?;
    loop {
        let frame = match read_frame(&mut stream, &mut t) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(e) => return Err(e),
        };
        write_frame(&mut stream, &mut t, &handle(&frame))?;
    }
}

// what answers each frame
pub type Handler = std::sync::Arc<dyn Fn(&[u8]) -> Vec<u8> + Send + Sync>;

// a listener whose every connection is served on a thread of its own
pub async fn serve(
    listener: tokio::net::TcpListener,
    key: SigningKey,
    handle: Handler,
) -> io::Result<()> {
    serve_from(listener, key, std::sync::Arc::new(move |frame: &[u8], _| handle(frame))).await
}

// what answers each frame, told where the connection came from
pub type FromHandler = std::sync::Arc<dyn Fn(&[u8], std::net::SocketAddr) -> Vec<u8> + Send + Sync>;

// The same, the handler told the peer's address with each frame
pub async fn serve_from(
    listener: tokio::net::TcpListener,
    key: SigningKey,
    handle: FromHandler,
) -> io::Result<()> {
    let s = std::sync::Arc::new(Static::of(&key));
    loop {
        let (conn, from) = listener.accept().await?;
        let conn = conn.into_std()?;
        conn.set_nonblocking(false)?;
        let (s, handle) = (s.clone(), handle.clone());
        tokio::task::spawn_blocking(move || {
            let _ = serve_connection(conn, &s, &|frame: &[u8]| handle(frame, from));
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_static_key_is_bound_to_the_box_key() {
        let k = SigningKey::from_bytes(&[5; 32]);
        let s = Static::of(&k);
        let mut message = BINDING.to_vec();
        message.extend_from_slice(&s.public);
        assert!(k
            .verifying_key()
            .verify_strict(&message, &Signature::from_bytes(&s.signature))
            .is_ok());
        assert_eq!(s.public, Static::of(&k).public);
        assert_ne!(
            s.public,
            Static::of(&SigningKey::from_bytes(&[6; 32])).public
        );
    }
}

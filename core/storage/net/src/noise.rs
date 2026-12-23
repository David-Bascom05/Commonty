use crate::wire::{Key, MOST_FRAME};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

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

// Linux accounts twice the requested size for protocol bookkeeping. Keep
// kernel autotuning from multiplying the application connection budget.
const SOCKET_BUFFER: usize = 64 << 10;
fn bound_socket(socket: socket2::SockRef<'_>) -> io::Result<()> {
    socket.set_recv_buffer_size(SOCKET_BUFFER)?;
    socket.set_send_buffer_size(SOCKET_BUFFER)
}

fn send_until(stream: &mut TcpStream, msg: &[u8], deadline: Instant) -> io::Result<()> {
    for mut bytes in [&(msg.len() as u16).to_be_bytes()[..], msg] {
        while !bytes.is_empty() {
            let remaining = deadline.checked_duration_since(Instant::now()).ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "frame write deadline"))?;
            stream.set_write_timeout(Some(remaining))?;
            let n = stream.write(bytes)?;
            if n == 0 { return Err(io::ErrorKind::WriteZero.into()); }
            bytes = &bytes[n..];
        }
    }
    Ok(())
}
fn send(stream: &mut TcpStream, msg: &[u8]) -> io::Result<()> {
    send_until(stream, msg, Instant::now() + crate::resource::FRAME_TIME)
}
fn exact_until(stream: &mut TcpStream, mut bytes: &mut [u8], deadline: Instant) -> io::Result<()> {
    while !bytes.is_empty() {
        let remaining = deadline.checked_duration_since(Instant::now()).ok_or_else(|| io::Error::new(io::ErrorKind::TimedOut, "frame read deadline"))?;
        stream.set_read_timeout(Some(remaining))?;
        let n = stream.read(bytes)?;
        if n == 0 { return Err(io::ErrorKind::UnexpectedEof.into()); }
        bytes = &mut bytes[n..];
    }
    Ok(())
}
fn receive_until(stream: &mut TcpStream, deadline: Instant) -> io::Result<Vec<u8>> {
    let mut len = [0u8; 2];
    exact_until(stream, &mut len, deadline)?;
    let mut msg = vec![0u8; u16::from_be_bytes(len) as usize];
    exact_until(stream, &mut msg, deadline)?;
    Ok(msg)
}
fn receive(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    receive_until(stream, Instant::now() + crate::resource::FRAME_TIME)
}

// Prefix and payload are separate Noise messages; no full-frame prefix copy.
fn write_frame(stream: &mut TcpStream, t: &mut snow::TransportState, frame: &[u8]) -> io::Result<()> {
    if frame.len() > MOST_FRAME + 4096 { return Err(err("frame too large")); }
    let deadline = Instant::now() + crate::resource::FRAME_TIME;
    let mut buf = vec![0u8; MOST_MESSAGE];
    let n = t.write_message(&(frame.len() as u32).to_be_bytes(), &mut buf).map_err(err)?;
    send_until(stream, &buf[..n], deadline)?;
    for part in frame.chunks(MOST_MESSAGE - TAG) {
        let n = t.write_message(part, &mut buf).map_err(err)?;
        send_until(stream, &buf[..n], deadline)?;
    }
    stream.flush()
}
fn read_frame(stream: &mut TcpStream, t: &mut snow::TransportState) -> io::Result<Vec<u8>> {
    read_frame_admitted(stream, t, None).map(|(frame, _)| frame)
}
fn read_frame_admitted(stream: &mut TcpStream, t: &mut snow::TransportState, admitted: Option<&crate::resource::Budget>) -> io::Result<(Vec<u8>, Option<tokio::sync::OwnedSemaphorePermit>)> {
    let mut deadline = Instant::now() + crate::resource::FRAME_TIME;
    let mut buf = vec![0u8; MOST_MESSAGE];
    let mut plain = Vec::new();
    let mut prefix = Vec::with_capacity(4);
    let mut want: Option<usize> = None;
    let mut permit = None;
    loop {
        let msg = receive_until(stream, deadline)?;
        if let (Some(budget), None) = (admitted, &permit) {
            let wait = deadline.min(Instant::now() + budget.busy_wait);
            permit = Some(budget.frame_until(wait).ok_or_else(|| io::Error::new(io::ErrorKind::WouldBlock, "storage frame budget exhausted"))?);
            // the wait is not the caller's: it has a frame's whole time from here
            deadline = Instant::now() + crate::resource::FRAME_TIME;
        }
        let n = t.read_message(&msg, &mut buf).map_err(err)?;
        let mut bytes = &buf[..n];
        if want.is_none() {
            let take = (4 - prefix.len()).min(bytes.len());
            prefix.extend_from_slice(&bytes[..take]);
            bytes = &bytes[take..];
            if prefix.len() == 4 {
                let len = u32::from_be_bytes(prefix[..].try_into().unwrap()) as usize;
                if len > MOST_FRAME + 4096 { return Err(err("frame too large")); }
                want = Some(len);
                plain.reserve_exact(len);
            }
        }
        if let Some(w) = want {
            if bytes.len() > w.saturating_sub(plain.len()) { return Err(err("more than the frame")); }
            plain.extend_from_slice(bytes);
            if plain.len() == w { return Ok((plain, permit)); }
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
        bound_socket(socket2::SockRef::from(&stream))?;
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
    stream: TcpStream,
    s: &Static,
    handle: &dyn Fn(&[u8]) -> Vec<u8>,
) -> io::Result<()> {
    serve_connection_with(stream, s, handle, crate::resource::network())
}

// The same, admitting frames against this server's own budget.
pub fn serve_connection_with(
    mut stream: TcpStream,
    s: &Static,
    handle: &dyn Fn(&[u8]) -> Vec<u8>,
    budget: &crate::resource::Budget,
) -> io::Result<()> {
    bound_socket(socket2::SockRef::from(&stream))?;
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
        let (frame, _permit) = match read_frame_admitted(&mut stream, &mut t, Some(budget)) {
            Ok(f) => f,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(()),
            // the rest of this frame is unread: say busy, then end the connection
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                let _ = write_frame(&mut stream, &mut t, crate::wire::BUSY);
                return Err(e);
            }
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
    serve_with(listener, key, handle, crate::resource::network().clone()).await
}

// The same, with the connections and frames of this server alone: admission
// belongs to the serving box (its daemon's one budget), never to every server
// that happens to share a process.
pub async fn serve_with(
    listener: tokio::net::TcpListener,
    key: SigningKey,
    handle: Handler,
    budget: crate::resource::Budget,
) -> io::Result<()> {
    serve_from_with(listener, key, std::sync::Arc::new(move |frame: &[u8], _| handle(frame)), budget).await
}

// what answers each frame, told where the connection came from
pub type FromHandler = std::sync::Arc<dyn Fn(&[u8], std::net::SocketAddr) -> Vec<u8> + Send + Sync>;

// The same, the handler told the peer's address with each frame
pub async fn serve_from(
    listener: tokio::net::TcpListener,
    key: SigningKey,
    handle: FromHandler,
) -> io::Result<()> {
    serve_from_with(listener, key, handle, crate::resource::network().clone()).await
}

async fn serve_from_with(
    listener: tokio::net::TcpListener,
    key: SigningKey,
    handle: FromHandler,
    budget: crate::resource::Budget,
) -> io::Result<()> {
    bound_socket(socket2::SockRef::from(&listener))?;
    let s = std::sync::Arc::new(Static::of(&key));
    loop {
        let (conn, from) = listener.accept().await?;
        let Ok(connection_permit) = budget.connections.clone().try_acquire_owned() else { continue; };
        let conn = conn.into_std()?;
        conn.set_nonblocking(false)?;
        let (s, handle, budget) = (s.clone(), handle.clone(), budget.clone());
        tokio::task::spawn_blocking(move || {
            let _connection_permit = connection_permit;
            let _ = serve_connection_with(conn, &s, &|frame: &[u8]| handle(frame, from), &budget);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Two servers in one process (tests, or tools) must not refuse each
    // other's frames: admission is the serving box's, not the process's.
    #[test]
    fn a_saturated_budget_elsewhere_does_not_refuse_this_server() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let key = SigningKey::from_bytes(&[71; 32]);
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let addr = listener.local_addr().unwrap();
        rt.spawn(serve_with(listener, key.clone(), std::sync::Arc::new(|frame: &[u8]| frame.to_vec()), crate::resource::per_server()));
        // every frame permit of the process-wide budget is taken
        let global = crate::resource::network();
        let held: Vec<_> = std::iter::from_fn(|| global.frame()).collect();
        assert!(global.frame().is_none() && !held.is_empty());
        let mut client = Client::connect(&format!("http://{addr}"), &key.verifying_key().to_bytes()).unwrap();
        assert_eq!(client.exchange(b"still admitted").unwrap(), b"still admitted");
        drop(held);
    }

    // A box busy with its whole frame budget makes the next caller wait for a
    // slot; refusing at once turned load into missing pieces on readers.
    #[test]
    fn a_busy_server_queues_frames_instead_of_dropping_them() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let key = SigningKey::from_bytes(&[72; 32]);
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let addr = listener.local_addr().unwrap();
        let slow = std::sync::Arc::new(|frame: &[u8]| { std::thread::sleep(Duration::from_millis(300)); frame.to_vec() });
        rt.spawn(serve_with(listener, key.clone(), slow, crate::resource::Budget::new(1, 8)));
        let url = format!("http://{addr}"); let public = key.verifying_key().to_bytes();
        let answers: Vec<_> = std::thread::scope(|s| (0..4u8).map(|i| { let (url, public) = (&url, &public);
            s.spawn(move || Client::connect(url, public).and_then(|mut c| c.exchange(&[i]))) }).collect::<Vec<_>>()
            .into_iter().map(|h| h.join().unwrap()).collect());
        for (i, answer) in answers.into_iter().enumerate() { assert_eq!(answer.unwrap(), vec![i as u8]); }
    }

    // Past its bounded wait a busy box answers busy and ends the connection:
    // the caller learns to try again, not that the piece is missing.
    #[test]
    fn past_the_wait_a_busy_server_says_busy() {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let key = SigningKey::from_bytes(&[73; 32]);
        let listener = rt.block_on(tokio::net::TcpListener::bind("127.0.0.1:0")).unwrap();
        let addr = listener.local_addr().unwrap();
        let slow = std::sync::Arc::new(|frame: &[u8]| { std::thread::sleep(Duration::from_millis(500)); frame.to_vec() });
        rt.spawn(serve_with(listener, key.clone(), slow, crate::resource::Budget::new(1, 8).with_busy_wait(Duration::from_millis(50))));
        let url = format!("http://{addr}"); let public = key.verifying_key().to_bytes();
        let answers: Vec<_> = std::thread::scope(|s| (0..2u8).map(|i| { let (url, public) = (&url, &public);
            s.spawn(move || { std::thread::sleep(Duration::from_millis(100 * i as u64)); Client::connect(url, public).and_then(|mut c| c.exchange(&[i])) }) }).collect::<Vec<_>>()
            .into_iter().map(|h| h.join().unwrap()).collect());
        assert_eq!(answers[0].as_ref().unwrap(), &vec![0u8]);
        assert_eq!(answers[1].as_ref().unwrap(), crate::wire::BUSY);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tcp_kernel_buffers_are_bounded_before_acceptance() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        bound_socket(socket2::SockRef::from(&listener)).unwrap();
        let client = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (accepted, _) = listener.accept().unwrap();
        // Accepted sockets inherit the listener limits before userspace reads.
        let socket = socket2::SockRef::from(&accepted);
        assert!(socket.recv_buffer_size().unwrap() <= 2 * SOCKET_BUFFER);
        assert!(socket.send_buffer_size().unwrap() <= 2 * SOCKET_BUFFER);
        bound_socket(socket2::SockRef::from(&client)).unwrap();
        assert!(socket2::SockRef::from(&client).recv_buffer_size().unwrap() <= 2 * SOCKET_BUFFER);
    }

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

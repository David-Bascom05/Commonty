// The app's own network, where the OS gives it no interface (no approval, a
// platform without one): a TCP/IP stack in the app (smoltcp) on the node's
// port, for the app's own connections and for port forwarding (a local port
// whose connections, and datagrams, go to an address on the network). Names
// resolve from the router's table directly.

use crate::packet::{self, MTU};
use crate::router::{Port, Router};
use bytes::Bytes;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::{tcp, udp};
use smoltcp::time::Instant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr};
use std::collections::{HashMap, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio::sync::mpsc;

/// programs on this computer one forwarded port carries datagrams for at
/// once, at most: one more takes the place of the one longest silent
pub const UDP_PROGRAMS: usize = 64;
/// and in all of a stack's forwards
pub const UDP_FLOWS: usize = 256;
/// a program silent this long both ways is forgotten: past the two minutes
/// a NAT keeps one at least (RFC 4787), so a game in a lobby stays
pub const UDP_IDLE: Duration = Duration::from_secs(5 * 60);
// datagrams waiting one way for one program, at most: more are dropped, as
// any network drops them
const DATAGRAMS: usize = 64;

/// bytes of one connection on their way at once, each way, at most
pub(crate) const WINDOW: usize = 1 << 18;

/// connections one served node takes at once, at most
pub const SERVED: usize = 32;
// a served connection whose other side fell silent is asked after this long,
// and ended after four times that
const SILENT: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(30);

/// Either end of what a served port is connected to
pub trait Local: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Local for T {}

/// What a served node connects a taken port to; None where it cannot
pub type Dial = Arc<dyn Fn(u16) -> futures_util::future::BoxFuture<'static, Option<Box<dyn Local>>> + Send + Sync>;

struct Wire {
    rx: VecDeque<Bytes>,
    tx: Vec<Vec<u8>>,
}

pub(crate) struct Rx(pub Bytes);
struct Tx<'a>(&'a mut Vec<Vec<u8>>);

impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}

impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = vec![0u8; len];
        let r = f(&mut b);
        self.0.push(b);
        r
    }
}

impl Device for Wire {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;

    fn receive(&mut self, _: Instant) -> Option<(Rx, Tx<'_>)> {
        let p = self.rx.pop_front()?;
        Some((Rx(p), Tx(&mut self.tx)))
    }

    fn transmit(&mut self, _: Instant) -> Option<Tx<'_>> {
        Some(Tx(&mut self.tx))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ip;
        c.max_transmission_unit = MTU;
        c
    }
}

pub(crate) struct Flow {
    pub handle: SocketHandle,
    // bytes from the local side, waiting for room in the socket
    pub up: VecDeque<u8>,
    pub from_local: mpsc::Receiver<Vec<u8>>,
    pub to_local: Option<mpsc::Sender<Vec<u8>>>,
    pub local_done: bool,
    // how much of it is held
    pub most: usize,
}

// datagrams between one program here and one address there
pub(crate) struct Datagrams {
    handle: SocketHandle,
    port: u16,
    to: SocketAddr,
    up: VecDeque<Vec<u8>>,
    from_local: mpsc::Receiver<Vec<u8>>,
    to_local: mpsc::Sender<Vec<u8>>,
    local_done: bool,
}

struct Open {
    udp: bool,
    to: SocketAddr,
    from_local: mpsc::Receiver<Vec<u8>>,
    to_local: mpsc::Sender<Vec<u8>>,
}

/// The node's stack: connections to addresses on its network.
pub struct Stack {
    router: Arc<Router>,
    net: crate::addr::NetId,
    node: String,
    open: mpsc::Sender<Open>,
}

impl Stack {
    pub fn start(router: Arc<Router>, port: Port) -> Option<Arc<Stack>> {
        Self::run(router, port, None)
    }

    /// A computer on the network, for the tests of what connects to one:
    /// its port `taken` answered by what listens at `by` on this machine
    pub fn computer(router: Arc<Router>, port: Port, taken: u16, by: SocketAddr) -> Option<Arc<Stack>> {
        Self::serve(router, port, vec![taken], Arc::new(move |_| Box::pin(async move {
            TcpStream::connect(by).await.ok().map(|s| Box::new(s) as Box<dyn Local>)
        })))
    }

    /// A node that answers for something else: each connection to one of
    /// `ports`, and to no other, is carried to what `dial` connects it to
    pub fn serve(router: Arc<Router>, port: Port, ports: Vec<u16>, dial: Dial) -> Option<Arc<Stack>> {
        Self::run(router, port, Some((ports, dial)))
    }

    fn run(router: Arc<Router>, mut port: Port, answers: Option<(Vec<u16>, Dial)>) -> Option<Arc<Stack>> {
        let nets = router.networks();
        let x = nets.iter().find(|n| n.id == port.net)?.nodes.iter().find(|x| x.key() == port.node)?.clone();
        let (net, node) = (port.net, port.node.clone());
        let (open_tx, mut open_rx) = mpsc::channel::<Open>(64);
        let r = router.clone();
        tokio::spawn(async move {
            let mut wire = Wire { rx: VecDeque::new(), tx: vec![] };
            let mut iface = Interface::new(Config::new(HardwareAddress::Ip), &mut wire, Instant::now());
            iface.update_ip_addrs(|a| {
                let _ = a.push(IpCidr::new(IpAddress::from(x.v6), 48));
                if let Some(v4) = x.v4 {
                    let _ = a.push(IpCidr::new(IpAddress::from(v4), 16));
                }
            });
            let mut sockets = SocketSet::new(vec![]);
            let mut flows: Vec<Flow> = vec![];
            let mut datagrams: Vec<Datagrams> = vec![];
            let mut next_port: u16 = 49152;
            // datagrams in two packets: those sent are numbered, those that
            // come are joined, and only from where a forward goes
            let (mut split, mut join) = (0u32, packet::Join::default());
            let buffers = || tcp::Socket::new(tcp::SocketBuffer::new(vec![0; WINDOW]), tcp::SocketBuffer::new(vec![0; WINDOW]));
            let mut waiting: HashMap<u16, SocketHandle> = HashMap::new();
            loop {
                for (taken, dial) in answers.iter().flat_map(|(ports, dial)| ports.iter().map(move |p| (*p, dial))) {
                    if waiting.get(&taken).is_some_and(|h| sockets.get::<tcp::Socket>(*h).state() != tcp::State::Listen) {
                        let handle = waiting.remove(&taken).expect("waiting");
                        let (up, from_local) = mpsc::channel(64);
                        let (to_local, down) = mpsc::channel::<Vec<u8>>(64);
                        let local = dial(taken);
                        tokio::spawn(async move {
                            if let Some(local) = local.await {
                                between(local, PIECE, up, down).await;
                            }
                        });
                        flows.push(Flow { handle, up: VecDeque::new(), from_local, to_local: Some(to_local), local_done: false, most: WINDOW });
                    }
                    if flows.len() >= SERVED {
                        if let Some(h) = waiting.remove(&taken) {
                            sockets.remove(h);
                        }
                    } else if let std::collections::hash_map::Entry::Vacant(at) = waiting.entry(taken) {
                        let mut s = buffers();
                        s.set_keep_alive(Some(SILENT));
                        s.set_timeout(Some(SILENT * 4));
                        if s.listen(taken).is_ok() {
                            at.insert(sockets.add(s));
                        }
                    }
                }
                let now = Instant::now();
                iface.poll(now, &mut wire, &mut sockets);
                for p in wire.tx.drain(..) {
                    r.send(&port.net, &port.node, p.into());
                }
                flows.retain_mut(|f| pump(&mut sockets, f, |_| true));
                datagrams.retain_mut(|d| {
                    let from = if d.to.is_ipv6() { Some(IpAddr::V6(x.v6)) } else { x.v4.map(IpAddr::V4) };
                    pump_datagrams(&mut sockets, d, |port, b, to| {
                        let Some(p) = from.and_then(|from| packet::make_udp(from, port, to.ip(), to.port(), b)) else { return };
                        split = split.wrapping_add(1);
                        wire.tx.extend(packet::split(p, split));
                    })
                });
                iface.poll(Instant::now(), &mut wire, &mut sockets);
                for p in wire.tx.drain(..) {
                    r.send(&port.net, &port.node, p.into());
                }
                let wait = iface.poll_delay(Instant::now(), &sockets).map(|d| Duration::from_micros(d.total_micros())).unwrap_or(Duration::from_millis(50)).min(Duration::from_millis(50));
                tokio::select! {
                    p = port.rx.recv() => match p {
                        Some(p) if packet::is_piece(&p) && !packet::addrs(&p).is_some_and(|(s, _)| datagrams.iter().any(|d| d.to.ip() == s)) => {}
                        Some(p) => match join.take(&p) {
                            packet::Joined::Whole => wire.rx.push_back(p),
                            packet::Joined::Now(p) => wire.rx.push_back(p.into()),
                            packet::Joined::Kept => {}
                        },
                        None => return,
                    },
                    o = open_rx.recv() => {
                        let Some(o) = o else { return };
                        next_port = if next_port == u16::MAX { 49152 } else { next_port + 1 };
                        if o.udp {
                            // over the most, `o` goes, and its receiver ends
                            if datagrams.len() < UDP_FLOWS {
                                while datagrams.iter().any(|d| d.port == next_port) {
                                    next_port = if next_port == u16::MAX { 49152 } else { next_port + 1 };
                                }
                                let queue = || udp::PacketBuffer::new(vec![udp::PacketMetadata::EMPTY; DATAGRAMS], vec![0; DATAGRAMS * MTU]);
                                let mut s = udp::Socket::new(queue(), queue());
                                if s.bind(next_port).is_ok() {
                                    datagrams.push(Datagrams { handle: sockets.add(s), port: next_port, to: o.to, up: VecDeque::new(), from_local: o.from_local, to_local: o.to_local, local_done: false });
                                }
                            }
                            continue;
                        }
                        let mut s = buffers();
                        if s.connect(iface.context(), (IpAddress::from(o.to.ip()), o.to.port()), next_port).is_ok() {
                            let handle = sockets.add(s);
                            flows.push(Flow { handle, up: VecDeque::new(), from_local: o.from_local, to_local: Some(o.to_local), local_done: false, most: WINDOW });
                        }
                    }
                    _ = said(&mut flows, &mut datagrams) => {}
                    _ = tokio::time::sleep(wait) => {}
                }
            }
        });
        Some(Arc::new(Stack { router, net, node, open: open_tx }))
    }

    /// Whether it ended: its node is gone, or another took its port
    pub fn ended(&self) -> bool {
        self.open.is_closed()
    }

    /// An address on the network by name, from the records.
    pub fn resolve(&self, name: &str) -> Option<IpAddr> {
        let names = self.router.names(&self.net, &self.node);
        let (v4, v6) = names.lookup(name)?;
        // the names are those of all this device's networks, and a packet for
        // another's address goes nowhere from here
        let nets = self.router.networks();
        let net = nets.iter().find(|n| n.id == self.net)?;
        let v6 = v6.iter().find(|a| net.nodes.iter().any(|n| n.v6 == **a)).map(|a| IpAddr::from(*a));
        v6.or_else(|| v4.iter().find(|a| net.nodes.iter().any(|n| n.v4 == Some(**a))).map(|a| IpAddr::from(*a)))
    }

    /// A connection to `to` on the network: bytes sent go to it, bytes
    /// received came from it; dropping the sender closes our side, and the
    /// receiver ends when the other side has closed. None once the stack ended
    pub async fn open(&self, to: SocketAddr) -> Option<(mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>)> {
        self.opened(false, to).await
    }

    /// Datagrams to and from `to` on the network, each one whole or not at
    /// all, from a port of their own there; what others send that port is
    /// dropped. Ends as `open` does, the receiver also when the stack has
    /// `UDP_FLOWS` already
    pub async fn open_udp(&self, to: SocketAddr) -> Option<(mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>)> {
        self.opened(true, to).await
    }

    async fn opened(&self, udp: bool, to: SocketAddr) -> Option<(mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>)> {
        let (up_tx, up_rx) = mpsc::channel(64);
        let (down_tx, down_rx) = mpsc::channel::<Vec<u8>>(64);
        self.open.send(Open { udp, to, from_local: up_rx, to_local: down_tx }).await.ok()?;
        Some((up_tx, down_rx))
    }

    /// One local TCP connection carried to `to` on the network.
    pub async fn carry(&self, local: TcpStream, to: SocketAddr) {
        let Some((up, down)) = self.open(to).await else { return };
        between(local, PIECE, up, down).await;
    }

    /// Forwards every connection to `listener` to `to` on the network, until
    /// the stack ends.
    pub async fn forward(self: Arc<Self>, listener: TcpListener, to: SocketAddr) {
        loop {
            let s = tokio::select! {
                s = listener.accept() => s,
                _ = self.open.closed() => return,
            };
            let Ok((s, _)) = s else { return };
            let me = self.clone();
            tokio::spawn(async move { me.carry(s, to).await });
        }
    }

    /// Forwards the datagrams that come to `local` to `to` on the network and
    /// its answers back, each program's (by its own port) apart from the
    /// others', until the stack ends.
    pub async fn forward_udp(self: Arc<Self>, local: UdpSocket, to: SocketAddr) {
        let local = Arc::new(local);
        let mut programs: HashMap<SocketAddr, Program> = HashMap::new();
        // whole, whatever its size: one cut short must not go on as another
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let (n, from) = tokio::select! {
                got = local.recv_from(&mut buf) => match got {
                    Ok(got) => got,
                    // Windows says here that a program answered earlier is gone
                    Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => continue,
                    Err(_) => return,
                },
                _ = self.open.closed() => return,
                _ = tokio::time::sleep(UDP_IDLE) => {
                    programs.retain(|_, p| !p.over());
                    continue;
                }
            };
            if programs.get(&from).is_none_or(|p| p.answers.is_finished()) {
                programs.retain(|_, p| !p.over());
                if programs.len() >= UDP_PROGRAMS {
                    let silent = programs.iter().min_by_key(|(_, p)| p.last()).map(|(a, _)| *a);
                    silent.and_then(|a| programs.remove(&a));
                }
                let Some((up, mut down)) = self.open_udp(to).await else { return };
                let heard = Arc::new(Mutex::new(std::time::Instant::now()));
                let (back, at) = (local.clone(), heard.clone());
                let answers = tokio::spawn(async move {
                    while let Some(b) = down.recv().await {
                        *at.lock().unwrap_or_else(|e| e.into_inner()) = std::time::Instant::now();
                        let _ = back.send_to(&b, from).await;
                    }
                });
                programs.insert(from, Program { up, heard, answers });
            }
            if let Some(p) = programs.get(&from) {
                *p.heard.lock().unwrap_or_else(|e| e.into_inner()) = std::time::Instant::now();
                let _ = p.up.try_send(buf[..n].to_vec());
            }
        }
    }
}

// a program of this computer that sends datagrams to a forwarded port
struct Program {
    up: mpsc::Sender<Vec<u8>>,
    // when a datagram last went either way
    heard: Arc<Mutex<std::time::Instant>>,
    answers: tokio::task::JoinHandle<()>,
}

impl Program {
    fn last(&self) -> std::time::Instant {
        *self.heard.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn over(&self) -> bool {
        self.answers.is_finished() || self.last().elapsed() >= UDP_IDLE
    }
}

impl Drop for Program {
    fn drop(&mut self) {
        self.answers.abort();
    }
}

const PIECE: usize = 16384;

// one local connection's bytes and a flow's, both ways, until both ended
// `piece` read at once
pub(crate) async fn between(local: impl Local, piece: usize, up_tx: mpsc::Sender<Vec<u8>>, mut down_rx: mpsc::Receiver<Vec<u8>>) {
    let (mut lr, mut lw) = tokio::io::split(local);
    let up = async {
        let mut buf = vec![0u8; piece];
        while let Ok(n) = lr.read(&mut buf).await {
            if n == 0 || up_tx.send(buf[..n].to_vec()).await.is_err() {
                break;
            }
        }
        drop(up_tx);
    };
    let down = async {
        while let Some(b) = down_rx.recv().await {
            if lw.write_all(&b).await.is_err() {
                break;
            }
        }
        let _ = lw.shutdown().await;
    };
    tokio::join!(up, down);
}

// waits until a local side says something, which its flow then holds: a letter
// typed goes at once, not when the stack next wakes
pub(crate) async fn said(flows: &mut [Flow], datagrams: &mut [Datagrams]) {
    std::future::poll_fn(|cx| {
        let mut any = false;
        for f in flows.iter_mut().filter(|f| !f.local_done && f.up.len() < f.most) {
            match f.from_local.poll_recv(cx) {
                Poll::Ready(Some(b)) => f.up.extend(b),
                Poll::Ready(None) => f.local_done = true,
                Poll::Pending => continue,
            }
            any = true;
        }
        for d in datagrams.iter_mut().filter(|d| !d.local_done && d.up.len() < DATAGRAMS) {
            match d.from_local.poll_recv(cx) {
                Poll::Ready(Some(b)) => d.up.push_back(b),
                Poll::Ready(None) => d.local_done = true,
                Poll::Pending => continue,
            }
            any = true;
        }
        if any { Poll::Ready(()) } else { Poll::Pending }
    }).await
}

// moves what is ready between one flow's socket and its local side; false
// once both are done
pub(crate) fn pump(sockets: &mut SocketSet<'_>, f: &mut Flow, mut may: impl FnMut(usize) -> bool) -> bool {
    let s = sockets.get_mut::<tcp::Socket>(f.handle);
    while !f.local_done && f.up.len() < f.most {
        match f.from_local.try_recv() {
            Ok(b) => f.up.extend(b),
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => f.local_done = true,
        }
    }
    if s.can_send() && !f.up.is_empty() {
        let (a, _) = f.up.as_slices();
        if let Ok(n) = s.send_slice(a) {
            f.up.drain(..n);
        }
    }
    if f.local_done && f.up.is_empty() && s.may_send() {
        s.close();
    }
    if let Some(tx) = &f.to_local {
        while s.can_recv() {
            let Ok(permit) = tx.try_reserve() else { break };
            if !may(s.recv_queue()) {
                break;
            }
            let mut out = vec![];
            let _ = s.recv(|b| {
                out.extend_from_slice(b);
                (b.len(), ())
            });
            permit.send(out);
        }
        if !s.may_recv() && !matches!(s.state(), tcp::State::SynSent | tcp::State::SynReceived | tcp::State::Listen) {
            f.to_local = None;
        }
    }
    let done = s.state() == tcp::State::Closed || s.state() == tcp::State::TimeWait;
    if done {
        f.to_local = None;
        sockets.remove(f.handle);
        return false;
    }
    true
}

// the same for datagrams; false once the program here is done
// `large` sends one that takes two packets
fn pump_datagrams(sockets: &mut SocketSet<'_>, d: &mut Datagrams, mut large: impl FnMut(u16, &[u8], SocketAddr)) -> bool {
    let s = sockets.get_mut::<udp::Socket>(d.handle);
    while !d.local_done && d.up.len() < DATAGRAMS {
        match d.from_local.try_recv() {
            Ok(b) => d.up.push_back(b),
            Err(mpsc::error::TryRecvError::Empty) => break,
            Err(mpsc::error::TryRecvError::Disconnected) => d.local_done = true,
        }
    }
    // over `UDP_MOST`: dropped, as on a path that does not take it
    let most = MTU - if d.to.is_ipv6() { 48 } else { 28 };
    while s.can_send() {
        let Some(b) = d.up.pop_front() else { break };
        if b.len() <= most {
            let _ = s.send_slice(&b, (IpAddress::from(d.to.ip()), d.to.port()));
        } else if b.len() <= packet::UDP_MOST {
            large(d.port, &b, d.to);
        }
    }
    while let Ok((b, from)) = s.recv() {
        if IpAddr::from(from.endpoint.addr) == d.to.ip() && from.endpoint.port == d.to.port() {
            let _ = d.to_local.try_send(b.to_vec());
        }
    }
    if d.to_local.is_closed() || (d.local_done && d.up.is_empty() && s.send_queue() == 0) {
        sockets.remove(d.handle);
        return false;
    }
    true
}

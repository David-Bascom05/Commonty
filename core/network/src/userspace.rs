// The app's own network, where the OS gives it no interface (no approval, a
// platform without one): a TCP/IP stack in the app (smoltcp) on the node's
// port, for the app's own connections and for port forwarding (a local port
// whose connections go to an address on the network). Names resolve from the
// router's table directly.

use crate::packet::MTU;
use crate::router::{Port, Router};
use bytes::Bytes;
use smoltcp::iface::{Config, Interface, SocketHandle, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp;
use smoltcp::time::Instant;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr};
use std::collections::VecDeque;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

struct Wire {
    rx: VecDeque<Bytes>,
    tx: Vec<Vec<u8>>,
}

struct Rx(Bytes);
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

struct Flow {
    handle: SocketHandle,
    // bytes from the local side, waiting for room in the socket
    up: VecDeque<u8>,
    from_local: mpsc::Receiver<Vec<u8>>,
    to_local: Option<mpsc::Sender<Vec<u8>>>,
    local_done: bool,
}

struct Open {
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
        Self::run(router, port, Some((taken, by)))
    }

    fn run(router: Arc<Router>, mut port: Port, answers: Option<(u16, SocketAddr)>) -> Option<Arc<Stack>> {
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
            let mut next_port: u16 = 49152;
            let buffers = || tcp::Socket::new(tcp::SocketBuffer::new(vec![0; 1 << 18]), tcp::SocketBuffer::new(vec![0; 1 << 18]));
            let mut waiting: Option<SocketHandle> = None;
            loop {
                if let Some((taken, by)) = answers {
                    if let Some(handle) = waiting.take_if(|h| sockets.get::<tcp::Socket>(*h).state() != tcp::State::Listen) {
                        let (up, from_local) = mpsc::channel(64);
                        let (to_local, down) = mpsc::channel::<Vec<u8>>(64);
                        tokio::spawn(async move {
                            if let Ok(local) = TcpStream::connect(by).await {
                                between(local, up, down).await;
                            }
                        });
                        flows.push(Flow { handle, up: VecDeque::new(), from_local, to_local: Some(to_local), local_done: false });
                    }
                    if waiting.is_none() {
                        let mut s = buffers();
                        waiting = s.listen(taken).is_ok().then(|| sockets.add(s));
                    }
                }
                let now = Instant::now();
                iface.poll(now, &mut wire, &mut sockets);
                for p in wire.tx.drain(..) {
                    r.send(&port.net, &port.node, p.into());
                }
                flows.retain_mut(|f| pump(&mut sockets, f));
                iface.poll(Instant::now(), &mut wire, &mut sockets);
                for p in wire.tx.drain(..) {
                    r.send(&port.net, &port.node, p.into());
                }
                let wait = iface.poll_delay(Instant::now(), &sockets).map(|d| Duration::from_micros(d.total_micros())).unwrap_or(Duration::from_millis(50)).min(Duration::from_millis(50));
                tokio::select! {
                    p = port.rx.recv() => match p {
                        Some(p) => wire.rx.push_back(p),
                        None => return,
                    },
                    o = open_rx.recv() => {
                        let Some(o) = o else { return };
                        let mut s = buffers();
                        next_port = if next_port == u16::MAX { 49152 } else { next_port + 1 };
                        if s.connect(iface.context(), (IpAddress::from(o.to.ip()), o.to.port()), next_port).is_ok() {
                            let handle = sockets.add(s);
                            flows.push(Flow { handle, up: VecDeque::new(), from_local: o.from_local, to_local: Some(o.to_local), local_done: false });
                        }
                    }
                    _ = said(&mut flows) => {}
                    _ = tokio::time::sleep(wait) => {}
                }
            }
        });
        Some(Arc::new(Stack { router, net, node, open: open_tx }))
    }

    /// An address on the network by name, from the records.
    pub fn resolve(&self, name: &str) -> Option<IpAddr> {
        let names = self.router.names(&self.net, &self.node);
        let (v4, v6) = names.lookup(name)?;
        v6.first().map(|a| IpAddr::from(*a)).or(v4.first().map(|a| IpAddr::from(*a)))
    }

    /// A connection to `to` on the network: bytes sent go to it, bytes
    /// received came from it; dropping the sender closes our side, and the
    /// receiver ends when the other side has closed. None once the stack ended
    pub async fn open(&self, to: SocketAddr) -> Option<(mpsc::Sender<Vec<u8>>, mpsc::Receiver<Vec<u8>>)> {
        let (up_tx, up_rx) = mpsc::channel(64);
        let (down_tx, down_rx) = mpsc::channel::<Vec<u8>>(64);
        self.open.send(Open { to, from_local: up_rx, to_local: down_tx }).await.ok()?;
        Some((up_tx, down_rx))
    }

    /// One local TCP connection carried to `to` on the network.
    pub async fn carry(&self, local: TcpStream, to: SocketAddr) {
        let Some((up, down)) = self.open(to).await else { return };
        between(local, up, down).await;
    }

    /// Forwards every connection to `listener` to `to` on the network.
    pub async fn forward(self: Arc<Self>, listener: TcpListener, to: SocketAddr) {
        while let Ok((s, _)) = listener.accept().await {
            let me = self.clone();
            tokio::spawn(async move { me.carry(s, to).await });
        }
    }
}

// one local connection's bytes and a flow's, both ways, until both ended
async fn between(mut local: TcpStream, up_tx: mpsc::Sender<Vec<u8>>, mut down_rx: mpsc::Receiver<Vec<u8>>) {
    let (mut lr, mut lw) = local.split();
    let up = async {
        let mut buf = vec![0u8; 16384];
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
async fn said(flows: &mut [Flow]) {
    std::future::poll_fn(|cx| {
        let mut any = false;
        for f in flows.iter_mut().filter(|f| !f.local_done && f.up.len() < 1 << 18) {
            match f.from_local.poll_recv(cx) {
                Poll::Ready(Some(b)) => f.up.extend(b),
                Poll::Ready(None) => f.local_done = true,
                Poll::Pending => continue,
            }
            any = true;
        }
        if any { Poll::Ready(()) } else { Poll::Pending }
    }).await
}

// moves what is ready between one flow's socket and its local side; false
// once both are done
fn pump(sockets: &mut SocketSet<'_>, f: &mut Flow) -> bool {
    let s = sockets.get_mut::<tcp::Socket>(f.handle);
    while !f.local_done && f.up.len() < 1 << 18 {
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

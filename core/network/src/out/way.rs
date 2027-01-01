//! The box's end: a device's packets for the internet come in, and each
//! connection and each datagram's way is opened again from here, by this
//! program itself. So nothing of the device's network reaches the home's: only
//! what `Reach` lets through, by address, after names are resolved.

use super::share::Share;
use crate::packet::{self, Join, Joined, MTU};
use crate::userspace::{between, pump, said, Flow, Rx};
use bytes::Bytes;
use smoltcp::iface::{Config, Interface, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, TxToken};
use smoltcp::socket::tcp;
use smoltcp::time::Instant as Clock;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr, IpListenEndpoint};
use std::collections::{HashMap, HashSet, VecDeque};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;
use tokio::net::{TcpSocket, TcpStream, UdpSocket};
use tokio::sync::mpsc;

/// connections and datagrams' ways of one device at once: one more is
/// refused, and none that runs is cut
pub const MOST: usize = 1024;
const IDLE: Duration = Duration::from_secs(1);
const CONNECT: Duration = Duration::from_secs(20);
/// a datagram's way silent this long is over; a name's answer comes at once
const SILENT: Duration = Duration::from_secs(120);
const NAME_SILENT: Duration = Duration::from_secs(15);
// the other end is taken for gone when nothing sent is acknowledged for so long
const GONE: smoltcp::time::Duration = smoltcp::time::Duration::from_secs(120);

/// Where a connection to an address goes, from this box; None where it may not
pub type Reach = Arc<dyn Fn(SocketAddr) -> Option<SocketAddr> + Send + Sync>;

/// The device's own addresses on the way: nothing from another is carried
#[derive(Clone, Copy, Debug)]
pub struct Ends {
    pub v4: Ipv4Addr,
    pub v6: Ipv6Addr,
}

impl Ends {
    fn has(&self, a: IpAddr) -> bool {
        a == IpAddr::V4(self.v4) || a == IpAddr::V6(self.v6)
    }
}

/// What one connection may hold, by how many there are: the first are fast,
/// and all of them together stay within the program's memory
/// (tests/network/way-out-full.py)
#[derive(Clone, Copy)]
struct Holds {
    window: usize,
    // read from the site at once, and how many of these wait
    piece: usize,
    pieces: usize,
}

impl Holds {
    fn of(open: usize) -> Holds {
        match open {
            0..32 => Holds { window: 256 << 10, piece: 16 << 10, pieces: 8 },
            32..160 => Holds { window: 32 << 10, piece: 8 << 10, pieces: 2 },
            _ => Holds { window: 16 << 10, piece: 4 << 10, pieces: 1 },
        }
    }

    async fn connect(self, to: SocketAddr) -> std::io::Result<TcpStream> {
        let s = if to.is_ipv4() { TcpSocket::new_v4() } else { TcpSocket::new_v6() }?;
        // left to the system, it holds megabytes for one that nobody reads
        s.set_recv_buffer_size(self.window as u32)?;
        s.set_send_buffer_size(self.window as u32)?;
        s.connect(to).await
    }
}

// what goes to the device: only while the line and the queue have room
struct Wire<'a> {
    rx: VecDeque<Bytes>,
    tx: &'a mpsc::Sender<Bytes>,
    share: &'a Share,
}

struct Tx<'a>(&'a mpsc::Sender<Bytes>, &'a Share);

impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = vec![0u8; len];
        let r = f(&mut b);
        self.1.spend(len);
        let _ = self.0.try_send(b.into());
        r
    }
}

impl Device for Wire<'_> {
    type RxToken<'b> = Rx where Self: 'b;
    type TxToken<'b> = Tx<'b> where Self: 'b;

    fn receive(&mut self, _: Clock) -> Option<(Rx, Tx<'_>)> {
        let p = self.rx.pop_front()?;
        Some((Rx(p), Tx(self.tx, self.share)))
    }

    fn transmit(&mut self, _: Clock) -> Option<Tx<'_>> {
        (self.tx.capacity() > 0 && self.share.spend(0)).then_some(Tx(self.tx, self.share))
    }

    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ip;
        c.max_transmission_unit = MTU;
        c
    }
}

/// A TCP packet's ports, and whether it opens a connection
fn tcp_of(p: &[u8]) -> Option<(u16, u16, bool)> {
    let at = match p[0] >> 4 {
        4 if p[9] == 6 && !packet::is_piece(p) => (p[0] & 15) as usize * 4,
        6 if p[6] == 6 => 40,
        _ => return None,
    };
    let h = p.get(at..at + 20)?;
    let two = |i: usize| u16::from_be_bytes([h[i], h[i + 1]]);
    Some((two(0), two(2), h[13] & 0x12 == 0x02))
}

type Ports = (SocketAddr, SocketAddr);

/// Carries one device's packets until `rx` ends. Never waits for `tx`: what
/// finds no room there is sent later, or lost if it is a datagram. `most`
/// (`MOST`) connections and ways of datagrams at once
pub async fn carry(ends: Ends, mut rx: mpsc::Receiver<Bytes>, tx: mpsc::Sender<Bytes>, share: Arc<Share>, reach: Reach, most: usize) {
    let begun = |w: &mut Wire| {
        let mut i = Interface::new(Config::new(HardwareAddress::Ip), w, Clock::now());
        // an address of its own by which it takes those of the whole internet
        let (v4, v6) = (Ipv4Addr::new(192, 0, 0, 8), Ipv6Addr::new(0x100, 0, 0, 0, 0, 0, 0, 8));
        i.update_ip_addrs(|a| {
            let _ = a.push(IpCidr::new(IpAddress::from(v4), 32));
            let _ = a.push(IpCidr::new(IpAddress::from(v6), 128));
        });
        i.set_any_ip(true);
        let _ = i.routes_mut().add_default_ipv4_route(v4);
        let _ = i.routes_mut().add_default_ipv6_route(v6);
        i
    };
    let mut wire = Wire { rx: VecDeque::new(), tx: &tx, share: &share };
    let mut iface = begun(&mut wire);
    let mut sockets = SocketSet::new(vec![]);
    let mut flows: Vec<Flow> = vec![];
    let mut opening: HashSet<Ports> = HashSet::new();
    let (opened, mut open) = mpsc::channel::<(Ports, Bytes, Option<std::io::Result<(TcpStream, Holds)>>)>(most);
    let mut ways: HashMap<Ports, mpsc::Sender<Vec<u8>>> = HashMap::new();
    // one for each connection, whichever it is
    let mut held_ways = vec![];
    let mut join = Join::default();
    let mut tasks = tokio::task::JoinSet::new();
    loop {
        iface.poll(Clock::now(), &mut wire, &mut sockets);
        let mut held = false;
        flows.retain_mut(|f| {
            pump(&mut sockets, f, |n| {
                let may = share.spend(n);
                if may {
                    share.through(n);
                }
                held |= !may;
                may
            })
        });
        held_ways.truncate(flows.len() + opening.len());
        iface.poll(Clock::now(), &mut wire, &mut sockets);
        let mut wait = iface.poll_delay(Clock::now(), &sockets).map(|d| Duration::from_micros(d.total_micros())).unwrap_or(IDLE).min(if flows.is_empty() { IDLE } else { Duration::from_millis(50) });
        if held || wait.is_zero() {
            // it has something to send, and may not yet
            wait = share.wait();
        }
        let first = tokio::select! {
            p = rx.recv() => match p {
                Some(p) => Some(p),
                None => return,
            },
            Some((k, syn, got)) = open.recv() => {
                opening.remove(&k);
                match got {
                    // no answer: the device asks again, and gives up itself
                    None => {}
                    Some(got) => {
                        if let Ok((s, holds)) = got {
                            let w = holds.window;
                            let mut t = tcp::Socket::new(tcp::SocketBuffer::new(vec![0; w]), tcp::SocketBuffer::new(vec![0; w]));
                            t.set_timeout(Some(GONE));
                            t.set_nagle_enabled(false);
                            if t.listen(IpListenEndpoint { addr: Some(k.1.ip().into()), port: k.1.port() }).is_ok() {
                                let _ = s.set_nodelay(true);
                                let (up, from_local) = mpsc::channel(holds.pieces);
                                let (to_local, down) = mpsc::channel::<Vec<u8>>(1);
                                tasks.spawn(between(s, holds.piece, up, down));
                                flows.push(Flow { handle: sockets.add(t), up: VecDeque::new(), from_local, to_local: Some(to_local), local_done: false, most: holds.piece });
                            }
                        }
                        // the packet that asked, once somebody listens; with
                        // nobody, it is told that the site refused
                        wire.rx.push_back(syn);
                        iface.poll(Clock::now(), &mut wire, &mut sockets);
                    }
                }
                None
            }
            _ = said(&mut flows, &mut []) => None,
            _ = tokio::time::sleep(wait) => None,
            Some(_) = tasks.join_next(), if !tasks.is_empty() => None,
        };
        let more = std::iter::from_fn(|| rx.try_recv().ok()).take(63);
        for p in first.into_iter().chain(more).collect::<Vec<_>>() {
            let p = match join.take(&p) {
                Joined::Whole => p,
                Joined::Now(p) => p.into(),
                Joined::Kept => continue,
            };
            let Some((from, to)) = packet::addrs(&p) else { continue };
            if p.len() > MTU + 200 || !ends.has(from) || from.is_ipv4() != to.is_ipv4() {
                continue;
            }
            // those that are over are no longer there
            if flows.len() + opening.len() + ways.len() >= most {
                ways.retain(|_, w| !w.is_closed());
            }
            if let Some((sport, dport, opens)) = tcp_of(&p) {
                let k = (SocketAddr::new(from, sport), SocketAddr::new(to, dport));
                let known = opens && sockets.iter().any(|(_, s)| {
                    let smoltcp::socket::Socket::Tcp(s) = s else { return false };
                    s.remote_endpoint() == Some((k.0.ip(), k.0.port()).into()) && s.local_endpoint() == Some((k.1.ip(), k.1.port()).into())
                });
                if !opens || known {
                    wire.rx.push_back(p);
                    continue;
                }
                if opening.contains(&k) {
                    continue;
                }
                let open = flows.len() + opening.len();
                let way = if open + ways.len() < most { share.ways.clone().try_acquire_owned().ok() } else { None };
                let (Some(at), Some(way)) = (reach(k.1), way) else {
                    // refused at once, by a stack nobody listens in
                    let _ = opened.try_send((k, p, Some(Err(std::io::ErrorKind::PermissionDenied.into()))));
                    continue;
                };
                opening.insert(k);
                held_ways.push(way);
                let (holds, opened) = (Holds::of(open), opened.clone());
                tasks.spawn(async move {
                    let got = tokio::time::timeout(CONNECT, holds.connect(at)).await.ok().map(|s| Ok((s?, holds)));
                    let _ = opened.send((k, p, got)).await;
                });
            } else if let Some((sport, dport, b)) = packet::udp(&p) {
                let k = (SocketAddr::new(from, sport), SocketAddr::new(to, dport));
                if let Some(w) = ways.get(&k) {
                    if !matches!(w.try_send(b.to_vec()), Err(mpsc::error::TrySendError::Closed(_))) {
                        continue;
                    }
                    ways.remove(&k);
                }
                let Some(at) = reach(k.1) else { continue };
                if flows.len() + opening.len() + ways.len() >= most {
                    continue;
                }
                let Ok(one) = share.ways.clone().try_acquire_owned() else { continue };
                let (w, device) = mpsc::channel(32);
                let _ = w.try_send(b.to_vec());
                ways.insert(k, w);
                let (tx, share) = (tx.clone(), share.clone());
                tasks.spawn(async move {
                    let _one = one;
                    let _ = datagrams(k, at, device, tx, share).await;
                });
            }
        }
    }
}

// one way of datagrams, from one port of the device to one address
async fn datagrams(k: Ports, at: SocketAddr, mut device: mpsc::Receiver<Vec<u8>>, tx: mpsc::Sender<Bytes>, share: Arc<Share>) -> std::io::Result<()> {
    let any: IpAddr = if at.is_ipv4() { Ipv4Addr::UNSPECIFIED.into() } else { Ipv6Addr::UNSPECIFIED.into() };
    let s = UdpSocket::bind((any, 0)).await?;
    // so it hears that address alone
    s.connect(at).await?;
    let silent = if k.1.port() == 53 { NAME_SILENT } else { SILENT };
    // one longer than any that is carried
    let mut b = [0u8; packet::UDP_MOST + 1];
    let mut id = 0u32;
    let most = MTU - if k.0.is_ipv6() { 48 } else { 28 };
    loop {
        tokio::select! {
            d = device.recv() => {
                let Some(d) = d else { return Ok(()) };
                if share.turn(d.len() + 28).await && s.send(&d).await.is_ok() {
                    share.through(d.len() + 28);
                }
            }
            n = s.recv(&mut b) => {
                // refused there: the next may not be
                let Ok(n) = n else { continue };
                if n > packet::UDP_MOST || !share.turn(n + 48).await {
                    continue;
                }
                let Some(p) = packet::make_udp(k.1.ip(), k.1.port(), k.0.ip(), k.0.port(), &b[..n]) else { continue };
                let all = if n <= most { vec![p] } else { id = id.wrapping_add(1); packet::split(p, id) };
                for p in all {
                    let _ = tx.try_send(p.into());
                }
            }
            _ = tokio::time::sleep(silent) => return Ok(()),
        }
    }
}

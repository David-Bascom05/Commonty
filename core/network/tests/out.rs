// A box as its owner's device's way out: the device's side is a small TCP/IP
// stack here, the internet is this machine's own loopback, by the test's Reach.

use bytes::Bytes;
use commonty_network::out::share::Share;
use commonty_network::out::way::{carry, Ends, Reach};
use commonty_network::packet::{self, Join, Joined, MTU};
use smoltcp::iface::{Config, Interface, SocketSet};
use smoltcp::phy::{Device, DeviceCapabilities, Medium, RxToken, TxToken};
use smoltcp::socket::tcp;
use smoltcp::time::Instant as Clock;
use smoltcp::wire::{HardwareAddress, IpAddress, IpCidr};
use std::collections::VecDeque;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, UdpSocket};
use tokio::sync::mpsc;

const ENDS: Ends = Ends { v4: Ipv4Addr::new(100, 99, 1, 2), v6: Ipv6Addr::new(0xfd5a, 1, 1, 0, 0, 0, 0, 2) };
const SITE: Ipv4Addr = Ipv4Addr::new(93, 184, 215, 14);
const SITE6: Ipv6Addr = Ipv6Addr::new(0x2606, 0x2800, 0, 0, 0, 0, 0, 1);

struct Phone {
    to: mpsc::Sender<Bytes>,
    from: mpsc::Receiver<Bytes>,
}

struct Wire {
    rx: VecDeque<Bytes>,
    tx: Vec<Bytes>,
}
struct Rx(Bytes);
struct Tx<'a>(&'a mut Vec<Bytes>);
impl RxToken for Rx {
    fn consume<R, F: FnOnce(&[u8]) -> R>(self, f: F) -> R {
        f(&self.0)
    }
}
impl TxToken for Tx<'_> {
    fn consume<R, F: FnOnce(&mut [u8]) -> R>(self, len: usize, f: F) -> R {
        let mut b = vec![0; len];
        let r = f(&mut b);
        self.0.push(b.into());
        r
    }
}
impl Device for Wire {
    type RxToken<'a> = Rx;
    type TxToken<'a> = Tx<'a>;
    fn receive(&mut self, _: Clock) -> Option<(Rx, Tx<'_>)> {
        Some((Rx(self.rx.pop_front()?), Tx(&mut self.tx)))
    }
    fn transmit(&mut self, _: Clock) -> Option<Tx<'_>> {
        Some(Tx(&mut self.tx))
    }
    fn capabilities(&self) -> DeviceCapabilities {
        let mut c = DeviceCapabilities::default();
        c.medium = Medium::Ip;
        c.max_transmission_unit = MTU;
        c
    }
}

/// What the box asked to reach, and the way there
type Asked = Arc<Mutex<Vec<SocketAddr>>>;

fn way_out(most: usize, to: impl Fn(SocketAddr) -> Option<SocketAddr> + Send + Sync + 'static) -> (Phone, Asked) {
    sharing(Arc::new(Share::default()), most, to)
}

fn sharing(share: Arc<Share>, most: usize, to: impl Fn(SocketAddr) -> Option<SocketAddr> + Send + Sync + 'static) -> (Phone, Asked) {
    let asked = Asked::default();
    let a = asked.clone();
    let reach: Reach = Arc::new(move |at| {
        a.lock().unwrap().push(at);
        to(at)
    });
    let ((to, rx), (tx, from)) = (mpsc::channel(512), mpsc::channel(512));
    tokio::spawn(carry(ENDS, rx, tx, share, reach, most));
    (Phone { to, from }, asked)
}

impl Phone {
    // says `say` to `at` over TCP and hears until the other side is done;
    // None when it was refused
    async fn says(&mut self, at: SocketAddr, say: &[u8]) -> Option<Vec<u8>> {
        let mut wire = Wire { rx: VecDeque::new(), tx: vec![] };
        let mut i = Interface::new(Config::new(HardwareAddress::Ip), &mut wire, Clock::now());
        i.update_ip_addrs(|a| {
            a.push(IpCidr::new(IpAddress::from(ENDS.v4), 0)).unwrap();
            a.push(IpCidr::new(IpAddress::from(ENDS.v6), 0)).unwrap();
        });
        let mut sockets = SocketSet::new(vec![]);
        let buffer = || tcp::SocketBuffer::new(vec![0; 1 << 17]);
        let h = sockets.add(tcp::Socket::new(buffer(), buffer()));
        sockets.get_mut::<tcp::Socket>(h).connect(i.context(), (IpAddress::from(at.ip()), at.port()), 50000).unwrap();
        let (mut said, mut heard, mut up) = (0, vec![], false);
        let until = tokio::time::Instant::now() + Duration::from_secs(20);
        loop {
            assert!(tokio::time::Instant::now() < until, "{} of {} said, {} heard", said, say.len(), heard.len());
            i.poll(Clock::now(), &mut wire, &mut sockets);
            let s = sockets.get_mut::<tcp::Socket>(h);
            up |= s.may_send();
            if s.can_send() && said < say.len() {
                said += s.send_slice(&say[said..]).unwrap();
                if said == say.len() {
                    s.close();
                }
            }
            while s.can_recv() {
                s.recv(|b| (b.len(), heard.extend_from_slice(b))).unwrap();
            }
            if !s.is_open() || (up && said == say.len() && !s.may_recv()) {
                i.poll(Clock::now(), &mut wire, &mut sockets);
                for p in wire.tx.drain(..) {
                    self.to.send(p).await.unwrap();
                }
                return up.then_some(heard);
            }
            i.poll(Clock::now(), &mut wire, &mut sockets);
            for p in wire.tx.drain(..) {
                self.to.send(p).await.unwrap();
            }
            if let Ok(Some(p)) = tokio::time::timeout(Duration::from_millis(5), self.from.recv()).await {
                wire.rx.push_back(p);
                while let Ok(p) = self.from.try_recv() {
                    wire.rx.push_back(p);
                }
            }
        }
    }

    async fn datagram(&mut self, from: IpAddr, at: SocketAddr, b: &[u8]) {
        let p = packet::make_udp(from, 40000, at.ip(), at.port(), b).unwrap();
        for p in packet::split(p, 7) {
            self.to.send(p.into()).await.unwrap();
        }
    }

    async fn hears(&mut self, for_ms: u64) -> Option<Vec<u8>> {
        let mut join = Join::default();
        loop {
            let p = tokio::time::timeout(Duration::from_millis(for_ms), self.from.recv()).await.ok()??;
            let whole = match join.take(&p) {
                Joined::Whole => p.to_vec(),
                Joined::Now(p) => p,
                Joined::Kept => continue,
            };
            return Some(packet::udp(&whole).unwrap().2.to_vec());
        }
    }
}

// a site that says back all it heard, once the other side is done
async fn echo() -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = l.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = l.accept().await {
            tokio::spawn(async move {
                let mut b = vec![];
                s.read_to_end(&mut b).await.unwrap();
                s.write_all(&b).await.unwrap();
            });
        }
    });
    at
}

#[tokio::test(flavor = "multi_thread")]
async fn a_device_reaches_a_site_by_either_address_and_all_of_it_comes() {
    let site = echo().await;
    let (mut phone, asked) = way_out(8, move |_| Some(site));
    let say: Vec<u8> = (0..700_000u32).map(|i| (i % 251) as u8).collect();
    for at in [SocketAddr::new(SITE.into(), 443), SocketAddr::new(SITE6.into(), 443)] {
        assert_eq!(phone.says(at, &say).await.unwrap(), say, "{at}");
        assert_eq!(asked.lock().unwrap().pop(), Some(at), "by the address the device named");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn what_may_not_be_reached_is_refused_at_once_and_so_is_a_site_that_refuses() {
    let site = echo().await;
    let (mut phone, _) = way_out(8, move |a| match a.port() {
        443 => Some(site),
        // nobody listens there
        444 => Some("127.0.0.1:1".parse().unwrap()),
        _ => None,
    });
    let began = std::time::Instant::now();
    for port in [25, 444] {
        assert_eq!(phone.says(SocketAddr::new(SITE.into(), port), b"hello").await, None, "{port}");
    }
    assert!(began.elapsed() < Duration::from_secs(5));
    assert_eq!(phone.says(SocketAddr::new(SITE.into(), 443), b"hello").await.unwrap(), b"hello");
}

#[tokio::test(flavor = "multi_thread")]
async fn datagrams_go_and_come_back_whole_and_only_the_devices_own() {
    let site = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let to = site.local_addr().unwrap();
    tokio::spawn(async move {
        let mut b = vec![0; 2000];
        while let Ok((n, from)) = site.recv_from(&mut b).await {
            site.send_to(&b[..n], from).await.unwrap();
        }
    });
    let (mut phone, asked) = way_out(8, move |a| (a.port() == 443).then_some(to));
    let at = SocketAddr::new(SITE.into(), 443);
    for n in [1, 1200, packet::UDP_MOST] {
        let b = vec![n as u8; n];
        phone.datagram(ENDS.v4.into(), at, &b).await;
        assert_eq!(phone.hears(5000).await.unwrap(), b, "{n}");
    }
    asked.lock().unwrap().clear();
    // another's address, and a port that may not be reached
    phone.datagram(Ipv4Addr::new(100, 99, 1, 3).into(), at, b"x").await;
    assert_eq!((phone.hears(300).await, asked.lock().unwrap().len()), (None, 0));
    phone.datagram(ENDS.v4.into(), SocketAddr::new(SITE.into(), 25), b"x").await;
    assert_eq!(phone.hears(300).await, None);
}

#[tokio::test(flavor = "multi_thread")]
async fn one_more_than_the_most_is_refused_and_those_that_run_go_on() {
    let site = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let to = site.local_addr().unwrap();
    let web = echo().await;
    let (mut phone, _) = way_out(4, move |a| Some(if a.port() == 443 { web } else { to }));
    let mut from = vec![];
    let mut b = [0; 10];
    for port in 1000..1004 {
        phone.datagram(ENDS.v4.into(), SocketAddr::new(SITE.into(), port), b"in").await;
        from.push(site.recv_from(&mut b).await.unwrap().1);
    }
    assert_eq!(phone.says(SocketAddr::new(SITE.into(), 443), b"hello").await, None, "a fifth");
    for f in from {
        site.send_to(b"on", f).await.unwrap();
        assert_eq!(phone.hears(5000).await.unwrap(), b"on");
    }
}

// the program's memory is every device's: what one no longer uses is the others'
#[tokio::test(flavor = "multi_thread")]
async fn all_devices_together_have_only_so_many() {
    let web = echo().await;
    let site = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let at = site.local_addr().unwrap();
    let share = Arc::new(Share::of(2));
    let to = move |a: SocketAddr| Some(if a.port() == 443 { web } else { at });
    let ((mut one, _), (mut two, _)) = (sharing(share.clone(), 8, to), sharing(share, 8, to));
    for port in [1000, 1001] {
        one.datagram(ENDS.v4.into(), SocketAddr::new(SITE.into(), port), b"in").await;
        site.recv_from(&mut [0; 10]).await.unwrap();
    }
    let web = SocketAddr::new(SITE.into(), 443);
    assert_eq!(two.says(web, b"hello").await, None, "a third");
    drop(one);
    for _ in 0..50 {
        if two.says(web, b"hello").await.as_deref() == Some(b"hello") {
            return;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("the first one's stay taken");
}

// names asked before leave room for a connection
#[tokio::test(flavor = "multi_thread")]
async fn a_way_of_datagrams_that_is_over_takes_no_connections_place() {
    let web = echo().await;
    // one over at once: nobody may send there
    let (mut phone, _) = way_out(1, move |a| Some(if a.port() == 443 { web } else { "255.255.255.255:9".parse().unwrap() }));
    phone.datagram(ENDS.v4.into(), SocketAddr::new(SITE.into(), 1000), b"in").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(phone.says(SocketAddr::new(SITE.into(), 443), b"hello").await.unwrap(), b"hello");
}

// a packet of any kind, whole or cut, ends nothing
#[tokio::test(flavor = "multi_thread")]
async fn what_is_no_packet_is_passed_over() {
    let site = echo().await;
    let (mut phone, _) = way_out(8, move |_| Some(site));
    let v4 = packet::make_udp(ENDS.v4.into(), 1, SITE.into(), 2, b"hello").unwrap();
    let v6 = packet::make_udp(ENDS.v6.into(), 1, SITE6.into(), 2, b"hello").unwrap();
    for p in [v4, v6] {
        for n in 0..p.len() {
            for proto in [6, 17, 1, 58, 44] {
                let mut q = p[..n].to_vec();
                let at = if p[0] >> 4 == 4 { 9 } else { 6 };
                if n > at {
                    q[at] = proto;
                }
                phone.to.send(q.into()).await.unwrap();
            }
        }
    }
    assert_eq!(phone.says(SocketAddr::new(SITE.into(), 443), b"hello").await.unwrap(), b"hello");
}

// The two ends of a device's whole traffic through a box, to measure what our
// network code carries (tests/network/way-out-speed.py):
//   privnet way stack <bind> <site>       the box: each connection opened by itself
//   privnet way kernel <bind> <tun>       the box: an interface, for its system
//   privnet way out <bind> <site>         the box: as the way out does it, with its limit
//   privnet way device <bind> <box> <tun> [out]
//   privnet way home <bind> <name server> a box that carries a device as Commonty does, to anywhere
//   privnet way close <uid>                as root: that user's traffic nowhere but there (tests/network/way-out-device.py)
//   privnet way through <bind> <box>       that device's own part; "off" on its input ends it
//   privnet way signin [<home>]            as that person, with a password on its input: what goes past it for one window
//   privnet way far <ms> <netns> <tun> <netns> <tun>   a line this long, between two interfaces
// IPv4 alone, so that it runs on a kernel without IPv6.
// The box's own names and rules are left out: only how fast it goes is asked.
use super::{public, seed_key};
use commonty_network::addr::NetId;
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::out::share::Share;
use commonty_network::out::way::{self, Ends};
use commonty_network::out::link;
use commonty_network::userspace::{Local, Stack};
use commonty_network::{tun, NetTrust, Router};
use commonty_transport::iroh::{Config, IrohTransport};
use commonty_transport::{Conn, NodeAddr, NodeKey, Transport};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::io::{Read, Write};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const PORTS: [u16; 2] = [5201, 5202];

pub async fn run(args: &[String]) {
    let (what, bind): (&str, SocketAddr) = (&args[0], args[1].parse().unwrap());
    let key = |k: &str| NodeKey(public(&seed_key(k)));
    let node = |name: &str, k: &str| Entry { name: name.into(), owner: "alice".into(), carrier: key(k), device: None, role: Role::Full, hosted: false };
    let net = Network::new(NetId::of("member", &[10; 32]), Kind::Member, "alice", vec![node("home", "2"), node("laptop", "1")]);
    let (me, seed) = if what == "device" { ("laptop.alice", "1") } else { ("home.alice", "2") };
    let trust = NetTrust::new();
    let mut c = Config::new(seed_key(seed).to_bytes(), trust.clone());
    let out = what == "out" || args.last().is_some_and(|a| a == "out");
    let args = &args[..args.len() - (what == "device" && out) as usize];
    c.alpns = vec![if out { link::ALPN } else { commonty_network::ALPN }.to_vec()];
    c.bind = vec![bind];
    let t = IrohTransport::bind(c).await.unwrap();
    let router = Router::new(t.clone());
    trust.set(&router);
    router.set(vec![net.clone()]);
    if !out {
        tokio::spawn(router.clone().serve());
    }
    super::log_refused(router.clone());
    let port = router.attach(&net.id, me).unwrap();
    let v4 = net.nodes.iter().find(|n| n.key() == me).unwrap().v4.unwrap();
    println!("{v4}");
    let laptop = net.nodes.iter().find(|n| n.name == "laptop").unwrap();
    if what == "out" {
        let share = Arc::new(Share::default());
        let (site, ends) = (args[2].parse::<IpAddr>().unwrap(), Ends { v4: laptop.v4.unwrap(), v6: laptop.v6 });
        let home = net.nodes.iter().find(|n| n.key() == me).unwrap().v4.unwrap();
        let s = share.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                eprintln!("{}", s.says());
            }
        });
        while let Some(conn) = t.accept().await {
            let (from_device, rx) = mpsc::channel(link::QUEUE);
            let (tx, to_device) = mpsc::channel(link::QUEUE);
            tokio::spawn(link::tell(conn.clone(), share.clone(), 1));
            tokio::spawn(link::carry(conn, to_device, from_device));
            // the box's own address stands for the site's
            tokio::spawn(way::carry(ends, rx, tx, share.clone(), Arc::new(move |a: SocketAddr| (a.ip() == home).then_some(SocketAddr::new(site, a.port()))), way::MOST));
        }
        return;
    }
    if what == "stack" {
        let site: IpAddr = args[2].parse().unwrap();
        let dial = Arc::new(move |p| {
            Box::pin(async move { tokio::net::TcpStream::connect((site, p)).await.ok().map(|s| Box::new(s) as Box<dyn Local>) }) as futures_util::future::BoxFuture<'static, _>
        });
        let _stack = Stack::serve(router, port, PORTS.to_vec(), dial).unwrap();
        return std::future::pending().await;
    }
    if what == "device" {
        let at = NodeAddr { direct: vec![args[2].parse().unwrap()], ..NodeAddr::new(key("2")) };
        router.set_hints(HashMap::from([(key("2"), at)]));
    }
    let name = args.last().unwrap();
    let fd = tun::open(name).unwrap();
    for a in [format!("link set {name} mtu {} up", commonty_network::packet::MTU), format!("addr add {v4}/16 dev {name}")] {
        assert!(std::process::Command::new("ip").args(a.split(' ')).status().unwrap().success(), "{a}");
    }
    if out {
        let at = NodeAddr { direct: vec![args[2].parse().unwrap()], ..NodeAddr::new(key("2")) };
        return whole(t.dial(&at, link::ALPN).await.unwrap(), fd).await;
    }
    tun::run(router, port, fd).await.unwrap();
}

// an interface's packets, all of them, on the way out's connection
async fn whole(conn: Conn, fd: std::os::fd::OwnedFd) {
    use tokio::io::unix::AsyncFd;
    // SAFETY: the descriptor is this one's alone
    let fd = Arc::new(unsafe { AsyncFd::register(std::fs::File::from(fd)) }.unwrap());
    let (out, rx) = mpsc::channel(link::QUEUE);
    let (tx, mut back) = mpsc::channel::<bytes::Bytes>(link::QUEUE);
    let w = fd.clone();
    tokio::spawn(async move {
        while let Some(p) = back.recv().await {
            let _ = w.async_io(tokio::io::Interest::WRITABLE, |f| (&*f).write(&p)).await;
        }
    });
    tokio::spawn(link::carry(conn, rx, tx));
    let mut b = [0; 2000];
    loop {
        let n = fd.async_io(tokio::io::Interest::READABLE, |f| (&*f).read(&mut b)).await.unwrap();
        let _ = out.send(b[..n].to_vec().into()).await;
    }
}

/// The box of `through`
pub async fn home(args: &[String]) {
    let names: SocketAddr = args[1].parse().unwrap();
    let t = node("2", &args[0]).await;
    println!("there");
    while let Some(conn) = t.accept().await {
        let (from_device, rx) = mpsc::channel(link::QUEUE);
        let (tx, to_device) = mpsc::channel(link::QUEUE);
        tokio::spawn(link::carry(conn, to_device, from_device));
        let reach = Arc::new(move |a: SocketAddr| Some(if commonty_network::out::NAMES.contains(&a.ip()) { names } else { a }));
        tokio::spawn(way::carry(commonty_network::out::DEVICE, rx, tx, Arc::new(Share::default()), reach, way::MOST));
    }
}

struct Known(NodeKey);

impl commonty_transport::Trust for Known {
    fn check<'a>(&'a self, key: &'a NodeKey) -> futures_util::future::BoxFuture<'a, Option<commonty_transport::Peer>> {
        let p = (*key == self.0).then(|| commonty_transport::Peer { kind: commonty_transport::Kind::Device, name: "it".into(), owner: String::new() });
        Box::pin(async move { p })
    }
}

async fn node(seed: &str, bind: &str) -> Arc<IrohTransport> {
    let other = if seed == "2" { "1" } else { "2" };
    let mut c = Config::new(seed_key(seed).to_bytes(), Arc::new(Known(NodeKey(public(&seed_key(other))))));
    c.alpns = vec![link::ALPN.to_vec()];
    c.bind = vec![bind.parse().unwrap()];
    IrohTransport::bind(c).await.unwrap()
}

/// The device, as the person's own program with no rights
pub async fn through(args: &[String]) {
    use commonty_network::out::{closed, device};
    let t = node("1", &args[0]).await;
    // SAFETY: asks who runs this, no pointers
    let fd = closed::open(unsafe { libc::getuid() }).unwrap();
    let last = fd.try_clone().unwrap();
    let at = NodeAddr { direct: vec![args[1].parse().unwrap()], ..NodeAddr::new(NodeKey(public(&seed_key("2")))) };
    let (tell, mut is) = tokio::sync::watch::channel(device::Is::Trying);
    let carried = tokio::spawn(device::carry(t, tokio::sync::watch::channel(at).1, fd, tell));
    let off = tokio::task::spawn_blocking(|| std::io::stdin().read_line(&mut String::new()).is_ok_and(|n| n > 0));
    let says = async {
        loop {
            println!("{:?}", *is.borrow_and_update());
            if is.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        off = off => if off.unwrap() {
            carried.abort();
            closed::open_again(last).unwrap();
            println!("off");
            std::process::exit(0);
        } else {
            std::future::pending::<()>().await
        },
        _ = says => {}
    }
}

/// What passes the sign-in window's traffic on, until its input ends; the
/// password is the first word there
pub async fn signin(homes: &[String]) {
    use commonty_network::out::signin;
    let mut word = String::new();
    std::io::stdin().read_line(&mut word).unwrap();
    std::thread::spawn(|| {
        let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
        std::process::exit(0);
    });
    let l = tokio::net::TcpListener::bind("127.0.0.1:7480").await.unwrap();
    println!("there");
    println!("{}", signin::serve(l, word.trim(), homes.iter().map(|h| signin::net(h).unwrap()).collect(), signin::clock).await);
}

/// Each packet that comes out of one interface goes into the other `ms` later
pub fn far(args: &[String]) {
    use std::os::fd::AsRawFd;
    let late = Duration::from_millis(args[0].parse().unwrap());
    let open = |ns: &str, name: &str| {
        let f = std::fs::File::open(format!("/run/netns/{ns}")).unwrap();
        // SAFETY: an open file; this thread alone moves
        assert_eq!(unsafe { libc::setns(f.as_raw_fd(), libc::CLONE_NEWNET) }, 0);
        let fd = tun::open(name).unwrap();
        // SAFETY: an open descriptor: it waits for a packet, as a plain file does
        unsafe { libc::fcntl(fd.as_raw_fd(), libc::F_SETFL, 0) };
        Arc::new(std::fs::File::from(fd))
    };
    let (a, b) = (open(&args[1], &args[2]), open(&args[3], &args[4]));
    println!("there");
    let way = |from: Arc<std::fs::File>, to: Arc<std::fs::File>| {
        let (tx, rx) = std::sync::mpsc::channel::<(Instant, Vec<u8>)>();
        std::thread::spawn(move || {
            for (at, p) in rx {
                std::thread::sleep(at.saturating_duration_since(Instant::now()));
                let _ = (&*to).write(&p);
            }
        });
        std::thread::spawn(move || {
            let mut b = [0; 2000];
            loop {
                match (&*from).read(&mut b) {
                    Ok(n) => drop(tx.send((Instant::now() + late, b[..n].to_vec()))),
                    // not up yet
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        })
    };
    let (x, y) = (way(a.clone(), b.clone()), way(b, a));
    drop((x.join(), y.join()));
}

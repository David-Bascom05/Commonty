//! A network carried for every program of a real Windows: with the driver,
//! as administrator, on a machine there to be changed (COMMONTY_ADAPTER_REAL=1)
#![cfg(windows)]
use commonty_adapter::ask::{join, Why};
use commonty_adapter::pipe::{connect, me, NAME, SYSTEM};
use commonty_adapter::{carry, Plan};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs, UdpSocket};
use std::process::Command;
use std::time::{Duration, Instant};
use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
use tokio::sync::mpsc;

mod people;
use people::{administrator, block_on, Somebody, Token, LOW};

const DENIED: i32 = 5;
const ME: &str = "fd5a:1111:2222::abc";
const PEER: &str = "fd5a:1111:2222::9";
const ME4: Ipv4Addr = Ipv4Addr::new(100, 99, 1, 2);
const PEER4: Ipv4Addr = Ipv4Addr::new(100, 99, 7, 7);

fn program(args: &[&str]) {
    assert!(Command::new(env!("CARGO_BIN_EXE_commonty-network-setup")).args(args).status().unwrap().success(), "{args:?}");
}

fn shell(what: &str) -> String {
    let o = Command::new("powershell").args(["-NoProfile", "-Command", what]).output().unwrap();
    String::from_utf8_lossy(&o.stdout).trim().to_string()
}

fn sum(mut n: u32, b: &[u8]) -> u32 {
    for c in b.chunks(2) {
        n += u32::from(c[0]) << 8 | u32::from(*c.get(1).unwrap_or(&0));
    }
    n
}

fn fold(mut n: u32) -> [u8; 2] {
    while n > 0xffff {
        n = (n & 0xffff) + (n >> 16);
    }
    (!(n as u16)).to_be_bytes()
}

// the network's far side, by hand: what comes by UDP goes back to its sender,
// and a question for names is answered with the peer's address
fn answer(p: &[u8]) -> Option<Vec<u8>> {
    let six = p[0] >> 4 == 6;
    let (at, proto) = if six { (40, p[6]) } else { (20, p[9]) };
    if proto != 17 {
        return None;
    }
    let (addrs, wide) = if six { (8, 16) } else { (12, 4) };
    let (src, dst) = (p[addrs..addrs + wide].to_vec(), p[addrs + wide..addrs + 2 * wide].to_vec());
    let (sport, dport, mut data) = (p[at..at + 2].to_vec(), p[at + 2..at + 4].to_vec(), p[at + 8..].to_vec());
    if dport == [0, 53] {
        let v6 = data[data.len().min(12)..].windows(4).any(|w| w == [0, 28, 0, 1]);
        // the question as it was, no more after it, and one answer to AAAA
        let mut end = 12;
        while data[end] != 0 {
            end += data[end] as usize + 1;
        }
        data.truncate(end + 5);
        data[2..12].copy_from_slice(&[0x85, 0x80, 0, 1, 0, v6 as u8, 0, 0, 0, 0]);
        if v6 {
            data.extend([0xc0, 12, 0, 28, 0, 1, 0, 0, 0, 5, 0, 16]);
            data.extend(PEER.parse::<Ipv6Addr>().unwrap().octets());
        }
    }
    let mut u = [dport, sport, ((8 + data.len()) as u16).to_be_bytes().to_vec(), vec![0, 0], data].concat();
    let c = fold(sum(17 + u.len() as u32, &[src.clone(), dst.clone(), u.clone()].concat()));
    u[6..8].copy_from_slice(&c);
    let mut h = if six {
        [vec![0x60, 0, 0, 0], (u.len() as u16).to_be_bytes().to_vec(), vec![17, 64]].concat()
    } else {
        [vec![0x45, 0], ((20 + u.len()) as u16).to_be_bytes().to_vec(), vec![0, 0, 0, 0, 64, 17, 0, 0]].concat()
    };
    h.extend(&dst);
    h.extend(&src);
    if !six {
        let c = fold(sum(0, &h));
        h[10..12].copy_from_slice(&c);
    }
    Some([h, u].concat())
}

// what any program does: a datagram there, and the answer
fn echoed(from: &str, to: IpAddr, long: usize) -> bool {
    let s = UdpSocket::bind((from, 0)).unwrap();
    s.set_read_timeout(Some(Duration::from_millis(500))).unwrap();
    let mut b = vec![0; 2000];
    (0..20).any(|_| s.send_to(&vec![5; long], (to, 9999)).is_ok() && s.recv_from(&mut b).is_ok_and(|(n, a)| n == long && a.ip() == to))
}

fn until(what: &str, f: impl Fn() -> bool) {
    let began = Instant::now();
    while !f() {
        assert!(began.elapsed() < Duration::from_secs(20), "{what}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn real() -> bool {
    let is = std::env::var_os("COMMONTY_ADAPTER_REAL").is_some_and(|v| v == "1");
    if !is {
        eprintln!("skipped: COMMONTY_ADAPTER_REAL is not 1");
    }
    is
}

// what the person's program says it ended with when all of it held: one that
// skipped would end with 0
const HELD: u32 = 42;

// The service is set up by an administrator, and used by the same person's
// program without an administrator's rights, as the app runs
#[test]
fn every_program_reaches_the_network_and_nothing_stays_after() {
    if !real() {
        return;
    }
    assert!(administrator(None), "this runs as administrator");
    let plan = Plan::of(ME.parse().unwrap(), Some(ME4)).unwrap();
    assert!(matches!(block_on(join(&plan)), Err(Why::NotSetUp)));
    let who = me().unwrap();
    program(&["install", &who]);
    who_gets_in(&plan);
    assert_eq!(Token::own().ordinary().runs("the_persons_program_without_an_administrators_rights"), HELD);

    // the app gone: adapter, routes and names with it
    until("the adapter goes", || shell("Get-NetAdapter -IncludeHidden -Name 'Commonty*' -ErrorAction SilentlyContinue").is_empty());
    until("the names go", || shell("Get-DnsClientNrptRule | Where-Object Namespace -eq '.internal'").is_empty());
    program(&["remove", &who]);
    assert!(!std::path::Path::new(r"C:\Program Files\Commonty Network").exists());
    assert!(shell("Get-Service CommontyNetwork -ErrorAction SilentlyContinue").is_empty());
}

// at the pipe of the service that runs, with a token of each kind
fn who_gets_in(plan: &Plan) {
    let own = Token::own();
    let (ordinary, low) = (own.ordinary(), own.ordinary().at(LOW));
    assert!(administrator(Some(&own)) && !administrator(Some(&ordinary)) && !administrator(Some(&low)));
    let somebody = Somebody::new();
    let other = somebody.token();
    assert!(!administrator(Some(&other)));

    let open = || block_on(connect(NAME, SYSTEM)).map(drop).map_err(|e| e.raw_os_error());
    // the service started by the person, and its one more end made each time
    drop(ordinary.acts(|| block_on(join(plan))).unwrap());
    for (what, t) in [("with an administrator's rights", &own), ("without", &ordinary), ("again", &ordinary)] {
        assert_eq!(t.acts(open), Ok(()), "{what}");
    }
    for (what, t) in [("another person of the computer", &other), ("a program at low integrity", &low)] {
        assert_eq!(t.acts(open), Err(Some(DENIED)), "{what}");
        // nor to read alone, which would take up an end
        let e = t.acts(|| block_on(async { ClientOptions::new().write(false).open(NAME) }).map(drop).map_err(|e| e.raw_os_error()));
        assert_eq!(e, Err(Some(DENIED)), "{what}, to read");
    }
    assert!(matches!(other.acts(|| block_on(join(plan))), Err(Why::NotSetUp)), "nor does another person start it");
    // whoever they are, they make no end of it
    for t in [&own, &ordinary, &other, &low] {
        assert!(t.acts(|| block_on(async { ServerOptions::new().create(NAME) }).is_err()));
    }
}

#[test]
fn the_persons_program_without_an_administrators_rights() {
    // started by the test above, with a token it made
    if !real() || administrator(None) {
        return;
    }
    assert!(!commonty_adapter::place::anothers(&me().unwrap()).unwrap());
    let rt = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    rt.block_on(the_network_for_every_program());
    std::process::exit(HELD as i32);
}

async fn the_network_for_every_program() {
    let plan = Plan::of(ME.parse().unwrap(), Some(ME4)).unwrap();
    let defaults = || shell("(Get-NetRoute -DestinationPrefix '0.0.0.0/0','::/0' -ErrorAction SilentlyContinue | Sort-Object ifIndex | Out-String)");
    let before = defaults();

    let s = join(&plan).await.unwrap();
    let (tx, rx) = mpsc::channel(256);
    let back = tx.clone();
    let carried = tokio::spawn(carry(s, rx, move |p| {
        if let Some(a) = answer(&p) {
            let _ = back.try_send(a);
        }
    }));
    tokio::task::spawn_blocking(move || {
        assert!(echoed("::", PEER.parse().unwrap(), 1200), "IPv6");
        assert!(echoed("0.0.0.0", PEER4.into(), 1200), "IPv4");
        // by name, as any program asks
        until("a name under .internal", || ("dev.ann.internal", 80).to_socket_addrs().is_ok_and(|mut a| a.any(|a| a.ip() == PEER.parse::<IpAddr>().unwrap())));
        assert_eq!(defaults(), before, "no way out of the computer was changed");
        // the ranges and no more
        let routes = shell("Get-NetRoute -InterfaceAlias 'Commonty*' | ForEach-Object DestinationPrefix");
        assert!(routes.contains("fd5a:1111:2222::/48") && routes.contains("100.99.0.0/16"), "{routes}");
        assert!(!routes.contains("0.0.0.0/0") && !routes.lines().any(|r| r.trim() == "::/0"), "{routes}");
    })
    .await
    .unwrap();

    // a packet from outside the network does not get to this computer's programs
    let s = UdpSocket::bind("0.0.0.0:0").unwrap();
    s.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let port = s.local_addr().unwrap().port().to_be_bytes();
    let mut p = [&[0x45, 0, 0, 33, 0, 0, 0, 0, 64, 17, 0, 0, 100, 99, 7, 7][..], &ME4.octets(), &port, &port, &[0, 13, 0, 0], b"hello"].concat();
    let give = |p: &mut Vec<u8>, from: [u8; 4]| {
        p[12..16].copy_from_slice(&from);
        p[10..12].fill(0);
        let c = fold(sum(0, &p[..20]));
        p[10..12].copy_from_slice(&c);
        p.clone()
    };
    tx.send(give(&mut p, [8, 8, 8, 8])).await.unwrap();
    assert!(s.recv_from(&mut [0; 100]).is_err(), "a packet that says it is from the internet");

    carried.abort();
    let _ = carried.await;
}

// Which way two nodes' bytes go, on networks as houses have them
// (docs/design/testing/network.md): real iroh, a real relay, Linux network
// namespaces with their own NATs. Nodes in one house go straight to each
// other's house address, VPN or second interface or not; behind two NATs they
// punch through, and keep that way with the relay gone; with UDP between
// the homes dropped they go through the relay. Each with a time limit.
//
// Needs `ip`, `nft` and `unshare`, and either unprivileged user namespaces or
// sudo without a password. Everything is made inside one throwaway namespace,
// so the machine's own network is not touched and nothing is left behind.
// Without those it says so and passes, except in CI, where it fails.
#![cfg(target_os = "linux")]

use commonty_transport::iroh::{pin_of, Config, IrohTransport};
use commonty_transport::{Kind, NodeAddr, NodeKey, Path, Peer, RelaySpec, Roster, Transport};
use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALPN: &[u8] = b"commonty/test/1";
// the case a process runs, set for the ones this test starts itself
const CASE: &str = "COMMONTY_PATHS_CASE";
const NODE: &str = "COMMONTY_PATHS_NODE";
// the relay, on the "internet" every home's router reaches
const RELAY_IP: &str = "20.0.0.1";
const QAD: u16 = 7842;

// ---- the test as cargo runs it: each case in a namespace of its own

#[test]
fn one_house_goes_direct() {
    case("one-house");
}

#[test]
fn one_house_with_no_address_said_goes_direct() {
    case("one-house-unsaid");
}

#[test]
fn one_house_with_no_way_out_goes_direct() {
    case("one-house-cut-off");
}

#[test]
fn one_house_behind_a_vpn_goes_direct() {
    case("one-house-vpn");
}

#[test]
fn one_house_with_a_second_interface_goes_direct() {
    case("one-house-two-interfaces");
}

#[test]
fn a_punched_path_outlives_the_relay() {
    case("two-homes-relay-gone");
}

#[test]
fn two_homes_punch_through_their_nats() {
    case("two-homes");
}

#[test]
fn two_homes_with_udp_dropped_go_through_the_relay() {
    case("two-homes-no-udp");
}

// how this process may make namespaces, if at all
fn namespaces() -> Option<Vec<&'static str>> {
    let works = |how: &[&str]| {
        Command::new(how[0]).args(&how[1..]).arg("true").stdout(Stdio::null()).stderr(Stdio::null()).status().is_ok_and(|s| s.success())
    };
    let tools = ["ip", "nft"].iter().all(|t| works(&["sh", "-c", "command -v \"$0\" || test -x /usr/sbin/\"$0\"", t]));
    let ways: [&[&str]; 2] = [&["unshare", "-U", "-r", "-n", "-m"], &["sudo", "-n", "unshare", "-n", "-m"]];
    ways.into_iter().find(|w| tools && works(w)).map(<[_]>::to_vec)
}

fn case(name: &str) {
    // a process this test started: this case, inside the namespace
    if let Ok(c) = std::env::var(CASE) {
        if c == name {
            inside(name);
        }
        return;
    }
    let Some(how) = namespaces() else {
        assert!(std::env::var_os("CI").is_none(), "no network namespaces (ip, nft, and userns or sudo)");
        eprintln!("not run: no network namespaces here (ip, nft, and userns or sudo)");
        return;
    };
    let exe = std::env::current_exe().unwrap();
    let test = std::thread::current().name().unwrap().to_string();
    let mut c = Command::new(how[0]);
    c.args(&how[1..]).arg("env").arg(format!("{CASE}={name}")).arg(exe);
    let out = c.args(["--exact", &test, "--nocapture"]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name}:\n{said}");
    // the time it took, for whoever reads the run
    said.lines().filter(|l| l.contains("path:")).for_each(|l| println!("{name}: {l}"));
}

// ---- inside the namespace: the networks, the relay and the two nodes

fn sh(script: &str) {
    let ok = Command::new("sh").args(["-ec", &format!("PATH=$PATH:/usr/sbin:/sbin\n{script}")]).status().unwrap();
    assert!(ok.success(), "{script}");
}

// the "internet": a bridge here, where the relay listens
fn internet() {
    sh(&format!(
        "mount -t tmpfs none /run
         ip link set lo up
         ip link add net type bridge
         ip addr add {RELAY_IP}/24 dev net
         ip link set net up"
    ));
}

// a home: a router with one address on the internet that hides its house
// behind it and drops what nobody inside asked for (kept, it would take the
// port the punch needs), and the house's machines
fn home(n: u8, machines: &[u8]) {
    sh(&format!(
        "ip netns add r{n}
         ip link add w{n} type veth peer name wan netns r{n}
         ip link set w{n} master net up
         ip -n r{n} link set lo up
         ip -n r{n} addr add 20.0.0.{n}0/24 dev wan
         ip -n r{n} link set wan up
         ip -n r{n} link add lan type bridge
         ip -n r{n} addr add 192.168.{n}.1/24 dev lan
         ip -n r{n} link set lan up
         ip netns exec r{n} sh -c 'echo 1 > /proc/sys/net/ipv4/ip_forward'
         ip netns exec r{n} nft 'add table ip nat; add chain ip nat out {{ type nat hook postrouting priority 100; }}; add rule ip nat out oifname \"wan\" masquerade'
         ip netns exec r{n} nft 'add table ip wall; add chain ip wall in {{ type filter hook input priority 0; }}; add rule ip wall in iifname \"wan\" ct state new drop'"
    ));
    for m in machines {
        sh(&format!(
            "ip netns add h{m}
             ip -n r{n} link add p{m} type veth peer name eth0 netns h{m}
             ip -n r{n} link set p{m} master lan up
             ip -n h{m} link set lo up
             ip -n h{m} addr add 192.168.{n}.1{m}/24 dev eth0
             ip -n h{m} link set eth0 up
             ip -n h{m} route add default via 192.168.{n}.1"
        ));
    }
}

fn inside(name: &str) {
    if std::env::var_os(NODE).is_some() {
        return node();
    }
    internet();
    // the machines 1 and 2, in one house or in two
    let two = name.starts_with("two-homes");
    if two {
        home(1, &[1]);
        home(2, &[2]);
    } else {
        home(1, &[1, 2]);
    }
    if name == "two-homes-no-udp" {
        for (r, other) in [("r1", "20.0.0.20"), ("r2", "20.0.0.10")] {
            sh(&format!("ip netns exec {r} nft 'add table ip block; add chain ip block out {{ type filter hook postrouting priority 0; }}; add rule ip block out ip daddr {other} meta l4proto udp drop'"));
        }
    }
    if name == "one-house-cut-off" {
        sh("ip -n h1 route del default\nip -n h2 route del default");
    }
    // a VPN that has taken the default route and carries nothing here
    if name == "one-house-vpn" {
        for m in [1, 2] {
            sh(&format!("ip -n h{m} link add vpn type veth peer name vpnend\nip -n h{m} link set vpnend up\nip -n h{m} addr add 10.8.0.{m}/24 dev vpn\nip -n h{m} link set vpn up\nip -n h{m} route replace default dev vpn"));
        }
    }
    // a bridge for containers, with one address on both machines
    if name == "one-house-two-interfaces" {
        for m in [1, 2] {
            sh(&format!("ip -n h{m} link add docker0 type bridge\nip -n h{m} addr add 172.17.0.1/16 dev docker0\nip -n h{m} link set docker0 up"));
        }
    }
    // the relay, with its address discovery
    let rt = tokio::runtime::Runtime::new().unwrap();
    let (relay, spec) = rt.block_on(relay());

    // the node in h2 listens and says where it is; the one in h1 dials it
    let test = std::thread::current().name().unwrap().to_string();
    let start = |ns: &str, args: String| -> Running {
        let exe = std::env::current_exe().unwrap();
        let mut c = Command::new("ip");
        c.args(["netns", "exec", ns]).arg(exe).args(["--exact", &test, "--nocapture"]);
        Running(c.env(CASE, name).env(NODE, args).stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().unwrap())
    };
    let cut_off = name == "one-house-cut-off" || name == "one-house-vpn";
    let relayed = if cut_off { "-".to_string() } else { spec.to_string() };
    let mut listener = start("h2", format!("listen|{relayed}|"));
    let mut said = listener.line("addr ");
    if name == "one-house-unsaid" {
        said = String::new();
    }
    let mut dialer = start("h1", format!("dial|{relayed}|{said}"));
    let got = dialer.line("path: ");
    println!("path: {got}");
    let (path, ms) = got.rsplit_once(' ').unwrap();
    let ms: u64 = ms.parse().unwrap();
    let (want, limit) = match name {
        // the other machine's house address, never the router's or the relay
        n if n.starts_with("one-house") => ("direct 192.168.1.12:", 10_000),
        // the other home's router
        "two-homes" | "two-homes-relay-gone" => ("direct 20.0.0.20:", 30_000),
        _ => ("relayed https://20.0.0.1", 30_000),
    };
    assert!(path.starts_with(want), "{path}: wanted {want}");
    assert!(ms < limit, "{ms} ms to {path}, limit {limit}");
    if name == "two-homes-relay-gone" {
        rt.block_on(relay.shutdown()).unwrap();
        dialer.0.stdin.as_mut().unwrap().write_all(b"gone\n").unwrap();
        println!("path: {} with the relay gone", dialer.line("after: "));
    }
}

// a child that does not outlive its parent's assertion
struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl Running {
    // the rest of the first line it prints that holds `mark`; a node gives up
    // by itself (its own limits), which ends the reading
    fn line(&mut self, mark: &str) -> String {
        let out = self.0.stdout.take().unwrap();
        let mut read = BufReader::new(out);
        let mut line = String::new();
        loop {
            line.clear();
            assert!(read.read_line(&mut line).unwrap() > 0, "the node ended without saying {mark:?}");
            if let Some((_, rest)) = line.split_once(mark) {
                self.0.stdout = Some(read.into_inner());
                return rest.trim_end().to_string();
            }
        }
    }
}

async fn relay() -> (iroh_relay::server::Server, RelaySpec) {
    use iroh_relay::server::{CertConfig, QuicConfig, RelayConfig, RelayUrls, Server, ServerConfig, TlsConfig};
    let (certs, tls_config) = iroh_relay::server::testing::self_signed_tls_certs_and_config();
    let https: SocketAddr = format!("{RELAY_IP}:443").parse().unwrap();
    let listener = std::net::TcpListener::bind(https).unwrap();
    listener.set_nonblocking(true).unwrap();
    let mut relay = RelayConfig::new(([127, 0, 0, 1], 0));
    relay.tls = Some(TlsConfig::from_https_listener(listener, CertConfig::Manual { server_config: tls_config }).unwrap());
    relay.relay_urls = Some(RelayUrls::new([format!("https://{https}").parse().unwrap()]).unwrap());
    let mut config = ServerConfig::default();
    config.relay = Some(relay);
    config.quic = Some(QuicConfig::new(SocketAddr::new(https.ip(), QAD)));
    let server = Server::spawn(config).await.unwrap();
    (server, RelaySpec::new(https, QAD, pin_of(&certs[0])))
}

fn public(n: u8) -> NodeKey {
    NodeKey(*iroh::SecretKey::from_bytes(&[n; 32]).public().as_bytes())
}

// one node, in its machine's namespace: `listen|relay|` or `dial|relay|addr`
fn node() {
    let args = std::env::var(NODE).unwrap();
    let mut args = args.splitn(3, '|');
    let (role, relay, addr) = (args.next().unwrap(), args.next().unwrap(), args.next().unwrap());
    let relay = RelaySpec::parse(relay);
    let (me, other) = if role == "listen" { (2, 1) } else { (1, 2) };
    let rt = tokio::runtime::Runtime::new().unwrap();
    rt.block_on(async {
        let roster: Arc<Roster> = Roster::new();
        roster.set(public(other), Peer { kind: Kind::Box, name: "box".into(), owner: String::new() });
        let mut c = Config::new([me; 32], roster);
        c.alpns = vec![ALPN.to_vec()];
        c.pinned = relay.clone().into_iter().collect();
        let t: Arc<IrohTransport> = IrohTransport::bind(c).await.unwrap();
        if relay.is_some() {
            // a node with a way out says where it is once the relay answers;
            // one that never reaches it (UDP dropped) still has TCP
            assert!(t.online(Duration::from_secs(20)).await, "no home relay");
        }
        if role == "listen" {
            println!("addr {}", t.addr().spec());
            std::io::stdout().flush().unwrap();
            let conn = t.accept().await.unwrap();
            while let Ok(mut s) = conn.accept().await {
                let mut got = vec![];
                s.recv.read_to_end(&mut got).await.unwrap();
                s.send.write_all(&got).await.unwrap();
                s.send.shutdown().await.unwrap();
            }
            return;
        }
        let to = NodeAddr::parse(public(other), addr).unwrap();
        let began = Instant::now();
        let conn = tokio::time::timeout(Duration::from_secs(30), t.dial(&to, ALPN)).await.expect("no connection in 30 s").unwrap();
        // bytes there and back, whichever way they go
        let echo = || async {
            let mut s = conn.open().await.unwrap();
            s.send.write_all(b"hello").await.unwrap();
            s.send.shutdown().await.unwrap();
            let mut back = vec![];
            s.recv.read_to_end(&mut back).await.unwrap();
            assert_eq!(back, b"hello");
        };
        echo().await;
        // the first path may be the relay's: a direct one is waited for, a
        // shorter while where there can be none
        let settle = Duration::from_secs(if std::env::var(CASE).unwrap() == "two-homes-no-udp" { 3 } else { 12 });
        let mut path = conn.path();
        while !matches!(path, Path::Direct(_)) && began.elapsed() < settle {
            tokio::time::sleep(Duration::from_millis(20)).await;
            path = conn.path();
        }
        let way = match path {
            Path::Direct(a) => format!("direct {a}"),
            Path::Relayed(u) => format!("relayed {u}"),
            Path::Other => "other".into(),
        };
        println!("path: {way} {}", began.elapsed().as_millis());
        std::io::stdout().flush().unwrap();
        if std::env::var(CASE).unwrap() == "two-homes-relay-gone" {
            std::io::stdin().read_line(&mut String::new()).unwrap();
            // long enough to notice, then bytes again
            tokio::time::sleep(Duration::from_secs(3)).await;
            let again = Instant::now();
            tokio::time::timeout(Duration::from_secs(10), echo()).await.expect("no bytes without the relay");
            assert!(matches!(conn.path(), Path::Direct(_)), "{:?}", conn.path());
            println!("after: {} ms", again.elapsed().as_millis());
            std::io::stdout().flush().unwrap();
        }
        conn.close("done");
        t.close().await;
    });
}

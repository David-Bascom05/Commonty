// An interface goes with its network: whoever carries the network next, the
// locked network's service, opens it at once (docs/design/network-locked.md).
// On a real one, in a network namespace of this test's own.
#![cfg(target_os = "linux")]
use commonty_network::addr::NetId;
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::{tun, Router};
use commonty_transport::mem::Hub;
use commonty_transport::{NodeKey, Roster};
use std::time::Duration;

const INSIDE: &str = "COMMONTY_TEST_NAMESPACE";

#[test]
fn an_interface_is_let_go_with_its_network() {
    if std::env::var_os(INSIDE).is_some() {
        return inside();
    }
    let me = std::env::current_exe().unwrap();
    let there = std::process::Command::new("unshare").args(["-Urn", "sh", "-c", "test -w /dev/net/tun && ip link"]).output();
    if !there.is_ok_and(|o| o.status.success()) {
        return eprintln!("not run: no namespaces, no /dev/net/tun or no ip here");
    }
    let ran = std::process::Command::new("unshare").arg("-Urn").arg(me).args(["--exact", "an_interface_is_let_go_with_its_network", "--nocapture"]).env(INSIDE, "1").status().unwrap();
    assert!(ran.success());
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn inside() {
    let node = |name: &str, k: u8| Entry { name: name.into(), owner: "alice".into(), carrier: NodeKey([k; 32]), device: None, role: Role::Full, hosted: false };
    let net = Network::new(NetId::of("member", &[7; 32]), Kind::Member, "alice", vec![node("laptop", 1), node("tablet", 2)]);
    let router = Router::new(Hub::new().node(NodeKey([1; 32]), Roster::new(), vec![commonty_network::ALPN.to_vec()]));
    router.set(vec![net.clone()]);
    let me = net.nodes.iter().find(|n| n.name == "laptop").unwrap();
    let name = tun::iface_name(&net.id);
    // without addresses: not every kernel tests run on has IPv6
    for args in [&["tuntap", "add", "dev", &name, "mode", "tun"][..], &["link", "set", &name, "up"]] {
        assert!(std::process::Command::new("ip").args(args).status().unwrap().success());
    }
    // a phone's one interface for all its networks ends as one network's does
    for many in [false, true] {
        router.set(vec![net.clone()]);
        let fd = tun::open(&name).unwrap();
        let port = router.attach(&net.id, &me.key()).unwrap();
        let r = router.clone();
        let carried = tokio::spawn(async move { if many { tun::run_many(r, vec![port], fd).await } else { tun::run(r, port, fd).await } });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!carried.is_finished() && tun::open(&name).is_err(), "held while the network is here");
        router.set(vec![]);
        tokio::time::timeout(Duration::from_secs(5), carried).await.expect("let go").unwrap().unwrap();
    }
    tun::open(&name).unwrap();
}

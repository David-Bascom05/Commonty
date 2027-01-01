// What a member's device asks the box its computer runs on, over the box's
// own accept loop and trust: the device is in the member's private network,
// and this box holds nothing of the member's account (its computers may run
// on any box of the fleet), so only the network's record lets the device in.
#![cfg(unix)]

use commonty_network::addr::NetId;
use commonty_network::rules::{Entry, Kind, Network, Role};
use commonty_network::{Either, NetTrust, Router};
use commonty_storage::boxes::DirStore;
use commonty_storage_net::compute_now::{self, ComputeNow};
use commonty_storage_net::link::{self, BoxTrust};
use commonty_storage_net::server::PieceServer;
use commonty_transport::{mem, Conn, Kind as PeerKind, NodeAddr, NodeKey, Peer, Roster, Transport};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

const BOX: NodeKey = NodeKey([1; 32]);
const HERS: NodeKey = NodeKey([2; 32]);
const HIS: NodeKey = NodeKey([3; 32]);
// her tablet, whose packets go by its network key
const TABLET: NodeKey = NodeKey([4; 32]);
const TABLETS: NodeKey = NodeKey([5; 32]);

const RECORDS: &[u8] = commonty_network::net_records::ALPN;
// all a box answers to besides (commonty-storage-box): here each says yes to
// whoever gets as far
const OTHERS: [&[u8]; 6] = [
    commonty_storage_net::convert::ALPN,
    commonty_storage_net::home::ALPN,
    commonty_storage_net::replica::ALPN,
    commonty_storage_net::front::ALPN,
    commonty_storage_net::relay_check::CHECK_ALPN,
    RECORDS,
];

fn entry(name: &str, owner: &str, carrier: NodeKey, hosted: bool) -> Entry {
    Entry { name: name.into(), owner: owner.into(), carrier, device: (!hosted).then_some(carrier), role: Role::Full, hosted }
}

fn network(owner: &str, tag: u8, nodes: Vec<Entry>) -> Network {
    Network::new(NetId::of("member", &[tag; 32]), Kind::Member, owner, nodes)
}

// the box as commonty-storage-box sets it up, and each device's transport
fn fleet(dir: &std::path::Path) -> [Arc<mem::MemTransport>; 4] {
    // the compute service's now.sock: one line each way
    let socket = dir.join("now.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            let mut conn = tokio::io::BufReader::new(conn);
            let mut line = String::new();
            if conn.read_line(&mut line).await.is_ok() {
                let _ = conn.get_mut().write_all(b"{\"ok\":{\"running\":true,\"cpu\":0.5}}\n").await;
            }
        }
    });

    let hub = mem::Hub::new();
    let disk = Arc::new(DirStore::create(&dir.join("disk")).unwrap());
    // an account of neither of them
    let server = Arc::new(PieceServer::new(disk, ed25519_dalek::SigningKey::from_bytes(&[9; 32]), &[[8; 32]], &[], &[], 1 << 30));
    let net_trust = NetTrust::new();
    let trust = Arc::new(Either {
        first: Arc::new(BoxTrust { boxes: Roster::new(), servers: vec![server.clone()] }),
        net: net_trust.clone(),
    });
    let protocols = || vec![link::ALPN.to_vec(), commonty_network::ALPN.to_vec(), compute_now::ALPN.to_vec(), commonty_storage_net::game::ALPN.to_vec(), commonty_feed::ALPN.to_vec()].into_iter().chain(OTHERS.map(<[u8]>::to_vec)).collect();
    let at_box = hub.node(BOX, trust, protocols());
    let router = Router::new(at_box.clone());
    net_trust.set(&router);
    router.set(vec![
        network("alice", 10, vec![entry("phone", "alice", HERS, false), Entry { carrier: TABLETS, ..entry("tablet", "alice", TABLET, false) }, entry("dev", "alice", BOX, true)]),
        network("bob", 11, vec![entry("phone", "bob", HIS, false), entry("dev", "bob", BOX, true)]),
    ]);
    let answering = Arc::new(ComputeNow { socket, router: router.clone() });
    let now: link::Other = Arc::new(move |conn| Box::pin(answering.clone().answer(conn)));
    // a game server's asks, which check the asker themselves (game.rs)
    let game: link::Other = Arc::new(|conn: Conn| {
        Box::pin(async move {
            while let Ok(mut s) = conn.accept().await {
                let _ = s.send.write_all(b"{\"ok\":{}}\n").await;
                let _ = s.send.shutdown().await;
            }
        })
    });
    let extra = OTHERS.map(|a| (a, game.clone())).to_vec();
    tokio::spawn(link::serve_all(at_box, server, None, None, Some(game.clone()), Some(router), Some(now), Some(game), None, extra));

    let device = |key| {
        let roster = Roster::new();
        roster.set(BOX, Peer { kind: PeerKind::Box, name: "box".into(), owner: String::new() });
        hub.node(key, roster, vec![])
    };
    [HERS, HIS, TABLET, TABLETS].map(device)
}

async fn ask(device: &Arc<mem::MemTransport>, alpn: &[u8], node: &str) -> Result<serde_json::Value, String> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let conn = device.dial(&NodeAddr::new(BOX), alpn).await.map_err(|e| e.to_string())?;
        let mut s = conn.open().await.map_err(|e| e.to_string())?;
        s.send.write_all(serde_json::json!({ "node": node }).to_string().as_bytes()).await.map_err(|e| e.to_string())?;
        s.send.shutdown().await.map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        (&mut s.recv).take(64 << 10).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
        serde_json::from_slice(&out).map_err(|_| format!("no answer: {:?}", String::from_utf8_lossy(&out)))
    })
    .await
    .map_err(|_| "no answer in time".to_string())?
}

#[tokio::test]
async fn the_owner_hears_of_their_computer_on_a_box_that_holds_nothing_of_theirs() {
    let tmp = tempfile::tempdir().unwrap();
    let [hers, his, tablet, _] = fleet(tmp.path());
    let got = ask(&hers, compute_now::ALPN, "dev.alice").await;
    assert_eq!(got.as_ref().map(|v| v["cpu"].clone()), Ok(serde_json::json!(0.5)), "{got:?}");
    // one whose packets go by its network key asks by its own
    let got = ask(&tablet, compute_now::ALPN, "dev.alice").await;
    assert_eq!(got.as_ref().map(|v| v["cpu"].clone()), Ok(serde_json::json!(0.5)), "{got:?}");
    // another member's device is let in as far, and hears nothing of hers
    let got = ask(&his, compute_now::ALPN, "dev.alice").await.unwrap();
    assert_eq!(got["error"], "no computer of yours on this box");
}

#[tokio::test]
async fn a_game_servers_asks_reach_it_from_its_network() {
    let tmp = tempfile::tempdir().unwrap();
    let [hers, ..] = fleet(tmp.path());
    let got = ask(&hers, commonty_storage_net::game::ALPN, "dev.alice").await;
    assert!(got.is_ok(), "{got:?}");
}

#[tokio::test]
async fn a_network_key_gets_no_storage() {
    let tmp = tempfile::tempdir().unwrap();
    let [hers, ..] = fleet(tmp.path());
    let got = ask(&hers, link::ALPN, "dev.alice").await;
    assert!(got.is_err(), "{got:?}");
}

// What a locked, stolen laptop has: its network key. It gets the packets
// (Router::take, tests of commonty-network) and the records of its networks
#[tokio::test]
async fn a_network_key_gets_the_networks_and_nothing_else_a_box_offers() {
    let tmp = tempfile::tempdir().unwrap();
    let [.., tablet, locked] = fleet(tmp.path());
    assert!(ask(&locked, RECORDS, "dev.alice").await.is_ok());
    let all = [link::ALPN, commonty_feed::ALPN, compute_now::ALPN, commonty_storage_net::game::ALPN].into_iter().chain(OTHERS).filter(|a| *a != RECORDS);
    for alpn in all {
        let got = ask(&locked, alpn, "dev.alice").await;
        assert!(got.is_err(), "{}: {got:?}", String::from_utf8_lossy(alpn));
    }
    // the asks of a device go on by its own key
    for alpn in [compute_now::ALPN, commonty_storage_net::game::ALPN, commonty_storage_net::home::ALPN] {
        assert!(ask(&tablet, alpn, "dev.alice").await.is_ok());
    }
}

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

fn entry(name: &str, owner: &str, carrier: NodeKey, hosted: bool) -> Entry {
    Entry { name: name.into(), owner: owner.into(), carrier, role: Role::Full, hosted }
}

fn network(owner: &str, tag: u8, nodes: Vec<Entry>) -> Network {
    Network::new(NetId::of("member", &[tag; 32]), Kind::Member, owner, nodes)
}

// the box as commonty-storage-box sets it up, and each device's transport
fn fleet(dir: &std::path::Path) -> (Arc<mem::MemTransport>, Arc<mem::MemTransport>) {
    // the compute service's now.sock: one line each way
    let socket = dir.join("now.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    tokio::spawn(async move {
        while let Ok((conn, _)) = listener.accept().await {
            let mut conn = tokio::io::BufReader::new(conn);
            let mut line = String::new();
            if conn.read_line(&mut line).await.is_ok() {
                // one about a save: what of it came
                let v: serde_json::Value = serde_json::from_str(&line).unwrap();
                if v["save"].is_object() {
                    let back = "x".repeat(v["save"]["bytes_b64"].as_str().unwrap().len());
                    let _ = conn.get_mut().write_all(format!("{}\n", serde_json::json!({ "ok": { "got": back } })).as_bytes()).await;
                    continue;
                }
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
    let protocols = || vec![link::ALPN.to_vec(), commonty_network::ALPN.to_vec(), compute_now::ALPN.to_vec(), commonty_storage_net::game::ALPN.to_vec()];
    let at_box = hub.node(BOX, trust, protocols());
    let router = Router::new(at_box.clone());
    net_trust.set(&router);
    router.set(vec![
        network("alice", 10, vec![entry("phone", "alice", HERS, false), entry("dev", "alice", BOX, true)]),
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
    tokio::spawn(link::serve_all(at_box, server, None, None, None, Some(router), Some(now), Some(game), None, Vec::new()));

    let device = |key| {
        let roster = Roster::new();
        roster.set(BOX, Peer { kind: PeerKind::Box, name: "box".into(), owner: String::new() });
        hub.node(key, roster, vec![])
    };
    (device(HERS), device(HIS))
}

async fn ask(device: &Arc<mem::MemTransport>, alpn: &[u8], node: &str) -> Result<serde_json::Value, String> {
    ask_all(device, alpn, serde_json::json!({ "node": node })).await
}

async fn ask_all(device: &Arc<mem::MemTransport>, alpn: &[u8], what: serde_json::Value) -> Result<serde_json::Value, String> {
    tokio::time::timeout(Duration::from_secs(10), async {
        let conn = device.dial(&NodeAddr::new(BOX), alpn).await.map_err(|e| e.to_string())?;
        let mut s = conn.open().await.map_err(|e| e.to_string())?;
        s.send.write_all(what.to_string().as_bytes()).await.map_err(|e| e.to_string())?;
        s.send.shutdown().await.map_err(|e| e.to_string())?;
        let mut out = Vec::new();
        (&mut s.recv).take(9 << 20).read_to_end(&mut out).await.map_err(|e| e.to_string())?;
        serde_json::from_slice(&out).map_err(|_| format!("no answer: {:?}", String::from_utf8_lossy(&out)))
    })
    .await
    .map_err(|_| "no answer in time".to_string())?
}

#[tokio::test]
async fn the_owner_hears_of_their_computer_on_a_box_that_holds_nothing_of_theirs() {
    let tmp = tempfile::tempdir().unwrap();
    let (hers, his) = fleet(tmp.path());
    let got = ask(&hers, compute_now::ALPN, "dev.alice").await;
    assert_eq!(got.as_ref().map(|v| v["cpu"].clone()), Ok(serde_json::json!(0.5)), "{got:?}");
    // another member's device is let in as far, and hears nothing of hers
    let got = ask(&his, compute_now::ALPN, "dev.alice").await.unwrap();
    assert_eq!(got["error"], "no computer of yours on this box");
}

// a piece of a disk, 4 MiB as base64, each way: hers alone
#[tokio::test]
async fn the_owner_takes_a_save_out_and_puts_it_back_and_nobody_else() {
    let tmp = tempfile::tempdir().unwrap();
    let (hers, his) = fleet(tmp.path());
    let piece = serde_json::json!({ "node": "dev.alice", "save": { "do": "put", "bytes_b64": "A".repeat((4usize << 20).div_ceil(3) * 4) } });
    let got = ask_all(&hers, compute_now::ALPN, piece.clone()).await.unwrap();
    assert_eq!(got["got"].as_str().map(str::len), piece["save"]["bytes_b64"].as_str().map(str::len));
    let got = ask_all(&his, compute_now::ALPN, piece).await.unwrap();
    assert_eq!(got["error"], "no computer of yours on this box");
}

#[tokio::test]
async fn a_game_servers_asks_reach_it_from_its_network() {
    let tmp = tempfile::tempdir().unwrap();
    let (hers, _) = fleet(tmp.path());
    let got = ask(&hers, commonty_storage_net::game::ALPN, "dev.alice").await;
    assert!(got.is_ok(), "{got:?}");
}

#[tokio::test]
async fn a_network_key_gets_no_storage() {
    let tmp = tempfile::tempdir().unwrap();
    let (hers, _) = fleet(tmp.path());
    let got = ask(&hers, link::ALPN, "dev.alice").await;
    assert!(got.is_err(), "{got:?}");
}

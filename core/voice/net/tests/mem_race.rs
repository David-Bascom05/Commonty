//! A peer that closes at once, and an asker that opens a stream and reads: the read must end.
//! (The helper's refusals look like this to the asking device. Found while looking for a test that
//! once hung: the transport under it is stressed alone, with no helper in between.)
use commonty_transport::mem::Hub;
use commonty_transport::{Kind, NodeKey, Peer, Roster, Transport};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const ALPN: &[u8] = b"t/1";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_on_a_stream_the_peer_never_took_ends_when_the_peer_closes() {
    let hub = Hub::new();
    let roster = Roster::new();
    for n in [1u8, 2] {
        roster.set(NodeKey([n; 32]), Peer { kind: Kind::Device, name: "d".into(), owner: "me".into() });
    }
    let helper: Arc<dyn Transport> = hub.node(NodeKey([1; 32]), roster.clone(), vec![ALPN.to_vec()]);
    let asker: Arc<dyn Transport> = hub.node(NodeKey([2; 32]), roster, vec![ALPN.to_vec()]);
    let h2 = helper.clone();
    tokio::spawn(async move {
        while let Some(conn) = h2.accept().await {
            // the refusal: closed before a stream is taken
            tokio::spawn(async move {
                conn.close("refused");
            });
        }
    });
    let addr = helper.addr();
    let rounds: usize = std::env::var("MEM_RACE_ROUNDS").ok().and_then(|v| v.parse().ok()).unwrap_or(2000);
    for i in 0..rounds {
        let conn = asker.dial(&addr, ALPN).await.unwrap();
        let one = async {
            let Ok(mut s) = conn.open().await else { return };
            let _ = s.send.write_all(&[7u8; 9000]).await;
            let mut b = [0u8; 4];
            let _ = s.recv.read_exact(&mut b).await;
        };
        assert!(tokio::time::timeout(Duration::from_secs(5), one).await.is_ok(), "round {i}: the read never ended");
    }
}

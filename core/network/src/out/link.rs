//! A device's packets between it and its box, the same at both ends: each a
//! datagram, or on a stream while the way takes none so large yet.

use super::share::Share;
use crate::packet::MTU;
use bytes::Bytes;
use commonty_transport::{Conn, SendHalf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;

pub const ALPN: &[u8] = commonty_transport::WAY_OUT;
/// packets waiting at either side
pub const QUEUE: usize = 512;

/// Carries packets until the connection ends or `out` does. What comes and
/// finds no room in `into` is lost, as on any network
pub async fn carry(conn: Conn, mut out: mpsc::Receiver<Bytes>, into: mpsc::Sender<Bytes>) {
    let sends = async {
        let mut stream: Option<SendHalf> = None;
        while let Some(p) = out.recv().await {
            if p.len() > MTU || p.is_empty() {
                continue;
            }
            if conn.max_datagram().is_some_and(|m| p.len() <= m) {
                if conn.send_datagram(p).is_err() {
                    return;
                }
                continue;
            }
            if stream.is_none() {
                let Ok(s) = conn.open().await else { return };
                stream = Some(s.send);
            }
            let s = stream.as_mut().expect("opened");
            let framed = [&(p.len() as u16).to_be_bytes()[..], &p].concat();
            if s.write_all(&framed).await.is_err() {
                return;
            }
        }
    };
    let hears = async {
        while let Ok(p) = conn.recv_datagram().await {
            let _ = into.try_send(p);
        }
    };
    // the one stream the other side opens, and no second
    let reads = async {
        if let Ok(mut s) = conn.accept().await {
            while let Ok(n) = s.recv.read_u16().await {
                let mut p = vec![0; n as usize];
                if n as usize > MTU || s.recv.read_exact(&mut p).await.is_err() {
                    break;
                }
                let _ = into.try_send(p.into());
            }
        }
        std::future::pending::<()>().await
    };
    tokio::select! {
        _ = sends => {}
        _ = hears => {}
        _ = reads => {}
        _ = conn.closed() => {}
    }
    conn.close("over");
}

/// Tells `share` how the line to this device is, until the connection ends
pub async fn tell(conn: Conn, share: Arc<Share>, way: u64) {
    let mut turn = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            _ = conn.closed() => break,
            _ = turn.tick() => {
                if let Some(l) = conn.line() {
                    share.hear(way, l.answer, l.sent, l.lost);
                }
            }
        }
    }
    share.gone(way);
}

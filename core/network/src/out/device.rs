//! The device's end: what its programs send comes out of one interface and
//! goes to the box, over a direct connection only. While there is none the
//! packets go nowhere: whoever made the interface holds every other way shut
//! (`closed`, or the phone's own system).

use super::link;
use crate::packet::MTU;
use bytes::Bytes;
use commonty_transport::{Conn, NodeAddr, Path, Transport};
use std::io;
use std::os::fd::{AsRawFd, OwnedFd};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::unix::AsyncFd;
use tokio::sync::{mpsc, watch};

/// a connection has this long to find a way that is no relay's
const DIRECT: Duration = Duration::from_secs(10);
const DIAL: Duration = Duration::from_secs(20);
const FIRST_WAIT: Duration = Duration::from_millis(500);
const LAST_WAIT: Duration = Duration::from_secs(10);
/// asked for this long with no answer, the box is not heard. The connection is
/// kept until it ends by itself: the device's own go on if it comes back
const SILENT: Duration = Duration::from_secs(5);
/// tried at once again after one that held this long
const HELD: Duration = Duration::from_secs(30);

/// How it goes: while it is not `Through`, the device has no internet
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Is {
    Trying,
    Through,
    /// the box is there, and this network allows no direct way to it
    NoDirect,
    /// the box answers and does not carry this device: switched off there, full, or older
    NotHere,
}

/// Until dropped. `to`: where the box is, as it is known
pub async fn carry(transport: Arc<dyn Transport>, to: watch::Receiver<NodeAddr>, fd: OwnedFd, tell: watch::Sender<Is>) -> io::Result<()> {
    // SAFETY: the descriptor is ours alone, owned by the AsyncFd until it ends
    let fd = unsafe { AsyncFd::register(fd) }.map_err(|e| e.into_parts().1)?;
    let mut wait = FIRST_WAIT;
    loop {
        let at = to.borrow().clone();
        match tokio::time::timeout(DIAL, transport.dial(&at, link::ALPN)).await {
            Ok(Ok(conn)) => {
                if direct(&conn).await {
                    let began = tokio::time::Instant::now();
                    tell.send_replace(Is::Through);
                    let r = through(conn, &fd, &tell).await;
                    tell.send_replace(if began.elapsed() < Duration::from_secs(2) { Is::NotHere } else { Is::Trying });
                    r?;
                    if began.elapsed() > HELD {
                        wait = FIRST_WAIT;
                    }
                } else {
                    conn.close("only through a relay");
                    tell.send_replace(Is::NoDirect);
                }
            }
            Ok(Err(commonty_transport::Error::NoProtocol | commonty_transport::Error::Refused(_))) => drop(tell.send_replace(Is::NotHere)),
            _ => drop(tell.send_replace(Is::Trying)),
        }
        tokio::time::sleep(wait).await;
        wait = (wait * 2).min(LAST_WAIT);
    }
}

async fn direct(conn: &Conn) -> bool {
    let began = tokio::time::Instant::now();
    while matches!(conn.path(), Path::Relayed(_)) {
        if began.elapsed() > DIRECT {
            return false;
        }
        tokio::select! {
            _ = conn.closed() => return false,
            _ = tokio::time::sleep(Duration::from_millis(100)) => {}
        }
    }
    true
}

// one connection, until it ends; an error is the interface's
async fn through(conn: Conn, fd: &AsyncFd<OwnedFd>, tell: &watch::Sender<Is>) -> io::Result<()> {
    let (out, rx) = mpsc::channel(link::QUEUE);
    let (tx, mut back) = mpsc::channel::<Bytes>(link::QUEUE);
    let reads = async {
        let mut b = vec![0u8; 65536];
        loop {
            let n = fd.async_io(tokio::io::Interest::READABLE, |f| made(unsafe { libc::read(f.as_raw_fd(), b.as_mut_ptr().cast(), b.len()) })).await?;
            if (1..=MTU).contains(&n) && out.send(Bytes::copy_from_slice(&b[..n])).await.is_err() {
                return Ok(());
            }
        }
    };
    let writes = async {
        while let Some(p) = back.recv().await {
            // one the system does not take is lost, as on any network
            let _ = fd.async_io(tokio::io::Interest::WRITABLE, |f| made(unsafe { libc::write(f.as_raw_fd(), p.as_ptr().cast(), p.len()) })).await;
        }
        std::future::pending::<()>().await
    };
    // left for a relay's way later, it ends too
    let stays = async {
        let now = tokio::time::Instant::now;
        let sent = |c: &Conn| c.line().map_or(0, |l| l.sent);
        // what was heard and sent at the last answer, and since when it is asked
        let (mut heard, mut had, mut asked) = (conn.heard(), sent(&conn), None);
        while direct(&conn).await {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let h = conn.heard();
            if h != heard || h.is_none() {
                (heard, had, asked) = (h, sent(&conn), None);
            } else if asked.is_none() && conn.line().is_none_or(|l| l.sent > had) {
                asked = Some(now());
            }
            let is = if asked.is_some_and(|a| now() - a > SILENT) { Is::Trying } else { Is::Through };
            tell.send_if_modified(|t| std::mem::replace(t, is) != is);
        }
    };
    let r = tokio::select! {
        r = reads => r,
        _ = writes => Ok(()),
        _ = stays => Ok(()),
        _ = link::carry(conn.clone(), rx, tx) => Ok(()),
    };
    conn.close("over");
    r
}

fn made(n: isize) -> io::Result<usize> {
    if n < 0 { Err(io::Error::last_os_error()) } else { Ok(n as usize) }
}

//! Every healthy box is a front door (docs/design/addresses.md, Copies across
//! homes): its tunnel carries every public site to this listener, which
//! serves a site itself when this box holds a copy of the service behind it,
//! and otherwise forwards the connection over the transport to a box that
//! does. Which box Cloudflare picks says nothing about where copies are.
//!
//! The bytes are passed through as they are (HTTP/1.1 from the tunnel's
//! connector, keep-alive included); only the request's Host is read, to
//! choose the site.
use crate::copies::{Copies, FleetService};
use crate::replica::{addr_of, path_ok};
use commonty_transport::{Conn, Kind, Transport};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

pub const ALPN: &[u8] = b"commonty/front/1";
// a request's head, up to its blank line
const MOST_HEAD: usize = 16 * 1024;
const DIAL: Duration = Duration::from_secs(6);

// The Host a request head names, lowercased, without its port
pub fn host_of(head: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(head).ok()?;
    let line = text.split("\r\n").skip(1).find(|l| l.len() > 5 && l[..5].eq_ignore_ascii_case("host:"))?;
    let host = line[5..].trim().to_ascii_lowercase();
    let host = if host.starts_with('[') {
        host.split_once(']').map_or(host.clone(), |(h, _)| format!("{h}]"))
    } else {
        match host.rsplit_once(':') {
            Some((h, p)) if p.bytes().all(|b| b.is_ascii_digit()) => h.to_string(),
            _ => host,
        }
    };
    (!host.is_empty()).then_some(host)
}

// the fleet service a host is served by: a site naming it, else the site
// for any host ("*")
pub fn service_for<'a>(copies: &'a Copies, host: Option<&str>) -> Option<&'a FleetService> {
    let sites = &copies.cfg.sites;
    let site = host
        .and_then(|h| sites.iter().find(|s| s.hosts.iter().any(|x| x == h)))
        .or_else(|| sites.iter().find(|s| s.hosts.iter().any(|x| x == "*")))?;
    copies.cfg.fleet.iter().find(|f| f.name == site.service)
}

async fn read_head(s: &mut (impl AsyncRead + Unpin)) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::with_capacity(1024);
    let mut byte = [0u8; 1024];
    loop {
        let n = s.read(&mut byte).await?;
        if n == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        head.extend_from_slice(&byte[..n]);
        if head.windows(4).any(|w| w == b"\r\n\r\n") {
            return Ok(head);
        }
        if head.len() > MOST_HEAD {
            return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "head too long"));
        }
    }
}

// both ways until either side ends
async fn splice<R1, W1, R2, W2>(mut r1: R1, mut w1: W1, mut r2: R2, mut w2: W2)
where
    R1: AsyncRead + Unpin,
    W1: AsyncWrite + Unpin,
    R2: AsyncRead + Unpin,
    W2: AsyncWrite + Unpin,
{
    let a = async {
        let _ = tokio::io::copy(&mut r1, &mut w2).await;
        let _ = w2.shutdown().await;
    };
    let b = async {
        let _ = tokio::io::copy(&mut r2, &mut w1).await;
        let _ = w1.shutdown().await;
    };
    tokio::join!(a, b);
}

async fn unavailable(mut s: TcpStream) {
    let _ = s
        .write_all(b"HTTP/1.1 503 Service Unavailable\r\ncontent-type: text/plain\r\ncontent-length: 34\r\nconnection: close\r\n\r\nno copy of this site answers now\r\n")
        .await;
}

async fn local(service: &FleetService, head: &[u8], client: TcpStream) -> Result<(), TcpStream> {
    let Some(at) = &service.local else { return Err(client) };
    let Ok(mut to) = TcpStream::connect(at).await else { return Err(client) };
    if to.write_all(head).await.is_err() {
        return Err(client);
    }
    let (cr, cw) = client.into_split();
    let (tr, tw) = to.into_split();
    splice(cr, cw, tr, tw).await;
    Ok(())
}

// One connection from the tunnel
pub async fn handle(copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>, mut client: TcpStream) {
    let Ok(head) = read_head(&mut client).await else { return };
    let host = host_of(&head);
    let Some(service) = service_for(&copies, host.as_deref()).cloned() else {
        unavailable(client).await;
        return;
    };
    let client = if copies.runs(&service.name) {
        match local(&service, &head, client).await {
            Ok(()) => return,
            Err(c) => c,
        }
    } else {
        client
    };
    let Some(transport) = transport else {
        unavailable(client).await;
        return;
    };
    let book = copies.listed.book();
    for to in copies.holders(&service.name).into_iter().filter(|k| *k != copies.me) {
        let addr = addr_of(&book, &to);
        let Ok(Ok(conn)) = tokio::time::timeout(DIAL, transport.dial(&addr, ALPN)).await else { continue };
        if !path_ok(&conn.path()) {
            conn.close("not a path for copies");
            continue;
        }
        let Ok(mut s) = conn.open().await else { continue };
        let mut first = format!("{}\n", service.name).into_bytes();
        first.extend_from_slice(&head);
        if s.send.write_all(&first).await.is_err() {
            continue;
        }
        let (cr, cw) = client.into_split();
        splice(cr, cw, s.recv, s.send).await;
        return;
    }
    unavailable(client).await;
}

pub async fn listen(listener: TcpListener, copies: Arc<Copies>, transport: Option<Arc<dyn Transport>>) {
    loop {
        let Ok((s, _)) = listener.accept().await else { continue };
        tokio::spawn(handle(copies.clone(), transport.clone(), s));
    }
}

// Requests another box's front door forwards here: from boxes only, for a
// service this box runs, to where it answers on this box
pub async fn answer(copies: Arc<Copies>, conn: Conn) {
    if conn.peer().kind != Kind::Box || !path_ok(&conn.path()) {
        conn.close("front doors are boxes");
        return;
    }
    while let Ok(mut s) = conn.accept().await {
        let copies = copies.clone();
        tokio::spawn(async move {
            let mut name = Vec::new();
            let mut b = [0u8; 1];
            while name.len() <= 16 {
                if s.recv.read_exact(&mut b).await.is_err() {
                    return;
                }
                if b[0] == b'\n' {
                    break;
                }
                name.push(b[0]);
            }
            let name = String::from_utf8_lossy(&name).to_string();
            let Some(service) = copies.cfg.fleet.iter().find(|f| f.name == name).cloned() else { return };
            if !copies.runs(&service.name) {
                return;
            }
            let Some(at) = &service.local else { return };
            let Ok(to) = TcpStream::connect(at).await else { return };
            let (tr, tw) = to.into_split();
            splice(s.recv, s.send, tr, tw).await;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_is_read_from_the_head() {
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nHost: Git.Commonty.org\r\n\r\n").as_deref(), Some("git.commonty.org"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nuser-agent: x\r\nhost: git-home1.commonty.org:443\r\n\r\n").as_deref(), Some("git-home1.commonty.org"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\nhost: [::1]:80\r\n\r\n").as_deref(), Some("[::1]"));
        assert_eq!(host_of(b"GET / HTTP/1.1\r\n\r\n"), None);
    }
}

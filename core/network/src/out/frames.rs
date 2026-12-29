//! What a box's storage service, which holds the connections, and its way-out
//! program, which holds no key, say to each other over a socket on the box.

use bytes::Bytes;
use commonty_transport::Line;
use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, Ipv6Addr};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

const MOST: usize = 2048;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Frame {
    Packet(Bytes),
    /// how the line to the device is
    Line(Line),
    /// addresses the home is known by outside: refused like the home's own,
    /// as a router may answer there with its settings page. The first frame
    Home(Vec<IpAddr>),
}

pub async fn write(to: &mut (impl AsyncWrite + Unpin), f: &Frame) -> Result<()> {
    let (kind, body) = match f {
        Frame::Packet(p) => (0u8, p.clone()),
        Frame::Line(l) => (1, [l.answer.as_micros() as u64, l.sent, l.lost].iter().flat_map(|n| n.to_be_bytes()).collect()),
        Frame::Home(a) => (2, a.iter().take(MOST / 16).flat_map(|a| six(*a).octets()).collect()),
    };
    if body.len() > MOST {
        return Err(ErrorKind::InvalidInput.into());
    }
    let mut b = Vec::with_capacity(3 + body.len());
    b.push(kind);
    b.extend_from_slice(&(body.len() as u16).to_be_bytes());
    b.extend_from_slice(&body);
    to.write_all(&b).await
}

pub async fn read(from: &mut (impl AsyncRead + Unpin)) -> Result<Frame> {
    let bad = || Error::from(ErrorKind::InvalidData);
    let (kind, n) = (from.read_u8().await?, from.read_u16().await? as usize);
    if n > MOST {
        return Err(bad());
    }
    let mut b = vec![0; n];
    from.read_exact(&mut b).await?;
    Ok(match kind {
        0 => Frame::Packet(b.into()),
        1 if n == 24 => {
            let at = |i: usize| u64::from_be_bytes(b[i * 8..i * 8 + 8].try_into().expect("eight"));
            Frame::Line(Line { answer: Duration::from_micros(at(0)), sent: at(1), lost: at(2) })
        }
        2 if n % 16 == 0 => Frame::Home(b.as_chunks::<16>().0.iter().map(|a| IpAddr::V6(Ipv6Addr::from(*a)).to_canonical()).collect()),
        _ => return Err(bad()),
    })
}

fn six(a: IpAddr) -> Ipv6Addr {
    match a {
        IpAddr::V4(a) => a.to_ipv6_mapped(),
        IpAddr::V6(a) => a,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn each_frame_comes_back_as_it_was_and_no_other_is_read() {
        let all = [
            Frame::Packet(vec![7; 1280].into()),
            Frame::Line(Line { answer: Duration::from_micros(1234), sent: 5, lost: 6 }),
            Frame::Home(vec!["203.0.113.9".parse().unwrap(), "2a02::1".parse().unwrap()]),
        ];
        let mut b = vec![];
        for f in &all {
            write(&mut b, f).await.unwrap();
        }
        let mut r = &b[..];
        for f in &all {
            assert_eq!(&read(&mut r).await.unwrap(), f);
        }
        for bad in [&[0u8, 9, 0][..], &[1, 0, 1, 0], &[2, 0, 3, 0, 0, 0], &[3, 0, 0], &[0, 0, 9, 1]] {
            assert!(read(&mut &bad[..]).await.is_err(), "{bad:?}");
        }
        assert!(write(&mut b, &Frame::Packet(vec![0; MOST + 1].into())).await.is_err());
    }
}

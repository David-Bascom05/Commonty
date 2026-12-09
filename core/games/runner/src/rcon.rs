//! Valve's Source RCON, as Minecraft, Factorio, Palworld and Source games
//! speak it. The runner talks to the game on the VM's own loopback only; the
//! port is never on the network (games.md, Running a server).
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::time::Duration;

const AUTH: i32 = 3;
const EXEC: i32 = 2;
const RESPONSE: i32 = 0;
// a packet's body is at most 4096 bytes in the protocol; games stay well under
const MAX_PACKET: i32 = 4096 + 10 + 4096;

pub struct Rcon {
    stream: TcpStream,
    next: i32,
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    WrongPassword,
    Protocol(&'static str),
}

impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "rcon: {e}"),
            Error::WrongPassword => f.write_str("rcon: the game refused the password"),
            Error::Protocol(w) => write!(f, "rcon: {w}"),
        }
    }
}

fn write_packet(s: &mut TcpStream, id: i32, kind: i32, body: &str) -> Result<(), Error> {
    if body.len() > 4000 || body.contains('\0') {
        return Err(Error::Protocol("a command too long, or with a NUL in it"));
    }
    let mut p = Vec::with_capacity(body.len() + 14);
    p.extend_from_slice(&((body.len() + 10) as i32).to_le_bytes());
    p.extend_from_slice(&id.to_le_bytes());
    p.extend_from_slice(&kind.to_le_bytes());
    p.extend_from_slice(body.as_bytes());
    p.extend_from_slice(&[0, 0]);
    s.write_all(&p)?;
    Ok(())
}

fn read_packet(s: &mut TcpStream) -> Result<(i32, i32, String), Error> {
    let mut n = [0u8; 4];
    s.read_exact(&mut n)?;
    let len = i32::from_le_bytes(n);
    if !(10..=MAX_PACKET).contains(&len) {
        return Err(Error::Protocol("a packet of a size the protocol does not have"));
    }
    let mut b = vec![0u8; len as usize];
    s.read_exact(&mut b)?;
    let id = i32::from_le_bytes(b[0..4].try_into().unwrap());
    let kind = i32::from_le_bytes(b[4..8].try_into().unwrap());
    let body = &b[8..b.len() - 2];
    let body = body.split(|&c| c == 0).next().unwrap_or_default();
    Ok((id, kind, String::from_utf8_lossy(body).into_owned()))
}

impl Rcon {
    /// Only a loopback address: a game's RCON is never reached over the network.
    pub fn connect(addr: SocketAddr, password: &str, timeout: Duration) -> Result<Rcon, Error> {
        if !addr.ip().is_loopback() {
            return Err(Error::Protocol("RCON is only spoken on the VM's loopback"));
        }
        let mut stream = TcpStream::connect_timeout(&addr, timeout)?;
        stream.set_read_timeout(Some(timeout))?;
        stream.set_write_timeout(Some(timeout))?;
        write_packet(&mut stream, 1, AUTH, password)?;
        // some servers send an empty RESPONSE first, then the AUTH_RESPONSE (kind 2)
        loop {
            let (id, kind, _) = read_packet(&mut stream)?;
            if kind == RESPONSE {
                continue;
            }
            if id == -1 {
                return Err(Error::WrongPassword);
            }
            if id == 1 {
                return Ok(Rcon { stream, next: 2 });
            }
            return Err(Error::Protocol("an answer to a request not made"));
        }
    }

    /// Run one command; a long answer split over packets is joined, ended by
    /// an empty command's echo (the usual trick, which every one of ours answers).
    pub fn command(&mut self, cmd: &str) -> Result<String, Error> {
        let id = self.next;
        let end = self.next + 1;
        self.next += 2;
        write_packet(&mut self.stream, id, EXEC, cmd)?;
        write_packet(&mut self.stream, end, RESPONSE, "")?;
        let mut out = String::new();
        loop {
            let (got, kind, body) = match read_packet(&mut self.stream) {
                Ok(p) => p,
                // a game that never echoes the second request: what came is the answer
                Err(Error::Io(e)) if !out.is_empty() && matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(out),
                Err(e) => return Err(e),
            };
            if got == end {
                return Ok(out);
            }
            if got == id && kind == RESPONSE {
                out.push_str(&body);
                if out.len() > 1 << 20 {
                    return Err(Error::Protocol("an answer over a megabyte"));
                }
            }
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::net::TcpListener;

    /// A game's RCON for tests: the password, then each command's answer from `answer`.
    pub fn serve(password: &'static str, answer: fn(&str) -> String) -> SocketAddr {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut s = s.unwrap();
                std::thread::spawn(move || {
                    while let Ok((id, kind, body)) = read_packet(&mut s) {
                        match kind {
                            AUTH => {
                                write_packet(&mut s, id, RESPONSE, "").unwrap();
                                write_packet(&mut s, if body == password { id } else { -1 }, EXEC, "").unwrap();
                            }
                            EXEC => {
                                let a = answer(&body);
                                // answers longer than a packet come in pieces
                                for chunk in a.as_bytes().chunks(1000) {
                                    write_packet(&mut s, id, RESPONSE, std::str::from_utf8(chunk).unwrap()).unwrap();
                                }
                            }
                            _ => write_packet(&mut s, id, RESPONSE, "").unwrap(),
                        }
                    }
                });
            }
        });
        addr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(cmd: &str) -> String {
        match cmd {
            "list" => "There are 2 of a max of 20 players online: sam, ana".into(),
            "long" => "x".repeat(3500),
            other => format!("Unknown command: {other}"),
        }
    }

    #[test]
    fn commands_and_long_answers() {
        let addr = fake::serve("pw", answer);
        let mut r = Rcon::connect(addr, "pw", Duration::from_secs(5)).unwrap();
        assert_eq!(r.command("list").unwrap(), answer("list"));
        assert_eq!(r.command("long").unwrap().len(), 3500);
        assert!(r.command("a\0b").is_err());
    }

    #[test]
    fn a_wrong_password_and_a_remote_address_are_refused() {
        let addr = fake::serve("pw", answer);
        assert!(matches!(Rcon::connect(addr, "nope", Duration::from_secs(5)), Err(Error::WrongPassword)));
        let remote: SocketAddr = "192.0.2.1:25575".parse().unwrap();
        assert!(matches!(Rcon::connect(remote, "pw", Duration::from_secs(1)), Err(Error::Protocol(_))));
    }
}

//! Who is on, from the query most Steam games answer (A2S, one UDP packet a
//! question): the count, and the names of those the game gives. Asked of the
//! game on this VM's own loopback; what comes back is the game's word, so it
//! is read as anything from outside is.
use commonty_games_core::catalogue::Game;
use commonty_games_core::settings::Env;
use std::net::{Ipv4Addr, UdpSocket};
use std::time::Duration;

const WAIT: Duration = Duration::from_millis(700);
const INFO: &[u8] = b"\xff\xff\xff\xffTSource Engine Query\0";
const PLAYER: u8 = b'U';
/// names shown at most
const MOST: usize = 128;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Online {
    pub on: u32,
    pub names: Vec<String>,
}

/// The ports a game may answer on, likeliest first: the one its egg names for
/// it, else its own and the next, where Steam's library puts it.
pub fn ports(game: &Game, env: &Env) -> Vec<u16> {
    let at = |var: &str, or: u16| env.get(var).and_then(|v| v.trim().parse().ok()).unwrap_or(or);
    let mut out: Vec<u16> = game.ports.iter().filter(|(k, _)| k.ends_with("QUERY_PORT")).map(|(k, p)| at(k, *p)).collect();
    if let Some(p) = game.ports.get("SERVER_PORT").map(|p| at("SERVER_PORT", *p)) {
        out.extend([p, p.saturating_add(1)]);
    }
    let mut seen = std::collections::BTreeSet::new();
    out.retain(|p| *p != 0 && seen.insert(*p));
    out
}

/// What the game on `port` says, or None where nothing answers in that shape
pub fn ask(port: u16) -> Option<Online> {
    let s = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).ok()?;
    s.connect((Ipv4Addr::LOCALHOST, port)).ok()?;
    s.set_read_timeout(Some(WAIT)).ok()?;
    let mut info = told(&s, |c| [INFO, c].concat(), &[])?;
    if info.first() != Some(&b'I') {
        return None;
    }
    let on = count(info.split_off(1))?;
    // the names are extra: a game may keep them to itself
    let names = told(&s, |c| [b"\xff\xff\xff\xff".as_slice(), &[PLAYER], c].concat(), &[0xff; 4]).map(|a| names(&a)).unwrap_or_default();
    Some(Online { on, names })
}

// one question, asked again with the number the game wants to see back
fn told(s: &UdpSocket, question: impl Fn(&[u8]) -> Vec<u8>, first: &[u8]) -> Option<Vec<u8>> {
    let mut with = first.to_vec();
    let mut buf = [0u8; 4096];
    for _ in 0..3 {
        s.send(&question(&with)).ok()?;
        let n = s.recv(&mut buf).ok()?;
        let a = buf[..n].strip_prefix(b"\xff\xff\xff\xff")?;
        match a {
            [b'A', number @ ..] if number.len() >= 4 => with = number[..4].to_vec(),
            _ => return Some(a.to_vec()),
        }
    }
    None
}

fn text(b: &[u8]) -> Option<(&[u8], &[u8])> {
    let end = b.iter().position(|c| *c == 0)?;
    Some((&b[..end], &b[end + 1..]))
}

// protocol, then name, map, folder and game, an id of two bytes, the players.
// Bots are counted with them by some games and not by others, so they are
// left in: a server is never told empty while someone plays
fn count(info: Vec<u8>) -> Option<u32> {
    let mut b = info.get(1..)?;
    for _ in 0..4 {
        b = text(b)?.1;
    }
    b.get(2).map(|n| u32::from(*n))
}

// 'D', how many, then each: a number, the name, a score and the time, 4 bytes each
fn names(a: &[u8]) -> Vec<String> {
    let mut out = vec![];
    let Some(mut b) = a.strip_prefix(b"D").and_then(|b| b.get(1..)) else { return out };
    while out.len() < MOST {
        let Some((name, rest)) = b.get(1..).and_then(text) else { break };
        let Some(next) = rest.get(8..) else { break };
        // one still connecting has no name yet
        let name: String = String::from_utf8_lossy(name).chars().filter(|c| !c.is_control()).take(64).collect();
        if !name.trim().is_empty() {
            out.push(name.trim().to_string());
        }
        b = next;
    }
    out
}

/// A game that answers, for tests: `on` counted, `names` given, each question
/// answered with a number first
#[cfg(test)]
pub mod fake {
    use std::net::UdpSocket;
    use std::sync::{Arc, Mutex};

    pub fn serve(state: Arc<Mutex<(u8, Vec<&'static str>)>>) -> u16 {
        let s = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = s.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let mut b = [0u8; 1500];
            while let Ok((n, from)) = s.recv_from(&mut b) {
                let q = &b[..n];
                let (on, names) = state.lock().unwrap().clone();
                let head = b"\xff\xff\xff\xff".to_vec();
                let a = if !q.ends_with(b"\x01\x02\x03\x04") {
                    [head, b"A\x01\x02\x03\x04".to_vec()].concat()
                } else if q[4] == b'T' {
                    [head, b"I\x11A hall\0map\0dir\0Game\0\x00\x00".to_vec(), vec![on, 10, 0]].concat()
                } else {
                    let each = names.iter().flat_map(|n| [&[0u8], n.as_bytes(), &[0], &[0; 8]].concat()).collect();
                    [head, vec![b'D', names.len() as u8], each].concat()
                };
                let _ = s.send_to(&a, from);
            }
        });
        port
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use commonty_games_core::catalogue::bundled;
    use std::sync::{Arc, Mutex};

    #[test]
    fn a_game_that_answers_is_counted_with_the_names_it_gives() {
        let port = fake::serve(Arc::new(Mutex::new((3, vec!["ana", "", "Big \u{7}Al"]))));
        assert_eq!(ask(port), Some(Online { on: 3, names: vec!["ana".into(), "Big Al".into()] }));
        let empty = fake::serve(Arc::new(Mutex::new((0, vec![]))));
        assert_eq!(ask(empty), Some(Online { on: 0, names: vec![] }));
    }

    #[test]
    fn what_is_no_answer_is_no_count() {
        // nothing there, and something else there
        let free = UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(ask(free), None);
        for odd in [&b""[..], b"hello", b"\xff\xff\xff\xffI", b"\xff\xff\xff\xffI\x11name\0map\0dir\0game\0\0", b"\xff\xff\xff\xffA\x01"] {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            let port = s.local_addr().unwrap().port();
            std::thread::spawn(move || {
                let mut b = [0u8; 99];
                while let Ok((_, from)) = s.recv_from(&mut b) {
                    let _ = s.send_to(odd, from);
                }
            });
            assert_eq!(ask(port), None, "{odd:?}");
        }
        assert_eq!(names(b"D\x05\x00ana\0\0\0"), Vec::<String>::new(), "cut short");
    }

    #[test]
    fn the_port_the_owner_set_is_asked_first() {
        let c = bundled();
        let env = |s: &[(&str, &str)]| s.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Env>();
        assert_eq!(ports(c.game("rust").unwrap(), &env(&[("QUERY_PORT", "30000")])), [30000, 28015, 28016]);
        assert_eq!(ports(c.game("valheim").unwrap(), &env(&[])), [2456, 2457]);
    }
}

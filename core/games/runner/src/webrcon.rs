//! Rust's RCON: a websocket at ws://host:port/password, a command and its
//! answer each a small JSON text with the same number. As in rcon.rs, only on
//! the VM's own loopback.
use serde_json::{json, Value};
use std::net::{SocketAddr, TcpStream};
use std::time::{Duration, Instant};
use tungstenite::Message;

// the game's own lines come numbered 0 and below
const OURS: i64 = 1001;

/// The port and password of the websocket a startup line opens; None where it
/// opens none
pub fn named<'a>(startup: &str, env: &'a commonty_games_core::settings::Env) -> Option<(u16, &'a str)> {
    let words: Vec<&str> = startup.split_whitespace().collect();
    let after = |w: &str| words.iter().position(|x| *x == w).and_then(|i| words.get(i + 1)).map(|v| v.trim_matches('"'));
    let var = |w: &str| env.get(after(w)?.strip_prefix("{{")?.strip_suffix("}}")?).map(String::as_str);
    after("+rcon.web").filter(|v| ["true", "1"].contains(v))?;
    Some((var("+rcon.port")?.parse().ok()?, var("+rcon.password")?))
}

/// One command, with the game's answer: empty where it says none within
/// `wait`, or ends on it
pub fn command(addr: SocketAddr, password: &str, line: &str, wait: Duration) -> Result<String, String> {
    if !addr.ip().is_loopback() {
        return Err("RCON is only spoken on the VM's loopback".into());
    }
    // the runner makes it of letters and digits; one that would be another path is none
    if password.is_empty() || !password.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err("rcon: no password".into());
    }
    let until = Instant::now() + wait;
    let odd = |e: &dyn std::fmt::Display| format!("rcon: {e}");
    let s = TcpStream::connect_timeout(&addr, wait).map_err(|e| odd(&e))?;
    s.set_read_timeout(Some(wait)).and_then(|_| s.set_write_timeout(Some(wait))).map_err(|e| odd(&e))?;
    // the address is not said back: it holds the password
    let (mut ws, _) = tungstenite::client(format!("ws://{addr}/{password}"), s).map_err(|_| "rcon: the game does not take commands yet")?;
    // a wrong password is a socket closed at once, not an answer
    ws.send(Message::text(json!({"Identifier": OURS, "Message": line, "Name": "Commonty"}).to_string())).map_err(|e| odd(&e))?;
    let mut heard = false;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(String::new());
        }
        ws.get_ref().set_read_timeout(Some(left)).map_err(|e| odd(&e))?;
        match ws.read() {
            Ok(Message::Text(t)) => {
                heard = true;
                let v: Value = serde_json::from_str(t.as_str()).unwrap_or_default();
                if v["Identifier"] == OURS {
                    return Ok(v["Message"].as_str().unwrap_or_default().to_string());
                }
            }
            Ok(Message::Close(why)) if !heard && why.as_ref().is_none_or(|w| u16::from(w.code) == 1000) && line != "quit" => return Err("rcon: the game refused the password".into()),
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(String::new()),
            // it ended on the command
            Err(_) => return Ok(String::new()),
        }
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    /// A game's websocket for tests: what it was told, each answered between
    /// its own lines but for `quit`, on which it ends
    pub fn serve(password: &'static str) -> (SocketAddr, Receiver<String>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let mut path = String::new();
                #[allow(clippy::result_large_err)]
                let Ok(mut ws) = tungstenite::accept_hdr(s.unwrap(), |r: &tungstenite::handshake::server::Request, a| {
                    path = r.uri().path().to_string();
                    Ok(a)
                }) else { continue };
                if path != format!("/{password}") {
                    let _ = ws.close(None);
                    let _ = ws.read();
                    continue;
                }
                while let Ok(Message::Text(t)) = ws.read() {
                    let v: Value = serde_json::from_str(t.as_str()).unwrap();
                    let line = v["Message"].as_str().unwrap().to_string();
                    tx.send(line.clone()).unwrap();
                    if line == "quit" {
                        break;
                    }
                    for (n, m) in [(json!(-1), "[CHAT] hello".to_string()), (v["Identifier"].clone(), format!("did {line}"))] {
                        ws.send(Message::text(json!({"Identifier": n, "Message": m, "Type": "Generic"}).to_string())).unwrap();
                    }
                }
            }
        });
        (addr, rx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_has_its_own_answer() {
        let (addr, told) = fake::serve("pw");
        let wait = Duration::from_secs(5);
        assert_eq!(command(addr, "pw", "say hi", wait).unwrap(), "did say hi");
        assert_eq!(command(addr, "pw", "quit", wait).unwrap(), "");
        assert_eq!(told.iter().take(2).collect::<Vec<_>>(), ["say hi", "quit"]);
        assert!(command(addr, "nope", "say hi", wait).is_err());
        assert!(command(addr, "", "say hi", wait).is_err() && command(addr, "a/b", "say hi", wait).is_err());
        assert!(command("192.0.2.1:28016".parse().unwrap(), "pw", "say hi", wait).unwrap_err().contains("loopback"));
    }

    // only Rust's start lines open one, on the port and password they name
    #[test]
    fn a_games_websocket_is_named_by_its_start_line() {
        let c = commonty_games_core::catalogue::bundled();
        let env = [("RCON_PORT", "28016"), ("RCON_PASS", "pw")].map(|(k, v)| (k.to_string(), v.to_string())).into();
        let has: Vec<&str> = c.games.iter().filter(|g| named(&g.recipe.startup, &env) == Some((28016, "pw"))).map(|g| g.id.as_str()).collect();
        assert_eq!(has, ["rust", "rust-autowipe", "rust-staging"]);
        assert_eq!(named("./x +rcon.web false +rcon.port {{RCON_PORT}} +rcon.password {{RCON_PASS}}", &env), None);
        assert_eq!(named("./x +rcon.port {{RCON_PORT}} +rcon.web", &env), None);
    }

    // a game that is not up yet, and one that takes the line and says nothing
    #[test]
    fn no_game_and_no_answer_are_told_apart() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            let mut ws = tungstenite::accept(l.accept().unwrap().0).unwrap();
            let _ = ws.read();
            std::thread::sleep(Duration::from_secs(5));
        });
        assert_eq!(command(addr, "pw", "say hi", Duration::from_millis(500)).unwrap(), "");
        let gone = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        assert!(command(gone, "pw", "say hi", Duration::from_millis(500)).is_err());
    }
}

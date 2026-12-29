//! A computer's desktop (docs/design/compute.md, A desktop). Its owner's own
//! login runs `desktop.sh` there: it installs the desktop, says how far that
//! is, and joins the login's input and output to the screen, which is a
//! socket in the owner's own folder on the computer. Nothing listens at a
//! port, there or here, so no other program and nobody on a network reaches
//! it; the box carries SSH and sees no more.
//!
//! An open screen is held as a terminal is (terminal.rs): what it sends waits
//! for the page, and a lock ends it. What runs on the desktop goes on.
use crate::keys::{words, Login};
use crate::terminal::{held_by, One, Typing};
use serde_json::{json, Value};
use std::os::fd::{AsRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::os::unix::process::CommandExt;
use std::process::Stdio;
use std::sync::Arc;

const SCRIPT: &str = include_str!("desktop.sh");

fn doing(what: &str) -> String {
    format!("set -- {what}\n{SCRIPT}")
}

/// What the computer says of its desktop, read as from a stranger
pub fn state(said: &str) -> Result<Value, String> {
    let line = said.lines().next().unwrap_or("").trim();
    Ok(match line.split_once(' ').unwrap_or((line, "")) {
        (state @ ("none" | "installing" | "ready"), "") => json!({ "state": state }),
        ("failed", why) => json!({ "state": "failed", "why": why.chars().filter(|c| !c.is_control()).take(200).collect::<String>() }),
        _ => return Err("it does not say whether it has a desktop".into()),
    })
}

/// `state`; `install`, which goes on there by itself; or `end`
pub fn told(login: Login, what: &str) -> Result<Value, String> {
    let said = login.said(&doing(what)).map_err(words)?;
    if what == "end" { Ok(Value::Null) } else { state(&said) }
}

// whether anything came, left to be read
fn came(s: &UnixStream) -> bool {
    let mut b = [0u8; 1];
    // SAFETY: an open socket, and one byte that outlives the call
    unsafe { libc::recv(s.as_raw_fd(), b.as_mut_ptr().cast(), 1, libc::MSG_PEEK | libc::MSG_DONTWAIT) == 1 }
}

/// Its screen, started where it is not on: back once it greeted
pub fn open(mut login: Login) -> Result<(Arc<One>, Typing), String> {
    let (ours, theirs) = UnixStream::pair().map_err(|e| e.to_string())?;
    let end = |s: UnixStream| Stdio::from(OwnedFd::from(s));
    let into = end(theirs.try_clone().map_err(|e| e.to_string())?);
    // ended as a group, as every program at a terminal is
    login.ssh.process_group(0);
    let mut greeted = false;
    let mut child = login.fed(&[], Some(&doing("open")), Some(into), end(theirs), &mut || {
        greeted = came(&ours);
        greeted
    }).map_err(words)?;
    if !greeted {
        return Err(words(crate::keys::why(&mut child)));
    }
    held_by(std::fs::File::from(OwnedFd::from(ours)), child).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::between_port;
    use ed25519_dalek::SigningKey;
    use std::process::Command;
    use std::time::{Duration, Instant};

    #[test]
    fn what_it_says_is_read_as_a_strangers() {
        let is = |said: &str| state(said).map(|v| v.to_string());
        assert_eq!(is("ready\n").unwrap(), r#"{"state":"ready"}"#);
        assert_eq!(is("none").unwrap(), r#"{"state":"none"}"#);
        assert_eq!(state("failed E: no \u{1b}[31mspace\nready").unwrap(), json!({ "state": "failed", "why": "E: no [31mspace" }));
        assert_eq!(state(&format!("failed {}", "x".repeat(4000))).unwrap()["why"].as_str().unwrap().len(), 200);
        for said in ["", "bash: line 1: sudo", "ready or not", "installing\u{7}"] {
            assert!(state(said).is_err(), "{said}");
        }
    }

    #[test]
    fn the_script_is_one_a_shell_reads_and_opens_no_port() {
        for what in ["state", "install", "open", "end"] {
            assert!(Command::new("sh").args(["-n", "-c", &doing(what)]).status().unwrap().success());
        }
        for must in ["-rfbport -1", "-nolisten tcp", "-nolisten local", "-rfbunixmode 0600", "-auth "] {
            assert!(SCRIPT.contains(must), "{must}");
        }
    }

    // on a computer with a desktop, named as `dana@127.0.0.1:2222` with the
    // seed of a key it lets in, in hex: its state, its screen's greeting and
    // answer, and a lock's end of it, after which it is still on
    #[test]
    fn a_screen_is_opened_answers_and_ends_with_the_lock() {
        let (Ok(at), Ok(seed)) = (std::env::var("COMMONTY_DESKTOP_AT"), std::env::var("COMMONTY_DESKTOP_KEY")) else {
            eprintln!("skipped: no computer named");
            return;
        };
        let (user, at) = at.split_once('@').unwrap();
        let mut key = [0u8; 32];
        hex::decode_to_slice(seed, &mut key).unwrap();
        let keys = [SigningKey::from_bytes(&key)];
        let (host, port) = at.rsplit_once(':').unwrap();
        let (host, port) = (host.to_string(), port.parse().unwrap());
        let carry = |s: std::net::TcpStream| {
            let host = host.clone();
            std::thread::spawn(move || between_port(s, &host, port));
        };
        let login = || Login { ssh: Command::new("ssh"), user, keys: &keys, carry: &carry };
        assert_eq!(told(login(), "state").unwrap()["state"], "ready");
        for _ in 0..2 {
            let (one, typing) = open(login()).unwrap();
            std::thread::spawn(move || typing.run());
            let o = one.clone();
            let reads = std::thread::spawn(move || o.read(|| {}));
            let until = |n: usize| {
                let (from, mut all) = (Instant::now(), vec![]);
                while all.len() < n {
                    all.extend(one.take().data);
                    assert!(from.elapsed() < Duration::from_secs(20), "{all:?}");
                    std::thread::sleep(Duration::from_millis(5));
                }
                all
            };
            assert_eq!(until(12), b"RFB 003.008\n");
            one.typed(b"RFB 003.008\n".to_vec()).unwrap();
            assert_eq!(until(2), [1, 1], "no password: only its owner's login is here");
            let mut all = crate::terminal::Terminals::default();
            all.add(&one).unwrap();
            drop(all);
            reads.join().unwrap();
        }
        assert_eq!(told(login(), "end").unwrap(), Value::Null);
    }
}

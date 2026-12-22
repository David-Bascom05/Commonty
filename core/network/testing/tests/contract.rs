//! What commonty-privnet promises the private network's VM test
//! (tests/network): `issue` writes the networks' ids as "<label>-<Kind> <hex>"
//! lines before it says "issued", whether or not a box listens yet; anything
//! else prints its usage and nothing on stdout.

use commonty_network::addr::NetId;
use std::collections::HashMap;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

const PRIVNET: &str = env!("CARGO_BIN_EXE_commonty-privnet");

struct Running(Child);

impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("privnet-contract-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    d
}

#[test]
fn an_unknown_part_prints_its_usage_and_nothing_else() {
    for args in [&[][..], &["nope"][..]] {
        let out = Command::new(PRIVNET).args(args).output().unwrap();
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains("privnet relay|issue|"));
    }
}

#[test]
fn issue_names_every_network_before_it_says_issued() {
    let dir = scratch("issue");
    // no box listens on this socket: what is told is dropped, never a failure
    let sock = dir.join("feed.sock");
    let mut child = Command::new(PRIVNET).arg("issue").arg(&sock).arg(&dir).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().unwrap();
    let out = child.stdout.take().unwrap();
    let _running = Running(child);
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            let _ = tx.send(line);
        }
    });
    let n: usize = loop {
        let line = rx.recv_timeout(Duration::from_secs(60)).expect("issue never said issued");
        if let Some(n) = line.strip_prefix("issued ") {
            break n.parse().unwrap();
        }
    };
    assert!(n > 0);
    let ids = std::fs::read_to_string(dir.join("ids")).unwrap();
    let mut by_name = HashMap::new();
    for line in ids.lines() {
        let (name, hex_id) = line.split_once(' ').unwrap();
        let mut id = [0u8; 32];
        hex::decode_to_slice(hex_id, &mut id).unwrap();
        assert!(by_name.insert(name.to_string(), NetId(id)).is_none(), "{name} twice");
    }
    for name in ["alice-Member", "bob-Member", "acme-Org"] {
        assert!(by_name.contains_key(name), "{name} missing from {ids}");
    }
    assert!(by_name.keys().any(|k| k.ends_with("-Game")), "no game network in {ids}");
    let distinct: std::collections::HashSet<_> = by_name.values().collect();
    assert_eq!(distinct.len(), by_name.len(), "every network its own id");
    let _ = std::fs::remove_dir_all(&dir);
}

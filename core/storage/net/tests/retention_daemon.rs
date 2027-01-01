// The retention daemon itself, on a socket, with the test's own time
// authorities: signed time is moved on by months and no clock of the box's is
// touched.
#![cfg(target_os = "linux")]
use commonty_storage::boxes::{DirStore, PieceStore};
use commonty_storage::time_evidence::fake;
use std::net::UdpSocket;
use std::process::{Child, Command};
use std::sync::{atomic::{AtomicU64, Ordering}, Arc};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const SEED: u8 = 61;

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()
}

// the nonce of a Roughtime request: a tag table after 12 bytes of frame
fn nonce(packet: &[u8]) -> Option<[u8; 32]> {
    let body = packet.get(12..)?;
    let at = |i: usize| Some(u32::from_le_bytes(body.get(i..i + 4)?.try_into().ok()?) as usize);
    let n = at(0)?;
    let data = body.get(n * 8..)?;
    let i = (0..n).find(|i| body.get(n * 4 + 4 * i..n * 4 + 4 * i + 4) == Some(b"NONC"))?;
    let start = if i == 0 { 0 } else { at(4 * i)? };
    data.get(start..start + 32)?.try_into().ok()
}

struct Daemon(Child);
impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

// as the daemon gets to it: by what has happened, however loaded the machine
fn until(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < end, "the daemon never {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg_attr(not(feature = "home-loss-protection"), ignore = "home-loss protection is off in this build (commonty-storage src/protection.rs)")]
#[test]
fn the_daemon_reclaims_what_signed_time_has_made_due() {
    let ahead = Arc::new(AtomicU64::new(0));
    let asked = Arc::new(AtomicU64::new(0));
    let mut policy = fake::policy(SEED);
    for (i, authority) in policy.authorities.iter_mut().enumerate() {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        authority.address = socket.local_addr().unwrap().to_string();
        let (ahead, asked) = (ahead.clone(), asked.clone());
        std::thread::spawn(move || loop {
            let mut packet = [0; 2048];
            let Ok((n, from)) = socket.recv_from(&mut packet) else { break };
            let Some(nonce) = nonce(&packet[..n]) else { continue };
            asked.fetch_add(1, Ordering::SeqCst);
            let evidence = fake::evidence(SEED, &nonce, now() + ahead.load(Ordering::SeqCst));
            let _ = socket.send_to(&evidence.replies[i].packet, from);
        });
    }
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let socket = dir.path().join("retention.sock");
    let config = dir.path().join("box.json");
    let settings = serde_json::json!({
        "listen": "127.0.0.1:0", "data": data, "retention_socket": socket, "name": "test", "key_file": dir.path().join("key"),
        "retention_time_policy": policy, "retention_poll_every": 1, "retention_reserve_bytes": 0,
    });
    std::fs::write(&config, settings.to_string()).unwrap();
    let _daemon = Daemon(Command::new(env!("CARGO_BIN_EXE_commonty-retention")).arg("--config").arg(&config).arg("serve").spawn().unwrap());
    until("listened", || std::os::unix::net::UnixStream::connect(&socket).is_ok());
    let store = DirStore::remote(dir.path(), &socket, 0);
    let kept = |name: &str| !store.retained_versions_for_name(name).unwrap().is_empty();

    store.put("o/a/first", b"deleted first").unwrap();
    store.delete("o/a/first").unwrap();
    until("asked the time of the deletion", || asked.load(Ordering::SeqCst) >= 3);
    assert!(kept("o/a/first"));
    // 91 days on by signed time; the daemon sees it at the next deletion
    ahead.store(91 * 86400, Ordering::SeqCst);
    store.put("o/a/second", b"deleted later").unwrap();
    store.delete("o/a/second").unwrap();
    until("reclaimed what was due", || !kept("o/a/first"));
    assert!(kept("o/a/second"), "went before its 90 days");
}

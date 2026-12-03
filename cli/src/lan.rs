//! Finding a machine on the local network: an installer that knows a ticket of
//! ours, or a box whose host key we already hold
use anyhow::{bail, Context, Result};
use hmac::{Hmac, Mac};
use serde::Deserialize;
use sha2::Sha256;
use std::collections::BTreeSet;
use std::io::Write;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

#[derive(Deserialize)]
struct Interface {
    #[serde(default)]
    addr_info: Vec<Address>,
}

#[derive(Deserialize)]
struct Address {
    local: Ipv4Addr,
    prefixlen: u8,
    #[serde(default)]
    scope: String,
}

/// Every other address on the networks this machine is on. A larger network is
/// searched only around our own address, and a point-to-point link not at all
pub fn neighbours(ip_json: &str) -> Result<Vec<Ipv4Addr>> {
    let interfaces: Vec<Interface> = serde_json::from_str(ip_json).context("ip's answer")?;
    let mut out = BTreeSet::new();
    let mut ours = BTreeSet::new();
    for a in interfaces.iter().flat_map(|i| &i.addr_info) {
        if a.scope != "global" || a.prefixlen >= 31 {
            continue;
        }
        ours.insert(a.local);
        let prefix = a.prefixlen.max(24);
        let mask = u32::MAX << (32 - prefix);
        let base = u32::from(a.local) & mask;
        for host in 1..(!mask) {
            out.insert(Ipv4Addr::from(base + host));
        }
    }
    Ok(out.difference(&ours).copied().collect())
}

/// Which of the neighbours answer on SSH's port, `first` before the rest
pub fn listening(first: Option<&str>) -> Result<Vec<String>> {
    let ip = Command::new("ip")
        .args(["-j", "-4", "addr", "show"])
        .output()
        .context("running ip")?;
    let all = neighbours(&String::from_utf8(ip.stdout)?)?;
    let mut found: Vec<String> = std::thread::scope(|scope| {
        let tries: Vec<_> = all
            .iter()
            .map(|a| {
                scope.spawn(move || {
                    let at = SocketAddr::new(IpAddr::V4(*a), 22);
                    TcpStream::connect_timeout(&at, Duration::from_millis(700))
                        .ok()
                        .map(|_| a.to_string())
                })
            })
            .collect();
        tries.into_iter().filter_map(|t| t.join().ok()?).collect()
    });
    found.sort_by_key(|a| Some(a.as_str()) != first);
    Ok(found)
}

/// The known_hosts line for the host key a machine offers
pub fn host_line(address: &str) -> Option<String> {
    let scan = Command::new("ssh-keyscan")
        .args(["-T", "5", "-t", "ed25519", address])
        .stderr(Stdio::null())
        .output()
        .ok()?;
    let line = String::from_utf8(scan.stdout).ok()?;
    line.lines()
        .find(|l| l.contains(" ssh-ed25519 "))
        .map(str::to_string)
}

/// "ssh-ed25519 AAAA..." of a known_hosts line or a public key file
pub fn key_of(text: &str) -> Option<String> {
    let mut words = text.split_whitespace().skip_while(|w| *w != "ssh-ed25519");
    Some(format!("{} {}", words.next()?, words.next()?))
}

pub fn fingerprint(line: &str) -> Result<String> {
    let mut print = Command::new("ssh-keygen")
        .args(["-l", "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running ssh-keygen")?;
    print
        .stdin
        .take()
        .context("no stdin")?
        .write_all(line.as_bytes())?;
    let out = String::from_utf8(print.wait_with_output()?.stdout)?;
    match out.split_whitespace().nth(1) {
        Some(f) => Ok(f.to_string()),
        None => bail!("that is not a host key"),
    }
}

/// What an installer holding `ticket` answers for its host key
pub fn proves(ticket: &[u8], host_key: &str, proof: &str) -> bool {
    let Some(proof) = unhex(proof.trim()) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(ticket) else {
        return false;
    };
    mac.update(format!("commonty installer v1\n{host_key}").as_bytes());
    mac.verify_slice(&proof).is_ok()
}

pub fn unhex(text: &str) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).ok())
        .collect()
}

/// Ask a machine for its proof, holding it to the key it just offered
fn ask_proof(address: &str, line: &str, identity: Option<&str>, known: &Path) -> Option<String> {
    std::fs::write(known, format!("{line}\n")).ok()?;
    let mut ssh = Command::new("ssh");
    ssh.args(["-o", "BatchMode=yes", "-o", "ConnectTimeout=8"])
        .args(["-o", "StrictHostKeyChecking=yes", "-o"])
        .arg(format!("UserKnownHostsFile={}", known.display()));
    if let Some(identity) = identity {
        ssh.args(["-i", identity]);
    }
    let out = ssh
        .arg(format!("root@{address}"))
        .arg("cat /run/commonty-installer.proof")
        .stderr(Stdio::null())
        .output()
        .ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Installers on the network that hold one of our tickets: address and
/// fingerprint
pub fn installers(
    tickets: &[Vec<u8>],
    identity: Option<&str>,
    known: &Path,
) -> Result<Vec<(String, String)>> {
    let mut out = Vec::new();
    for address in listening(None)? {
        let Some(line) = host_line(&address) else {
            continue;
        };
        let Some(key) = key_of(&line) else { continue };
        let Some(proof) = ask_proof(&address, &line, identity, known) else {
            continue;
        };
        if tickets.iter().any(|t| proves(t, &key, &proof)) {
            out.push((address, fingerprint(&line)?));
        }
    }
    Ok(out)
}

/// Where the machine with this host key is now
pub fn with_key(key: &str, first: Option<&str>) -> Result<Option<(String, String)>> {
    for address in listening(first)? {
        if let Some(line) = host_line(&address) {
            if key_of(&line).as_deref() == Some(key) {
                return Ok(Some((address, fingerprint(&line)?)));
            }
        }
    }
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_are_the_local_network_without_us() {
        let ip = r#"[{"addr_info":[{"local":"127.0.0.1","prefixlen":8,"scope":"host"}]},
            {"addr_info":[{"local":"192.168.1.11","prefixlen":24,"scope":"global"}]},
            {"addr_info":[{"local":"100.64.0.3","prefixlen":32,"scope":"global"}]},
            {"addr_info":[{"local":"10.1.2.3","prefixlen":16,"scope":"global"}]}]"#;
        let all = neighbours(ip).unwrap();
        assert_eq!(all.len(), 253 + 253);
        assert!(all.contains(&"192.168.1.254".parse().unwrap()));
        assert!(all.contains(&"10.1.2.1".parse().unwrap()));
        assert!(!all.contains(&"192.168.1.11".parse().unwrap()));
        assert!(!all.contains(&"10.1.3.1".parse().unwrap()));
    }

    #[test]
    fn only_the_ticket_and_that_key_prove() {
        // openssl dgst -sha256 -mac HMAC, as the installer does it
        let ticket = unhex(&"0b".repeat(32)).unwrap();
        let key = "ssh-ed25519 AAAAexample";
        let mut mac = Hmac::<Sha256>::new_from_slice(&ticket).unwrap();
        mac.update(b"commonty installer v1\nssh-ed25519 AAAAexample");
        let proof: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert!(proves(&ticket, key, &format!("{proof}\n")));
        assert!(!proves(&ticket, "ssh-ed25519 AAAAother", &proof));
        assert!(!proves(&[0; 32], key, &proof));
        assert!(!proves(&ticket, key, ""));
        assert!(!proves(&ticket, key, &proof[..32]));
        assert_eq!(key_of("1.2.3.4 ssh-ed25519 AAAAexample").unwrap(), key);
    }
}

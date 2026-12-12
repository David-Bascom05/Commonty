//! Remote computers from the app (docs/design/compute.md, Remote computers):
//! made, listed, started, stopped, deleted to Trash, restored and purged
//! through the controller, each call signed by this device. The SSH key a
//! computer lets in is this device's own, made here and kept sealed to the
//! device key: its secret never leaves the app.
use crate::control::Control;
use crate::device::Device;
use ed25519_dalek::SigningKey;
use serde_json::{json, Value};
use zeroize::Zeroizing;

/// where the device's SSH key is kept, sealed to the device key
const SSH_KEY: &str = "computer-ssh-key";
const GIB: u64 = 1 << 30;

/// An Ed25519 public key in OpenSSH's one-line form
pub fn openssh_public(key: &[u8; 32]) -> String {
    use base64::Engine;
    let mut blob = Vec::with_capacity(51);
    for part in [b"ssh-ed25519".as_slice(), key.as_slice()] {
        blob.extend_from_slice(&(part.len() as u32).to_be_bytes());
        blob.extend_from_slice(part);
    }
    format!("ssh-ed25519 {}", base64::engine::general_purpose::STANDARD.encode(blob))
}

/// The member's login on their computers: their name as a Linux user, or
/// `member` when it makes none the box takes
pub fn login(username: &str) -> String {
    let mut u: String = commonty_control_worker::compute::label(username).chars().take(32).collect();
    while u.ends_with('-') {
        u.pop();
    }
    const TAKEN: &[&str] = &[
        "root", "daemon", "bin", "sys", "sync", "games", "man", "lp", "mail", "news", "uucp", "proxy", "backup", "list", "irc",
        "gnats", "nobody", "messagebus", "sshd", "syslog", "admin", "adm", "wheel", "sudo", "ubuntu", "debian", "fedora",
        "nixos", "operator", "ftp", "halt", "shutdown", "polkitd", "tss",
    ];
    let ok = u.bytes().next().is_some_and(|b| b.is_ascii_lowercase()) && !TAKEN.contains(&u.as_str()) && !u.starts_with("systemd-");
    if ok { u } else { "member".into() }
}

/// What the page sends to make one: sizes in whole cores and GiB
pub fn ask(id: &str, username: &str, key: &str, a: &Value) -> Result<Value, String> {
    let name = a["name"].as_str().unwrap_or("").trim().to_ascii_lowercase();
    let n = |k: &str, d: f64| a[k].as_f64().unwrap_or(d);
    let cores = n("cores", 1.0);
    let ask = json!({
        "id": id,
        "name": name,
        "os": a["os"].as_str().unwrap_or("nixos"),
        "cpuMillis": (cores * 1000.0).round() as u64,
        "memory": (n("memory", 2.0) * GIB as f64).round() as u64,
        "rootBytes": n("disk", 16.0).round() as u64 * GIB,
        "homeBytes": n("home", 8.0).round() as u64 * GIB,
        "where": if a["where"] == "mine" { "myHardwareOnly" } else { "any" },
        "user": login(username),
        "sshKeys": [key],
    });
    let parsed: commonty_control_worker::compute::Ask = serde_json::from_value(ask.clone()).map_err(|e| e.to_string())?;
    parsed.check()?;
    Ok(ask)
}

/// One computer as the page shows it: its state in a word, and how to
/// reach it
pub fn shown(c: &Value, username: &str) -> Value {
    let state = if c["purging"] == true {
        "purging"
    } else if c["trashed"].as_u64().unwrap_or(0) != 0 {
        "trash"
    } else if c["unmade"] == true || !c["failed"].as_str().unwrap_or("").is_empty() {
        "failed"
    } else {
        match (c["pending"].as_str(), c["running"] == true) {
            (Some("create" | "start" | "restore"), _) => "starting",
            (Some("stop" | "delete"), _) => "stopping",
            (_, true) => "running",
            _ => "stopped",
        }
    };
    let me = commonty_control_worker::compute::label(username);
    let name = c["name"].as_str().unwrap_or("");
    json!({
        "id": c["id"], "name": name, "os": c["os"], "box": c["box"],
        "cores": c["cpuMillis"].as_u64().unwrap_or(0) as f64 / 1000.0,
        "memory": c["memory"].as_u64().unwrap_or(0) / GIB,
        "state": state,
        "failed": c["failed"],
        "address": format!("{name}.{me}.internal"),
        "user": login(username),
    })
}

impl Device {
    /// This device's SSH key for its computers, made the first time
    fn ssh_key(&self) -> Result<SigningKey, String> {
        let key = self.with_client(|c| Ok(c.device_key()))?;
        if let Some(b) = self.ownership_open(key.as_ref(), SSH_KEY)? {
            let s: [u8; 32] = b.as_slice().try_into().map_err(|_| "the SSH key kept here is damaged")?;
            return Ok(SigningKey::from_bytes(&s));
        }
        let mut s = Zeroizing::new([0u8; 32]);
        getrandom::getrandom(s.as_mut()).map_err(|e| e.to_string())?;
        self.ownership_save(key.as_ref(), SSH_KEY, s.as_ref())?;
        Ok(SigningKey::from_bytes(&s))
    }

    fn username(&self) -> Result<String, String> {
        self.bound().filter(|b| !b.joining).map(|b| b.username).ok_or_else(|| "not signed in".into())
    }

    fn computer_call(&self, op: &str, payload: String) -> Result<Value, String> {
        let control = Control::from_fleet()?;
        let key = self.with_client(|c| Ok(c.device_key()))?;
        let device = hex::encode(key.public());
        let answer = control.call(&|m| key.sign(m), &device, op, payload)?;
        serde_json::from_str(&answer).map_err(|e| e.to_string())
    }

    /// The window's `computers` command
    pub fn computers(&self, action: &Value) -> Result<Value, String> {
        let username = self.username()?;
        match action["do"].as_str().unwrap_or("") {
            "list" => {
                let all = self.computer_call("computers", "null".into())?;
                let list: Vec<Value> = all["computers"].as_array().map(|a| a.iter().map(|c| shown(c, &username)).collect()).unwrap_or_default();
                Ok(json!({ "computers": list }))
            }
            "create" => {
                let mut id = [0u8; 8];
                getrandom::getrandom(&mut id).map_err(|e| e.to_string())?;
                let public = openssh_public(&self.ssh_key()?.verifying_key().to_bytes());
                let ask = ask(&hex::encode(id), &username, &public, action)?;
                Ok(shown(&self.computer_call("computer-create", ask.to_string())?, &username))
            }
            what @ ("start" | "stop" | "delete" | "restore" | "purge") => {
                let id = action["id"].as_str().ok_or("which computer")?;
                let c = self.computer_call("computer-change", json!({ "id": id, "do": what }).to_string())?;
                if c["purged"] == true {
                    return Ok(json!({ "id": id, "state": "gone" }));
                }
                Ok(shown(&c, &username))
            }
            other => Err(format!("{other:?}: not a computers action")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_key_is_in_openssh_form() {
        // RFC 8709's test key's public half
        let k = SigningKey::from_bytes(&[7; 32]).verifying_key().to_bytes();
        let line = openssh_public(&k);
        assert!(line.starts_with("ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAI"));
        assert_eq!(line.len(), "ssh-ed25519 ".len() + 68);
    }

    #[test]
    fn a_login_the_box_takes() {
        assert_eq!(login("Dana B."), "dana-b");
        assert_eq!(login("root"), "member");
        assert_eq!(login("42"), "member");
        assert_eq!(login("testphone"), "testphone");
    }

    #[test]
    fn the_page_asks_in_cores_and_gib() {
        let a = ask("0123456789abcdef", "Dana", "ssh-ed25519 AAAA", &json!({ "name": "Dev", "cores": 2, "memory": 4, "disk": 20, "home": 10, "where": "mine" })).unwrap();
        assert_eq!(a["name"], "dev");
        assert_eq!(a["cpuMillis"], 2000);
        assert_eq!(a["memory"], 4u64 << 30);
        assert_eq!(a["where"], "myHardwareOnly");
        assert_eq!(a["user"], "dana");
        assert!(ask("0123456789abcdef", "Dana", "k", &json!({ "name": "no spaces here" })).is_err());
    }

    #[test]
    fn states_in_a_word() {
        let c = |v: Value| shown(&v, "Dana")["state"].as_str().unwrap().to_string();
        assert_eq!(c(json!({ "running": true, "trashed": 0, "pending": "create" })), "starting");
        assert_eq!(c(json!({ "running": true, "trashed": 0, "pending": null })), "running");
        assert_eq!(c(json!({ "running": false, "trashed": 0, "failed": "no room" })), "failed");
        assert_eq!(c(json!({ "running": false, "trashed": 5 })), "trash");
        assert_eq!(c(json!({ "running": false, "trashed": 5, "purging": true })), "purging");
        assert_eq!(shown(&json!({ "name": "dev" }), "Dana B")["address"], "dev.dana-b.internal");
    }
}

//! A release: for each box, the system it should run and a digest of
//! everything that system is made of. One file, signed by the admin's key,
//! with a counter that only goes up.
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// What an SSH signature is for: a signature made for anything else is no
/// signature of a release
pub const NAMESPACE: &str = "commonty-release";
const SIGNER: &str = "admin";

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Release {
    pub counter: u64,
    /// the commit of the fleet's repository it was built from
    pub rev: String,
    /// seconds since 1970: no box's clock may be behind it
    pub created: u64,
    pub boxes: BTreeMap<String, System>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct System {
    /// the store path of the system
    pub system: String,
    /// of every path in its closure and that path's contents
    pub closure: String,
    /// the closure's size unpacked
    pub bytes: u64,
}

impl Release {
    /// How people are told which release it is; boxes compare the counter
    pub fn version(&self) -> String {
        format!("0.{}", self.counter)
    }
}

/// Check `signature` over exactly `message` against the signers' public keys,
/// then read it. Nothing in an unchecked file is looked at.
pub fn verify(message: &[u8], signature: &Path, signers: &Path) -> Result<Release> {
    let mut child = Command::new("ssh-keygen")
        .args(["-Y", "verify", "-I", SIGNER, "-n", NAMESPACE])
        .arg("-f")
        .arg(signers)
        .arg("-s")
        .arg(signature)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .context("running ssh-keygen")?;
    // a refusal can close the pipe before it has been written
    let _ = child.stdin.take().context("no stdin")?.write_all(message);
    if !child.wait()?.success() {
        bail!("not signed by a release key");
    }
    serde_json::from_slice(message).context("a signed file that is not a release")
}

/// The line `ssh-keygen -Y verify` wants for each public key
pub fn allowed_signers(keys: &[String]) -> String {
    keys.iter()
        .map(|k| format!("{SIGNER} namespaces=\"{NAMESPACE}\" {k}\n"))
        .collect()
}

/// A system's closure as nix has it here: the digest of every path with the
/// hash of its contents, and the total size
pub fn closure(system: &str) -> Result<System> {
    let output = Command::new("nix")
        .args(["--extra-experimental-features", "nix-command"])
        .args(["path-info", "--recursive", "--json", system])
        .stderr(Stdio::inherit())
        .output()
        .context("running nix path-info")?;
    if !output.status.success() {
        bail!("nix does not have the whole of {system}");
    }
    let (closure, bytes) = digest(&serde_json::from_slice(&output.stdout)?)?;
    Ok(System {
        system: system.into(),
        closure,
        bytes,
    })
}

/// `nix path-info --json` is a map by path in current versions, a list before
fn digest(info: &serde_json::Value) -> Result<(String, u64)> {
    let entries: Vec<(&str, &serde_json::Value)> = match info {
        serde_json::Value::Object(map) => map.iter().map(|(k, v)| (k.as_str(), v)).collect(),
        serde_json::Value::Array(list) => list
            .iter()
            .map(|v| Ok((v["path"].as_str().context("a path")?, v)))
            .collect::<Result<_>>()?,
        _ => bail!("nix path-info answered something else"),
    };
    let mut lines = BTreeMap::new();
    let mut bytes = 0;
    for (path, entry) in entries {
        let hash = entry["narHash"]
            .as_str()
            .with_context(|| format!("{path} has no hash"))?;
        bytes += entry["narSize"].as_u64().context("a size")?;
        lines.insert(path, hash);
    }
    let mut sha = Command::new("sha256sum")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .context("running sha256sum")?;
    {
        let mut input = sha.stdin.take().context("no stdin")?;
        for (path, hash) in &lines {
            writeln!(input, "{path} {hash}")?;
        }
    }
    let out = String::from_utf8(sha.wait_with_output()?.stdout)?;
    let sum = out.split_whitespace().next().context("no digest")?;
    Ok((sum.to_string(), bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_digest_is_of_paths_and_contents_in_any_order_and_either_form() {
        let map = json!({
            "/nix/store/b": {"narHash": "sha256-2", "narSize": 2},
            "/nix/store/a": {"narHash": "sha256-1", "narSize": 1},
        });
        let list = json!([
            {"path": "/nix/store/a", "narHash": "sha256-1", "narSize": 1},
            {"path": "/nix/store/b", "narHash": "sha256-2", "narSize": 2},
        ]);
        assert_eq!(digest(&map).unwrap(), digest(&list).unwrap());
        assert_eq!(digest(&map).unwrap().1, 3);
        let other = json!({
            "/nix/store/b": {"narHash": "sha256-other", "narSize": 2},
            "/nix/store/a": {"narHash": "sha256-1", "narSize": 1},
        });
        assert_ne!(digest(&map).unwrap().0, digest(&other).unwrap().0);
    }

    #[test]
    fn signers_are_held_to_releases() {
        let out = allowed_signers(&["ssh-ed25519 AAAA one".into()]);
        assert_eq!(
            out,
            "admin namespaces=\"commonty-release\" ssh-ed25519 AAAA one\n"
        );
    }
}
